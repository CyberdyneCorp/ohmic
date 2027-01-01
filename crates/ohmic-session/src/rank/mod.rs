//! Tells which part of a circuit matters most for the limits of a specification.
//!
//! Every part with a tolerance goes to both of its ends, one after the other, and everything that
//! the specification measures is measured again. The sum of all changes is the worst case, and the
//! root of the sum of their squares is the spread. The
//! [guide](https://cyberdynecorp.github.io/ohmic/docs/guide/what-if/) describes it.
//!
//! ```
//! use ohmic_base::CancelToken;
//! use ohmic_session::LoadContext;
//! use ohmic_session::rank::RankSettings;
//! use ohmic_session::verify::Specification;
//!
//! let folder = std::env::temp_dir().join(format!("ohmic-rank-{}", std::process::id()));
//! std::fs::create_dir_all(&folder)?;
//! let netlist = "Divider\nV1 in 0 10\nR1 in out 3k\nR2 out 0 1k\n.op\n\
//!                .meas op level find v(out)\n.end\n";
//! std::fs::write(folder.join("divider.cir"), netlist)?;
//! let text = ".netlist divider.cir\n.tolerance v1 tol=0.5%\n.tolerance r* tol=1%\n\
//!             .limit level target=2.5 tol=2% unit=V\n";
//!
//! let specification = Specification::parse(folder.join("divider.spec"), text.to_owned());
//! let specification = specification.map_err(|messages| format!("{:?}", messages.diagnostics))?;
//! let (verification, messages) = specification.load(LoadContext::default());
//! let verification = verification.ok_or_else(|| format!("{:?}", messages.diagnostics))?;
//!
//! let cancel = CancelToken::default();
//! let ranking = verification.rank(RankSettings::new(&cancel))?;
//! let level = &ranking.measurements[0].places[0];
//! let first = &ranking.sources[level.effects[0].source];
//! assert!(first.name == "r1" || first.name == "r2");
//! // 2.5 V by 0.5 % for the source, and by 1 % * 3 / 4 for each resistor.
//! assert!((level.highest - 2.55).abs() < 1e-3);
//! # std::fs::remove_dir_all(&folder)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod effects;
mod sources;
mod statement;

use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};

pub use effects::{Effect, Effects, State};
pub use sources::{Origin, Source};
pub(crate) use statement::{Tolerance, tolerance};

use crate::verify::{Bounds, Finding, Shifted, Verification, failure, find};
use crate::{BatchObserver, BatchSettings, Changes, PointOutcome, Session, Variation};
use sources::Sources;

/// How much smaller the tolerance of the solver is when its error is estimated.
const TIGHTENED: f64 = 0.1;

/// How to rank. [`new`](Self::new) has the usual settings.
pub struct RankSettings<'a> {
    /// See [`BatchSettings::jobs`]. Results never depend on it.
    pub jobs: usize,
    /// Stops the run, which then gives the parts that are finished.
    pub cancel: &'a CancelToken,
    /// Receives progress. Points count over the whole run.
    pub observer: &'a dyn BatchObserver,
    /// Whether to rank for every `.meas`, and not only for those with a limit.
    pub all: bool,
}

impl<'a> RankSettings<'a> {
    /// Ranks for the limits on every core.
    #[must_use]
    pub fn new(cancel: &'a CancelToken) -> Self {
        Self { jobs: 0, cancel, observer: &(), all: false }
    }
}

/// A measurement with what each part does to it.
#[derive(Clone, Debug)]
pub struct Ranked {
    /// The name as the specification has it.
    pub measurement: String,
    /// The limit by its place in the list, if it has one.
    pub requirement: Option<usize>,
    /// Its limits. There are none without a requirement.
    pub bounds: Bounds,
    /// The unit for people, or nothing.
    pub unit: String,
    /// The results under each condition where it counts.
    pub places: Vec<Effects>,
}

impl Ranked {
    /// The results under the condition where the worst case is nearest to a limit, or beyond it.
    #[must_use]
    pub fn worst(&self) -> Option<&Effects> {
        let margin = |place: &Effects| place.margin(&self.bounds);
        self.places.iter().min_by(|a, b| margin(a).total_cmp(&margin(b)))
    }
}

/// Which part matters how much.
#[derive(Clone, Debug)]
pub struct Ranking {
    /// Everything that changed, in the order of the netlist. If the run was interrupted, only
    /// those that were finished.
    pub sources: Vec<Source>,
    /// The elements without a number that could change, such as transistors.
    pub unchanged: Vec<String>,
    /// The results for each measurement.
    pub measurements: Vec<Ranked>,
    /// Whether the sums count the assumed tolerances, as nobody gave any.
    pub is_assumed: bool,
    /// How many simulations there were.
    pub simulations: usize,
    /// Whether the run was cancelled.
    pub interrupted: bool,
    /// What there is to know about the results without any change, with the condition.
    pub warnings: Vec<(usize, SimWarning)>,
}

