//! Specifications: limits that a circuit keeps or not, values that are looked for, and faults.

use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::{CancelToken, SimResult, SimWarning};
use ohmic_report::{About, Json, faults, optimize, rank, verify};
use ohmic_session::faults::FaultSettings;
use ohmic_session::optimize::OptimizeSettings;
use ohmic_session::rank::RankSettings;
use ohmic_session::verify::{
    self as found, Point, Sampling, Selection, Specification, Verification, VerifySettings,
};
use ohmic_session::{LoadContext, decode};

use crate::border::Tree;
use crate::circuit::{Loading, Source};
use crate::document::Document;
use crate::failure::{Failure, Outcome, Status};
use crate::inputs::of_environment;
use crate::messages::{Message, Messages, netlist_error};
use crate::records::{
    OhmicFaultReportData, OhmicRankingData, OhmicSpecificationData, OhmicVerificationData,
};
use crate::request;
use crate::threads::allowed;
use crate::trees;
use crate::work::{Meter, Watch};

/// The name in messages of a text without a path.
const NO_PATH: &str = "<specification>";

/// A specification with its compiled netlist. It never changes.
pub(crate) struct Specified {
    path: PathBuf,
    netlist: PathBuf,
    found: found::Messages,
    verification: Verification,
    pub(crate) tree: Tree<OhmicSpecificationData>,
}

/// Results, and what to answer if they are not whole.
pub(crate) type Answer<T> = (Arc<Document<T>>, Option<Failure>);

/// A specification or the reason for having none, and what there is to say in both cases.
pub(crate) type Made = (Outcome<Specified>, Messages);

/// Reads a specification with its netlist. A seed takes the place of that of the random samples.
pub(crate) fn load(source: Source, loading: Loading, seed: Option<u64>) -> Made {
    try_load(source, loading, seed).unwrap_or_else(|failure| (Err(failure), Messages::default()))
}

fn try_load(source: Source, loading: Loading, seed: Option<u64>) -> Outcome<Made> {
    let parameters = request::parameters(&loading.parameters)?;
    let dialect = loading.dialect.as_deref().map(str::parse).transpose();
    let dialect = dialect.map_err(Failure::argument)?;
    let cancel = CancelToken::default();
    let context = LoadContext {
        dialect,
        cancel: cancel.clone(),
        variable: of_environment,
        ..LoadContext::default()
    };
    let given = loading.path.map(PathBuf::from);
    loading.watch.run(&cancel, || {
        let (path, text) = match source {
            Source::Text(text) => (given.unwrap_or_else(|| NO_PATH.into()), text),
            Source::File(path) => {
                let bytes = std::fs::read(&path).map_err(|error| unreadable(&path, &error))?;
                (path, decode(bytes))
            }
        };
        let mut specification = match Specification::parse(path.clone(), text) {
            Ok(specification) => specification,
            Err(found) => return Ok(refused(&found)),
        };
        if seed.is_some() {
            let sampling = specification.sampling().copied();
            let sampling = sampling
                .ok_or_else(|| Failure::argument("`seed` needs `.samples` in the specification"))?;
            specification.set_sampling(Some(Sampling { seed, ..sampling }));
        }
        specification.set_parameters(parameters);
        let netlist = specification.netlist().to_owned();
        let (verification, found) = specification.load(context);
        cancel.check()?;
        let Some(verification) = verification else { return Ok(refused(&found)) };
        let messages = Message::all(&found.diagnostics, &found.sources);
        let tree = Tree::new(|arena| {
            trees::specification(arena, &verification, &netlist.display().to_string())
        });
        let made = Specified { path, netlist, found, verification, tree };
        Ok((Ok(made), Messages::new(messages)))
    })
}

fn refused(found: &found::Messages) -> Made {
    let messages = Message::all(&found.diagnostics, &found.sources);
    (Err(netlist_error(&messages)), Messages::new(messages))
}

/// The failure of a file that cannot be read.
pub(crate) fn unreadable(path: &std::path::Path, error: &std::io::Error) -> Failure {
    Failure::new(Status::File, format!("cannot read `{}`: {error}", path.display()))
}

/// How to search for values.
pub(crate) struct Search {
    pub(crate) simulations: Option<usize>,
    pub(crate) seed: Option<u64>,
}

/// A run that the caller stopped has results all the same.
fn stopped(interrupted: bool) -> Option<Failure> {
    interrupted.then(Failure::stopped)
}

impl Specified {
    fn document(&self, results: Json) -> Json {
        let about = About { specification: &self.path, netlist: &self.netlist, found: &self.found };
        about.document(results)
    }

    /// Runs something that counts its simulations.
    fn counted<T: Send>(
        &self,
        watch: &Watch,
        simulations: usize,
        work: impl FnOnce(&CancelToken, &Meter) -> SimResult<T> + Send,
    ) -> Outcome<T> {
        let cancel = CancelToken::default();
        // More than one point, so that the meter counts points.
        let meter = Meter::new(simulations.max(2), 1);
        watch.run_metered(&cancel, &meter, || Ok(work(&cancel, &meter)?))
    }

