//! Lets one part of a circuit fail after the other, and tells what the limits of a specification
//! and the ratings of the devices say about it.
//!
//! This helps with a failure modes and effects analysis, but is none: it knows no failure rates and
//! no two faults at once. The
//! [guide](https://cyberdynecorp.github.io/ohmic/docs/guide/what-if/) describes it.
//!
//! ```
//! use ohmic_base::CancelToken;
//! use ohmic_session::LoadContext;
//! use ohmic_session::faults::{FaultSettings, Outcome};
//! use ohmic_session::verify::Specification;
//!
//! let folder = std::env::temp_dir().join(format!("ohmic-faults-{}", std::process::id()));
//! std::fs::create_dir_all(&folder)?;
//! let netlist = "Divider\nV1 in 0 10\nR1 in out 3k\nR2 out 0 1k\nR3 in 0 1k\n.op\n\
//!                .meas op level find v(out)\n.end\n";
//! std::fs::write(folder.join("divider.cir"), netlist)?;
//! let text = ".netlist divider.cir\n.limit level target=2.5 tol=2% unit=V\n";
//!
//! let specification = Specification::parse(folder.join("divider.spec"), text.to_owned());
//! let specification = specification.map_err(|messages| format!("{:?}", messages.diagnostics))?;
//! let (verification, messages) = specification.load(LoadContext::default());
//! let verification = verification.ok_or_else(|| format!("{:?}", messages.diagnostics))?;
//!
//! let cancel = CancelToken::default();
//! let report = verification.faults(FaultSettings::new(&cancel))?;
//! let found: Vec<_> = report.faults.iter().map(|found| found.fault.to_string()).collect();
//! assert_eq!(found, ["r2 open", "r1 short", "r1 open", "r2 short", "r3 open", "r3 short"]);
//! assert_eq!(report.faults[0].consequence.outcome(), Outcome::Missed);
//! let unnoticed: Vec<_> = report.unnoticed().map(|found| found.fault.part.as_str()).collect();
//! assert_eq!(unnoticed, ["r3", "r3"]);
//! # std::fs::remove_dir_all(&folder)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod consequence;
mod statement;

use std::fmt;

use ohmic_base::{CancelToken, SimError, SimResult};

pub use consequence::{Consequence, Missed, Outcome, Overload};
pub use statement::FaultRules;
pub(crate) use statement::fault_rules;

use crate::verify::{Shifted, Verification, applying};
use crate::{BatchObserver, BatchSettings, Centred, Change, PartChange, PointOutcome, Variation};

/// What is wrong with a part. Pins have names only if there are more than two.
#[derive(Clone, Debug, PartialEq)]
pub enum FaultKind {
    /// A pin has lost its connection, or the part as a whole.
    Open(Option<String>),
    /// Two pins are joined.
    Short(Option<[String; 2]>),
    /// The value is off by this share.
    Drift(f64),
}

/// A fault of one part.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// The full name of the element, in lower case.
    pub part: String,
    /// What is wrong.
    pub kind: FaultKind,
    /// The change of the netlist.
    pub change: PartChange,
}

impl Fault {
    /// What is wrong, without the part.
    #[must_use]
    pub fn describe(&self) -> String {
        match &self.kind {
            FaultKind::Open(None) => "open".to_owned(),
            FaultKind::Open(Some(pin)) => format!("{pin} open"),
            FaultKind::Short(None) => "short".to_owned(),
            FaultKind::Short(Some([first, second])) => format!("{first}-{second} short"),
            // Without the noise of a share such as 0.07.
            FaultKind::Drift(share) => format!("{:+} %", (1e8 * share).round() / 1e6),
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.part, self.describe())
    }
}

/// How to let parts fail. [`new`](Self::new) has the usual settings.
pub struct FaultSettings<'a> {
    /// See [`BatchSettings::jobs`]. Results never depend on it.
    pub jobs: usize,
    /// Stops the run, which then gives the faults that are finished.
    pub cancel: &'a CancelToken,
    /// Receives progress. Points count over the whole run.
    pub observer: &'a dyn BatchObserver,
}

impl<'a> FaultSettings<'a> {
    /// Runs on every core.
    #[must_use]
    pub fn new(cancel: &'a CancelToken) -> Self {
        Self { jobs: 0, cancel, observer: &() }
    }
}