impl Ranking {
    /// Whether every limit holds as long as nothing changes.
    #[must_use]
    pub fn is_good(&self) -> bool {
        let limits = self.measurements.iter().filter(|ranked| ranked.requirement.is_some());
        limits.flat_map(|ranked| &ranked.places).all(|place| place.nominal.holds())
    }

    /// The tolerance that does most to break a limit in the worst case, if one is broken.
    #[must_use]
    pub fn tighten_first(&self, ranked: &Ranked) -> Option<&Source> {
        let at = ranked.worst()?.largest_push(&ranked.bounds)?;
        self.sources.get(at)
    }
}

/// What the results of a point are for one measurement after the other.
type Findings = Vec<Finding>;

impl Verification {
    /// Changes every part to both ends of its tolerance, one at a time, and measures again. Random
    /// functions of the netlist give the middle otherwise, and the samples of the specification
    /// are left out.
    ///
    /// It fails if the request makes no sense, or if it is cancelled before any part is finished.
    pub fn rank(&self, settings: RankSettings<'_>) -> SimResult<Ranking> {
        let plan = Plan::new(self, settings)?;
        let mut ranking = plan.nominal()?;
        let mut changed: Vec<Findings> = Vec::new();
        ranking.interrupted = plan.change(&mut changed)?;
        let per_source = 2 * plan.conditions.len();
        let finished = changed.len() / per_source;
        if finished == 0 {
            return Err(SimError::Cancelled);
        }
        ranking.simulations = plan.before() + changed.len();
        ranking.sources.truncate(finished);
        ranking.is_assumed = ranking.sources.iter().all(|source| source.origin == Origin::Assumed);
        for (subject, ranked) in ranking.measurements.iter_mut().enumerate() {
            for place in &mut ranked.places {
                let at = plan.conditions.binary_search(&place.condition).unwrap_or_default();
                let ends = |source: usize| {
                    let first = source * per_source + 2 * at;
                    [&changed[first][subject], &changed[first + 1][subject]]
                };
                place.fill(&ranking.sources, ranking.is_assumed, ends);
            }
        }
        Ok(ranking)
    }

    /// Fails if [`rank`](Self::rank) would refuse the specification, and tells otherwise how many
    /// simulations it needs.
    pub fn check_rank(&self, all: bool) -> SimResult<usize> {
        let cancel = CancelToken::default();
        let plan = Plan::new(self, RankSettings { all, ..RankSettings::new(&cancel) })?;
        Ok(plan.total())
    }
}

/// What to simulate.
struct Plan<'a, 'b> {
    verification: &'a Verification,
    settings: RankSettings<'b>,
    /// The measurements, without results.
    subjects: Vec<(Ranked, Vec<usize>)>,
    /// The conditions where one of them counts, in ascending order.
    conditions: Vec<usize>,
    sources: Sources,
}

impl<'a, 'b> Plan<'a, 'b> {
    fn new(verification: &'a Verification, settings: RankSettings<'b>) -> SimResult<Self> {
        let request = |message: &str| Err(SimError::Request(message.to_owned()));
        let subjects = subjects(verification, settings.all);
        if subjects.is_empty() {
            return request("there is no `.limit`, so there is nothing to rank the parts for");
        }
        let is_needed = |at: &usize| subjects.iter().any(|(_, own)| own.binary_search(at).is_ok());
        let conditions: Vec<usize> = (0..verification.conditions.len()).filter(is_needed).collect();
        let sources = Sources::new(verification, &conditions)?;
        if sources.list.is_empty() {
            return request("no part of the circuit has a tolerance or a value that could change");
        }
        Ok(Self { verification, settings, subjects, conditions, sources })
    }

    /// The simulations without a change of any part.
    const fn before(&self) -> usize {
        2 * self.conditions.len()
    }

    const fn total(&self) -> usize {
        self.before() + 2 * self.sources.list.len() * self.conditions.len()
    }

    /// Simulates points, and gives the results to `take` until somebody cancels. Returns whether
    /// that happened.
    fn run(
        &self,
        session: &Session,
        points: &[Variation],
        before: usize,
        mut take: impl FnMut(&PointOutcome),
    ) -> SimResult<bool> {
        let observer = Shifted { inner: self.settings.observer, before, total: self.total() };
        let batch = BatchSettings {
            jobs: self.settings.jobs,
            observer: &observer,
            only_named: true,
            ..BatchSettings::new(self.settings.cancel)
        };
        let result = session.run_points(points, &batch, |outcome| {
            if matches!(outcome.failure(), Some(SimError::Cancelled)) {
                return Err(SimError::Cancelled);
            }
            take(&outcome);
            Ok(())
        });
        match result {
            Err(SimError::Cancelled) => Ok(true),
            other => other.map(|()| false),
        }
    }