    pub(crate) fn verify(
        self: &Arc<Self>,
        selection: Selection,
        jobs: usize,
        watch: &Watch,
    ) -> Outcome<Answer<OhmicVerificationData>> {
        let from = &self.verification;
        from.check(selection)?;
        let whole = from.sampling().filter(|_| selection.sample.is_none());
        let samples = whole.map_or(1, |sampling| sampling.count);
        let conditions = selection.condition.map_or(from.conditions().len(), |_| 1);
        let mut warnings = Warnings::default();
        let mut see = |point: &Point<'_>| {
            for run in &point.outcome.analyses {
                let place = format!("{}: {}", place(point), run.spec.name());
                run.warnings.iter().for_each(|warning| warnings.add(&place, warning));
            }
            Ok(())
        };
        let total = conditions.saturating_mul(samples);
        let report = self.counted(watch, total, |cancel, meter| {
            let new = VerifySettings::new(cancel);
            from.run(VerifySettings {
                jobs: allowed(jobs),
                selection,
                observer: meter,
                watch: Some(&mut see),
                ..new
            })
        })?;
        let json = self.document(verify::json(from, &report));
        let document = Document::new(Some(Arc::clone(self)), warnings.list, |arena| {
            trees::verification(arena, (from, self.tree.root()), &report, None, &json)
        });
        Ok((document, stopped(report.interrupted)))
    }

    pub(crate) fn optimize(
        self: &Arc<Self>,
        Search { simulations, seed }: &Search,
        jobs: usize,
        watch: &Watch,
    ) -> Outcome<Answer<OhmicVerificationData>> {
        let (from, simulations) = (&self.verification, *simulations);
        from.check_search(simulations)?;
        let most = simulations.unwrap_or_else(|| from.usual_simulations());
        let found = self.counted(watch, most, |cancel, meter| {
            let new = OptimizeSettings::new(cancel);
            let seed = seed.unwrap_or(new.seed);
            from.optimize(OptimizeSettings {
                jobs: allowed(jobs),
                observer: meter,
                simulations,
                seed,
                ..new
            })
        })?;
        let json = self.document(optimize::json(from, &found));
        let warnings = Warnings::of(&found.warnings);
        let document = Document::new(Some(Arc::clone(self)), warnings.list, |arena| {
            let about = (from, self.tree.root());
            trees::verification(arena, about, &found.report, Some(&found), &json)
        });
        let interrupted = found.ending == ohmic_session::optimize::Ending::Interrupted;
        Ok((document, stopped(interrupted)))
    }

    pub(crate) fn rank(
        self: &Arc<Self>,
        all: bool,
        jobs: usize,
        watch: &Watch,
    ) -> Outcome<Answer<OhmicRankingData>> {
        let from = &self.verification;
        let found = self.counted(watch, from.check_rank(all)?, |cancel, meter| {
            from.rank(RankSettings {
                jobs: allowed(jobs),
                all,
                observer: meter,
                ..RankSettings::new(cancel)
            })
        })?;
        let json = self.document(rank::json(from, &found));
        let warnings = Warnings::of(&found.warnings);
        let document = Document::new(Some(Arc::clone(self)), warnings.list, |arena| {
            trees::ranking(arena, (from, self.tree.root()), &found, &json)
        });
        Ok((document, stopped(found.interrupted)))
    }

    pub(crate) fn faults(
        self: &Arc<Self>,
        jobs: usize,
        watch: &Watch,
    ) -> Outcome<Answer<OhmicFaultReportData>> {
        let from = &self.verification;
        let found = self.counted(watch, from.check_faults()?, |cancel, meter| {
            from.faults(FaultSettings {
                jobs: allowed(jobs),
                observer: meter,
                ..FaultSettings::new(cancel)
            })
        })?;
        let json = self.document(faults::json(from, &found));
        let document = Document::new(Some(Arc::clone(self)), Vec::new(), |arena| {
            trees::fault_report(arena, (from, self.tree.root()), &found, &json)
        });
        Ok((document, stopped(found.interrupted)))
    }
}

fn place(point: &Point<'_>) -> String {
    let condition = format!("condition {}", point.condition + 1);
    point.sample.map_or(condition.clone(), |sample| format!("{condition}, sample {sample}"))
}

/// Warnings about results, each once with its first place.
#[derive(Default)]
struct Warnings {
    known: Vec<SimWarning>,
    list: Vec<Message>,
}

impl Warnings {
    fn of(found: &[(usize, SimWarning)]) -> Self {
        let mut all = Self::default();
        found.iter().for_each(|(at, found)| all.add(&format!("condition {}", at + 1), found));
        all
    }

    fn add(&mut self, place: &str, warning: &SimWarning) {
        if !self.known.contains(warning) {
            self.known.push(warning.clone());
            self.list.push(Message::of_simulation(place, warning));
        }
    }
}
