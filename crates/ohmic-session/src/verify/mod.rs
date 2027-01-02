//! Checks whether the measurements of a netlist stay within limits, over corners, temperatures and
//! other values, and how many circuits do with random variations.
//!
//! A specification is a text of its own, which names its netlist. The
//! [guide](https://cyberdynecorp.github.io/ohmic/docs/guide/specifications/) describes it.
//!
//! ```
//! use ohmic_base::CancelToken;
//! use ohmic_session::LoadContext;
//! use ohmic_session::verify::{Specification, Verdict, VerifySettings};
//!
//! let folder = std::env::temp_dir().join(format!("ohmic-verify-{}", std::process::id()));
//! std::fs::create_dir_all(&folder)?;
//! let netlist = "Divider\n.param supply=9\nV1 in 0 {supply}\nR1 in out 2k\nR2 out 0 1k\n.op\n\
//!                .meas op level find v(out)\n.end\n";
//! std::fs::write(folder.join("divider.cir"), netlist)?;
//! let text = ".netlist divider.cir\n.condition supply=8,9,10\n\
//!             .limit level min=2.5 max=3.2 unit=V\n";
//!
//! let specification = Specification::parse(folder.join("divider.spec"), text.to_owned());
//! let specification = specification.map_err(|messages| format!("{:?}", messages.diagnostics))?;
//! let (verification, messages) = specification.load(LoadContext::default());
//! let verification = verification.ok_or_else(|| format!("{:?}", messages.diagnostics))?;
//!
//! let cancel = CancelToken::default();
//! let report = verification.run(VerifySettings::new(&cancel))?;
//! assert_eq!(report.verdict, Verdict::Miss);
//! let worst = report.limits[0].worst().ok_or("there are results")?;
//! assert_eq!(verification.conditions()[worst.condition].variation.to_string(), "supply=10");
//! assert!((worst.finding.margin().ok_or("a number")? + 2.0 / 15.0).abs() < 1e-6);
//! # std::fs::remove_dir_all(&folder)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod binomial;
mod count;
mod file;
mod limit;
mod plan;
mod report;
mod run;
mod sampling;
mod tally;

use std::path::{Path, PathBuf};

use ohmic_base::{Diagnostic, SimError, SimResult, Span};
use ohmic_syntax::settings::{BAD_STATEMENT, MAIN_SOURCE};

use crate::faults::FaultRules;
pub use crate::messages::Messages;
use crate::optimize::{Objective, Variable};
use crate::rank::Tolerance;
use crate::read_netlist;
pub use binomial::Interval;
pub(crate) use count::{Count, Judged, applying, failure, find};
pub use limit::{Bounds, Finding, with_unit};
pub use plan::{Condition, Requirement};
pub use report::{Failure, LimitReport, Report, WorstPoint, Yield};
pub(crate) use run::Shifted;
pub use run::{Point, Selection, VerifySettings, Watch};
pub use sampling::{Sampling, Stop, Verdict};
pub use tally::{Tally, Worst};

use crate::{Changes, LoadContext, Session, Variation, decode};
use file::Document;

/// The text of a specification, read but not yet compared with its netlist.
#[derive(Clone, Debug)]
pub struct Specification {
    path: PathBuf,
    text: String,
    document: Document,
    netlist: PathBuf,
    parameters: Vec<(String, f64)>,
}

impl Specification {
    /// Reads a specification from a file. Fails only when that cannot be read.
    pub fn open(path: &Path) -> std::io::Result<Result<Self, Messages>> {
        let text = decode(std::fs::read(path)?);
        Ok(Self::parse(path.to_owned(), text))
    }

    /// Reads the text of a specification. `path` need not exist; the netlist is looked for in
    /// its folder.
    pub fn parse(path: PathBuf, text: String) -> Result<Self, Messages> {
        let (document, problems) = file::read(&text);
        if !problems.is_empty() {
            return Err(Messages::new(path, text, problems));
        }
        let folder = path.parent().unwrap_or(Path::new(""));
        let netlist = folder.join(document.netlist.as_ref().map_or("", |file| &file.path));
        Ok(Self { path, text, document, netlist, parameters: Vec::new() })
    }

    /// The path of the netlist.
    #[must_use]
    pub fn netlist(&self) -> &Path {
        &self.netlist
    }

    /// What `.samples` asks for.
    #[must_use]
    pub const fn sampling(&self) -> Option<&Sampling> {
        self.document.sampling.as_ref()
    }

    /// Takes another number of samples or another seed.
    pub const fn set_sampling(&mut self, sampling: Option<Sampling>) {
        self.document.sampling = sampling;
    }

    /// Takes other values for top-level parameters of the netlist, by their names in lower case.
    /// Loading refuses those that the specification changes itself.
    pub fn set_parameters(&mut self, parameters: Vec<(String, f64)>) {
        self.parameters = parameters;
    }