    fn findings(&self, outcome: &PointOutcome) -> Findings {
        let failure = failure(outcome);
        let finding = |(ranked, _): &(Ranked, _)| match &failure {
            Some(reason) => Finding::Nothing(reason.clone()),
            None => find(&ranked.measurement, &ranked.bounds, outcome),
        };
        self.subjects.iter().map(finding).collect()
    }

    /// Measures without any change, and once more with a smaller tolerance of the solver. The
    /// difference tells which changes are too small to be real.
    fn nominal(&self) -> SimResult<Ranking> {
        let points: Vec<_> = self.conditions.iter().map(|at| self.sources.point(*at)).collect();
        let (mut found, mut exact) = (Vec::new(), Vec::new());
        let mut warnings: Vec<(usize, SimWarning)> = Vec::new();
        let session = &self.verification.session;
        let mut interrupted = self.run(session, &points, 0, |outcome| {
            let condition = self.conditions[found.len()];
            for warning in outcome.analyses.iter().flat_map(|run| &run.warnings) {
                if !warning.is_failure() && !warnings.iter().any(|(_, known)| known == warning) {
                    warnings.push((condition, warning.clone()));
                }
            }
            found.push(self.findings(outcome));
        })?;
        let changes = Changes { tightened: Some(TIGHTENED), ..session.changes.clone() };
        let tightened = session.compiled_again(changes)?;
        interrupted |= self.run(&tightened, &points, points.len(), |outcome| {
            exact.push(self.findings(outcome));
        })?;
        if interrupted {
            return Err(SimError::Cancelled);
        }
        let reltol = session.deck().circuit.options.reltol;
        let measurements = self.subjects.iter().enumerate().map(|(subject, (ranked, own))| {
            let places = self.conditions.iter().enumerate().filter(|(_, at)| own.contains(at));
            let places = places.map(|(place, condition)| {
                let (nominal, exact) = (&found[place][subject], &exact[place][subject]);
                Effects::new(*condition, nominal.clone(), exact.value(), reltol)
            });
            Ranked { places: places.collect(), ..ranked.clone() }
        });
        Ok(Ranking {
            sources: self.sources.list.clone(),
            unchanged: self.sources.unchanged.clone(),
            measurements: measurements.collect(),
            is_assumed: false,
            simulations: 0,
            interrupted: false,
            warnings,
        })
    }

    /// Measures with every source at its upper end and at its lower one.
    fn change(&self, changed: &mut Vec<Findings>) -> SimResult<bool> {
        let mut points = Vec::new();
        for source in 0..self.sources.list.len() {
            for condition in &self.conditions {
                points.extend([1.0, -1.0].map(|by| self.sources.moved(source, *condition, by)));
            }
        }
        self.run(&self.verification.session, &points, self.before(), |outcome| {
            changed.push(self.findings(outcome));
        })
    }
}

/// What to rank for: the limits, and perhaps every other measurement of the netlist. Each has the
/// conditions where it counts.
fn subjects(verification: &Verification, all: bool) -> Vec<(Ranked, Vec<usize>)> {
    let limits = verification.requirements.iter().enumerate().map(|(at, limit)| {
        let ranked = Ranked {
            measurement: limit.measurement.clone(),
            requirement: Some(at),
            bounds: limit.bounds,
            unit: limit.unit.clone(),
            places: Vec::new(),
        };
        (ranked, limit.conditions.clone())
    });
    let mut subjects: Vec<_> = limits.collect();
    let has = |subjects: &[(Ranked, Vec<usize>)], name: &str| {
        subjects.iter().any(|(known, _)| known.measurement.eq_ignore_ascii_case(name))
    };
    let other = |name: String, unit: String, conditions| {
        let bounds = Bounds::default();
        (
            Ranked { measurement: name, requirement: None, bounds, unit, places: Vec::new() },
            conditions,
        )
    };
    if let Some(objective) = verification.objective()
        && !has(&subjects, &objective.measurement)
    {
        let (name, unit) = (objective.measurement.clone(), objective.unit.clone());
        subjects.push(other(name, unit, objective.conditions.clone()));
    }
    for deck in verification.session.decks().filter(|_| all) {
        for (text, _) in &deck.measures {
            if let Some((_, name)) = ohmic_measure::subject(text, deck.dialect)
                && !has(&subjects, &name)
            {
                let everywhere = (0..verification.conditions.len()).collect();
                subjects.push(other(name, String::new(), everywhere));
            }
        }
    }
    subjects
}