/// A fault with what it does.
#[derive(Clone, Debug)]
pub struct FaultResult {
    /// The fault.
    pub fault: Fault,
    /// What it does.
    pub consequence: Consequence,
}

/// What all faults do.
#[derive(Clone, Debug)]
pub struct FaultReport {
    /// The circuit without a fault.
    pub nominal: Consequence,
    /// The faults, the worst one first.
    pub faults: Vec<FaultResult>,
    /// The parts that did not fail, by rule or by name.
    pub left_out: Vec<String>,
    /// The parts that failed but did not drift, as their value is no number: it comes from a model
    /// or an expression, or it is a waveform. Empty if nothing was to drift.
    pub without_drift: Vec<String>,
    /// Whether ratings of devices were compared, because the netlist has `.ratings`.
    pub has_ratings: bool,
    /// How many faults there should have been.
    pub planned: usize,
    /// How many simulations there were.
    pub simulations: usize,
    /// Whether the run was cancelled.
    pub interrupted: bool,
}

impl FaultReport {
    /// Whether the circuit keeps every limit and rating without a fault and with each of them.
    #[must_use]
    pub fn is_good(&self) -> bool {
        let is_kept = |found: &Consequence| found.outcome() == Outcome::Kept;
        is_kept(&self.nominal) && self.faults.iter().all(|found| is_kept(&found.consequence))
    }

    /// The faults with results that keep every limit, so that no test of these limits finds them. A
    /// device may be beyond its ratings nevertheless.
    pub fn unnoticed(&self) -> impl Iterator<Item = &FaultResult> {
        self.faults.iter().filter(|found| {
            matches!(found.consequence.outcome(), Outcome::Kept | Outcome::Overloaded)
        })
    }

    /// How many faults had this outcome.
    #[must_use]
    pub fn count(&self, outcome: Outcome) -> usize {
        self.faults.iter().filter(|found| found.consequence.outcome() == outcome).count()
    }
}

/// What to simulate.
struct Plan<'a> {
    verification: &'a Verification,
    /// The conditions where a limit applies, or all of them if there are ratings, with these
    /// limits.
    conditions: Vec<(usize, Vec<usize>)>,
    has_ratings: bool,
    planned: statement::Planned,
}

impl<'a> Plan<'a> {
    fn new(verification: &'a Verification) -> SimResult<Self> {
        let request = |message: &str| Err(SimError::Request(message.to_owned()));
        let requirements = &verification.requirements;
        let has_ratings = verification.session.decks().any(|deck| deck.has_ratings());
        if requirements.is_empty() && !has_ratings {
            return request("there is no `.limit` and no `.ratings`, so no fault can be noticed");
        }
        let conditions = (0..verification.conditions.len())
            .map(|at| (at, applying(requirements, at)))
            .filter(|(_, limits)| has_ratings || !limits.is_empty());
        let parts = verification.session.inventory()?.parts;
        let planned = verification.fault_rules.plan(&parts);
        if planned.faults.is_empty() {
            return request("no part is left that could fail");
        }
        Ok(Self { verification, conditions: conditions.collect(), has_ratings, planned })
    }

    /// The simulations of a fault under each condition. An open pin has two: how it leaks is not
    /// known.
    fn variants(fault: Option<&Fault>) -> Vec<Option<PartChange>> {
        let Some(change) = fault.map(|fault| fault.change.clone()) else { return vec![None] };
        match change.change {
            Change::Open { pin, ohms, .. } => {
                let leaking = Change::Open { pin, ohms, to_ground: true };
                let leaking = PartChange { element: change.element.clone(), change: leaking };
                vec![Some(change), Some(leaking)]
            }
            _ => vec![Some(change)],
        }
    }

    /// The netlist without a fault, and then with one after the other.
    fn cases(&self) -> impl Iterator<Item = Option<&Fault>> {
        std::iter::once(None).chain(self.planned.faults.iter().map(Some))
    }

    fn total(&self) -> usize {
        self.cases().map(|fault| Self::variants(fault).len()).sum::<usize>() * self.conditions.len()
    }