    /// Reads and compiles the netlist, and checks every name of the specification against it.
    /// There is no verification if that finds an error.
    ///
    /// The dialect in `context` goes before the one in the specification.
    #[must_use]
    pub fn load(self, context: LoadContext) -> (Option<Verification>, Messages) {
        let Self { path, text, document, netlist, parameters } = self;
        let mut messages = Messages::new(path, text.clone(), Vec::new());
        let text_of_netlist = match read_netlist(&netlist, &context) {
            Ok(text) => text,
            Err(message) => return refuse(messages, vec![at_start(message)]),
        };
        let context = LoadContext {
            dialect: context.dialect.or(document.netlist.as_ref().and_then(|file| file.dialect)),
            ..context
        };
        let statements = document.measures.iter().map(|card| card.text().to_owned()).collect();
        let changes = Changes { statements, ..Changes::default() };
        let (session, mut loaded) =
            Session::parse_changed_in(netlist, text_of_netlist, &parameters, &changes, context);
        if let Some(session) = &session {
            loaded.diagnostics.extend(session.check_measures());
        }
        messages.add(loaded, &document.measures);
        let Some(session) = session.filter(|_| !messages.has_errors()) else {
            return (None, messages);
        };
        let problems = plan::check_names(&document, &session, &parameters);
        if !problems.is_empty() {
            return refuse(messages, problems);
        }
        let given = plan::given(&document, &session);
        let conditions = match plan::conditions(&document, &session, &given) {
            Ok(conditions) => conditions,
            Err(error) => return refuse(messages, vec![at_start(error.to_string())]),
        };
        let (requirements, problems) = plan::requirements(&document, &text, &session, &conditions);
        if !problems.is_empty() {
            return refuse(messages, problems);
        }
        let (variables, mut problems) =
            plan::variables(&document, &session, &mut messages.diagnostics);
        let objective = plan::objective(&document, &session, &conditions, &mut problems);
        if !problems.is_empty() {
            return refuse(messages, problems);
        }
        let problems = plan::check_parts(&document, &session);
        if !problems.is_empty() {
            return refuse(messages, problems);
        }
        let problems = check_corners(&document, &session, &mut messages);
        if !problems.is_empty() || messages.has_errors() {
            return refuse(messages, problems);
        }
        let title = document.title.unwrap_or_else(|| session.deck().circuit.title.clone());
        let sampling = document.sampling;
        let verification = Verification {
            title,
            session,
            given,
            conditions,
            requirements,
            sampling,
            variables,
            objective,
            tolerances: document.tolerances,
            fault_rules: document.faults.unwrap_or_default(),
        };
        (Some(verification), messages)
    }
}

/// Compiles the netlist once for each corner, so that a mistake there is found before anything
/// runs.
fn check_corners(
    document: &Document,
    session: &Session,
    messages: &mut Messages,
) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    for corner in &document.corners {
        let (compiled, loaded) = session.at(&Variation::of_corner(corner));
        if let Err(error) = compiled {
            let message = format!("the corner `{}` does not work: {error}", corner.name);
            problems.push(Diagnostic::error(BAD_STATEMENT, message, corner.span));
        }
        if let Some(loaded) = loaded {
            messages.add(loaded, &document.measures);
        }
    }
    problems
}

fn at_start(message: String) -> Diagnostic {
    Diagnostic::error(BAD_STATEMENT, message, Span::new(MAIN_SOURCE, 0, 0))
}

fn refuse(mut messages: Messages, problems: Vec<Diagnostic>) -> (Option<Verification>, Messages) {
    messages.diagnostics.extend(problems);
    (None, messages)
}

/// A specification with its netlist, ready to run.
pub struct Verification {
    title: String,
    pub(crate) session: Session,
    /// The values of variables that the netlist sets with `.step`, under every condition.
    pub(crate) given: Variation,
    pub(crate) conditions: Vec<Condition>,
    pub(crate) requirements: Vec<Requirement>,
    sampling: Option<Sampling>,
    pub(crate) variables: Vec<Variable>,
    pub(crate) objective: Option<Objective>,
    pub(crate) tolerances: Vec<Tolerance>,
    pub(crate) fault_rules: FaultRules,
}

impl Verification {
    /// The title of the specification, or else that of the netlist.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The netlist, with the measurements of the specification.
    #[must_use]
    pub const fn session(&self) -> &Session {
        &self.session
    }

    /// Every combination of corners and values. The numbers that people see count from 1.
    #[must_use]
    pub fn conditions(&self) -> &[Condition] {
        &self.conditions
    }

    /// The limits in the order of the specification.
    #[must_use]
    pub fn requirements(&self) -> &[Requirement] {
        &self.requirements
    }

    /// The random samples, if there are any.
    #[must_use]
    pub const fn sampling(&self) -> Option<&Sampling> {
        self.sampling.as_ref()
    }

    /// Whether the specification gives tolerances, which only [`Verification::rank`] uses.
    #[must_use]
    pub const fn has_tolerances(&self) -> bool {
        !self.tolerances.is_empty()
    }

    /// Fails if there is nothing to run in this part of the specification.
    pub fn check(&self, selection: Selection) -> SimResult<()> {
        let count = self.conditions.len();
        let applies = |limit: &Requirement| {
            selection.condition.is_none_or(|condition| limit.conditions.contains(&condition))
        };
        let problem = if selection.condition.is_some_and(|condition| condition >= count) {
            format!("the specification has only {count} conditions")
        } else if selection.sample == Some(0) {
            "samples count from 1".to_owned()
        } else if selection.sample.is_some() && self.sampling.is_none() {
            "the specification has no `.samples`".to_owned()
        } else if let Some(sampling) = self.sampling
            && selection.sample.is_some_and(|sample| sample > sampling.count as u64)
        {
            format!("the specification has only {} samples", sampling.count)
        } else if self.requirements.is_empty() {
            "the specification has no `.limit`, so there is nothing to verify".to_owned()
        } else if !self.requirements.iter().any(applies) {
            "no limit applies under this condition".to_owned()
        } else {
            return Ok(());
        };
        Err(SimError::Request(problem))
    }

    /// The point of a sweep that stands for one sample under one condition.
    pub(crate) fn point(&self, condition: usize, sample: Option<u64>) -> Variation {
        let seed = self.sampling.and_then(|sampling| sampling.seed);
        let sample = sample.map(|number| crate::Sample { seed, number });
        Variation { sample, ..self.given.combined(&self.conditions[condition].variation) }
    }
}