    /// Every case under all conditions.
    fn points(&self) -> Vec<Variation> {
        let mut points = Vec::new();
        for fault in self.cases() {
            let variants = Self::variants(fault);
            for (condition, _) in &self.conditions {
                let point = self.verification.point(*condition, None);
                // Parts are what they are meant to be, as in a ranking, and not one random set.
                let point = Variation { centred: Some(Centred::default()), ..point };
                points.extend(variants.iter().map(|change| match change {
                    None => point.clone(),
                    Some(PartChange { element, change: Change::Value(factor) }) => {
                        point.scaled(element, *factor)
                    }
                    Some(change) => Variation { parts: vec![change.clone()], ..point.clone() },
                }));
            }
        }
        points
    }

    /// What the cases do whose simulations are all there, from the results of all points so far.
    fn join(&self, found: Vec<Consequence>) -> Vec<Consequence> {
        let mut found = found.into_iter();
        let mut finished = Vec::new();
        for fault in self.cases() {
            let has_two = Self::variants(fault).len() == 2;
            let mut whole = Consequence::default();
            for (condition, _) in &self.conditions {
                let Some(mut result) = found.next() else { return finished };
                if has_two {
                    let Some(leaking) = found.next() else { return finished };
                    result = result.or_leaking(leaking, *condition);
                }
                whole.absorb(result);
            }
            finished.push(whole);
        }
        finished
    }
}

impl Verification {
    /// What counts as a fault.
    #[must_use]
    pub const fn fault_rules(&self) -> &FaultRules {
        &self.fault_rules
    }

    /// Takes other rules for faults, such as another resistance.
    pub fn set_fault_rules(&mut self, rules: FaultRules) {
        self.fault_rules = rules;
    }

    /// Simulates the circuit with one fault after the other under every condition. The random
    /// samples of the specification are left out, and random functions of the netlist give the
    /// middle.
    ///
    /// It fails if the request makes no sense, or if it is cancelled before the circuit without a
    /// fault is finished. A fault without a solution is a result.
    pub fn faults(&self, settings: FaultSettings<'_>) -> SimResult<FaultReport> {
        let plan = Plan::new(self)?;
        let observer = Shifted { inner: settings.observer, before: 0, total: plan.total() };
        let batch = BatchSettings {
            jobs: settings.jobs,
            observer: &observer,
            // The table of ratings has names that no statement mentions.
            only_named: !plan.has_ratings,
            ..BatchSettings::new(settings.cancel)
        };
        let mut conditions = plan.cases().flat_map(|fault| {
            let count = Plan::variants(fault).len();
            plan.conditions.iter().flat_map(move |own| std::iter::repeat_n(own, count))
        });
        let mut found: Vec<Consequence> = Vec::new();
        let result = self.session.run_points(&plan.points(), &batch, |outcome: PointOutcome| {
            if matches!(outcome.failure(), Some(SimError::Cancelled)) {
                return Err(SimError::Cancelled);
            }
            if let Some((condition, limits)) = conditions.next() {
                found.push(Consequence::of(&self.requirements, limits, *condition, &outcome));
            }
            Ok(())
        });
        drop(conditions);
        let simulations = found.len();
        let finished = plan.join(found);
        let interrupted = match result {
            Err(SimError::Cancelled) if !finished.is_empty() => true,
            other => other.map(|()| false)?,
        };
        let mut finished = finished.into_iter();
        let nominal = finished.next().unwrap_or_default();
        let planned = plan.planned.faults.len();
        let pairs = plan.planned.faults.into_iter().zip(finished);
        let mut faults: Vec<_> =
            pairs.map(|(fault, consequence)| FaultResult { fault, consequence }).collect();
        // Those that are as bad as each other stay in the order of the netlist.
        faults.sort_by(|a, b| b.consequence.order(&a.consequence));
        Ok(FaultReport {
            nominal,
            faults,
            left_out: plan.planned.left_out,
            without_drift: plan.planned.without_drift,
            has_ratings: plan.has_ratings,
            planned,
            simulations,
            interrupted,
        })
    }

    /// Fails if [`faults`](Self::faults) would refuse the specification, and tells otherwise how
    /// many simulations it needs.
    pub fn check_faults(&self) -> SimResult<usize> {
        Plan::new(self).map(|plan| plan.total())
    }
}
