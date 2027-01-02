//! Finds values of parameters and elements with which a circuit keeps the limits of a
//! specification.
//!
//! The specification names what may change with `.variable`, and perhaps a measurement that should
//! be small or large with `.minimize` or `.maximize`. The
//! [guide](https://cyberdynecorp.github.io/ohmic/docs/guide/optimization/) describes it.
//!
//! ```
//! use ohmic_base::CancelToken;
//! use ohmic_session::LoadContext;
//! use ohmic_session::optimize::OptimizeSettings;
//! use ohmic_session::verify::{Specification, Verdict};
//!
//! let folder = std::env::temp_dir().join(format!("ohmic-optimize-{}", std::process::id()));
//! std::fs::create_dir_all(&folder)?;
//! let netlist = "Divider\n.param r=1k\nV1 in 0 10\nR1 in out {r}\nR2 out 0 1k\n.op\n\
//!                .meas op level find v(out)\n.end\n";
//! std::fs::write(folder.join("divider.cir"), netlist)?;
//! let text = ".netlist divider.cir\n.variable r min=100 max=10k series=E24\n\
//!             .limit level target=3.3 tol=2% unit=V\n";
//!
//! let specification = Specification::parse(folder.join("divider.spec"), text.to_owned());
//! let specification = specification.map_err(|messages| format!("{:?}", messages.diagnostics))?;
//! let (verification, messages) = specification.load(LoadContext::default());
//! let verification = verification.ok_or_else(|| format!("{:?}", messages.diagnostics))?;
//!
//! let cancel = CancelToken::default();
//! let optimum = verification.optimize(OptimizeSettings::new(&cancel))?;
//! assert_eq!(optimum.report.verdict, Verdict::Pass);
//! assert_eq!(optimum.values, [2000.0]);
//! # std::fs::remove_dir_all(&folder)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod evolution;
mod goals;
mod search;
mod space;
mod statement;
mod surrogate;

use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};

pub use space::{Scale, Series, Variable};
pub(crate) use statement::{Given, variable};

use crate::verify::{
    Bounds, Count, Judged, Report, Shifted, Verdict, Verification, applying, find,
};
use crate::{BatchObserver, BatchSettings, PointOutcome, Variation};
use goals::{Goal, Goals, Results};
use search::Search;

/// The sets of values that are tried at most, for each variable and once more, if nobody says how
/// many simulations there may be.
const TRIALS_PER_VARIABLE: usize = 200;

/// The measurement that should be as small or as large as possible.
#[derive(Clone, Debug)]
pub struct Objective {
    /// The name of the measurement as the specification has it.
    pub measurement: String,
    /// Whether it should be large, and not small.
    pub is_largest: bool,
    /// The unit for people, or nothing.
    pub unit: String,
    /// The conditions under which it counts, by their place in the list. The worst one decides.
    pub conditions: Vec<usize>,
}

impl Objective {
    /// Limits whose margin is larger for a better value.
    const fn bounds(&self) -> Bounds {
        let zero = Some(0.0);
        if self.is_largest {
            Bounds { least: zero, most: None, target: None }
        } else {
            Bounds { least: None, most: zero, target: None }
        }
    }
}

/// How to search. [`new`](Self::new) has the usual settings.
pub struct OptimizeSettings<'a> {
    /// See [`BatchSettings::jobs`]. Results never depend on it.
    pub jobs: usize,
    /// Stops the search, which then gives the best values so far.
    pub cancel: &'a CancelToken,
    /// Receives progress. Points count over the whole search.
    pub observer: &'a dyn BatchObserver,
    /// The most simulations. Each set of values needs one for each condition. Without a number
    /// there are up to 200 sets, and 200 more for each variable.
    pub simulations: Option<usize>,
    /// Chooses the random places at which the search looks. The same seed gives the same answer.
    pub seed: u64,
}

impl<'a> OptimizeSettings<'a> {
    /// Searches on every core with the usual number of simulations.
    #[must_use]
    pub fn new(cancel: &'a CancelToken) -> Self {
        Self { jobs: 0, cancel, observer: &(), simulations: None, seed: 1 }
    }
}

/// Why a search came to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Every limit holds, and nothing else was asked for.
    Met,
    /// The search found nothing better any more. The best values may be a local optimum.
    Settled,
    /// Every combination of values was tried, so there is nothing better.
    Exhausted,
    /// There were as many simulations as allowed.
    Limit,
    /// It was cancelled.
    Interrupted,
}

/// The best values that a search has found.
#[derive(Clone, Debug)]
pub struct Optimum {
    /// One value for each of [`Verification::variables`]. The circuit was simulated with exactly
    /// these.
    pub values: Vec<f64>,
    /// The limits with these values, without random samples.
    pub report: Report,
    /// The worst condition for the objective with its value, if there is an objective and it has
    /// a value everywhere.
    pub objective: Option<(usize, f64)>,
    /// Why the search ended.
    pub ending: Ending,
    /// How many sets of values were tried.
    pub tried: usize,
    /// How many simulations that took, one for each condition of each set.
    pub simulations: usize,
    /// What there is to know about the results with these values, with the condition.
    pub warnings: Vec<(usize, SimWarning)>,
}

/// What one set of values gave under all conditions.
#[derive(Default)]
struct Attempt {
    judged: Vec<Judged>,
    results: Results,
    /// The objective under each condition where it counts.
    objective: Vec<(usize, Option<f64>)>,
    warnings: Vec<(usize, SimWarning)>,
}

impl Verification {
    /// What a search may change.
    #[must_use]
    pub fn variables(&self) -> &[Variable] {
        &self.variables
    }

    /// What should be as small or as large as possible, if anything.
    #[must_use]
    pub const fn objective(&self) -> Option<&Objective> {
        self.objective.as_ref()
    }

    /// Looks for values of the variables with which every limit holds, and then for the best
    /// objective. The random samples of the specification are left out.
    ///
    /// It fails if the request makes no sense, or if it is cancelled before anything was tried.
    /// Limits that cannot be kept are a result: look at [`Report::verdict`].
    pub fn optimize(&self, settings: OptimizeSettings<'_>) -> SimResult<Optimum> {
        let plan = Plan::new(self, settings.simulations)?;
        let mut attempts: Vec<Attempt> = Vec::new();
        let mut simulate = |sets: &[Vec<f64>], results: &mut Vec<Results>| {
            let first = attempts.len();
            let outcome = plan.simulate(sets, &settings, &mut attempts);
            results.extend(attempts[first..].iter().map(|attempt| attempt.results.clone()));
            outcome
        };
        let goals = Goals::new(plan.goals());
        let mut search =
            Search::new(&self.variables, goals, plan.trials, settings.seed, &mut simulate);
        let ending = search.run(&self.start())?;
        let (best, tried) = (search.best, search.trials.len());
        let Some(values) = search.trials.get(best).map(|trial| trial.values.clone()) else {
            return Err(SimError::Cancelled);
        };
        drop(search);
        let attempt = attempts.swap_remove(best);
        let mut count = Count::new(&self.requirements, &plan.conditions);
        for judged in attempt.judged {
            count.add(&[judged], None);
        }
        Ok(Optimum {
            values,
            report: count.report(None, false, None),
            objective: self.worst(&attempt.objective),
            ending,
            tried,
            simulations: tried * plan.conditions.len(),
            warnings: attempt.warnings,
        })
    }

    /// Fails if [`optimize`](Self::optimize) would refuse this number of simulations, or if
    /// nothing may change.
    pub fn check_search(&self, simulations: Option<usize>) -> SimResult<()> {
        Plan::new(self, simulations).map(|_| ())
    }

    /// The most simulations of [`optimize`](Self::optimize) without a number of your own.
    #[must_use]
    pub fn usual_simulations(&self) -> usize {
        TRIALS_PER_VARIABLE * (self.variables.len() + 1) * self.needed_conditions().len()
    }

    /// The conditions where a limit or the objective counts, in ascending order.
    fn needed_conditions(&self) -> Vec<usize> {
        let is_needed = |at: &usize| {
            let objective = self.objective.iter().map(|objective| &objective.conditions);
            let mut lists = self.requirements.iter().map(|l| &l.conditions).chain(objective);
            lists.any(|conditions| conditions.binary_search(at).is_ok())
        };
        (0..self.conditions.len()).filter(is_needed).collect()
    }

    /// The netlist with these values of the variables.
    #[must_use]
    pub fn variation(&self, values: &[f64]) -> Variation {
        space::variation(&self.variables, values)
    }

    /// The values of the netlist, or the middle for an element.
    fn start(&self) -> Vec<f64> {
        let parameters = &self.session.deck().parameters;
        let value = |variable: &Variable| {
            let mut given = self.given.values();
            let given = given.find(|(name, _)| *name == variable.name).map(|(_, value)| value);
            let own = given.or_else(|| parameters.get(&variable.name).copied());
            own.unwrap_or_else(|| variable.value(0.5))
        };
        self.variables.iter().map(value).collect()
    }

    /// The worst value of the objective. None is worse than any.
    fn worst(&self, values: &[(usize, Option<f64>)]) -> Option<(usize, f64)> {
        let is_largest = self.objective.as_ref()?.is_largest;
        let values: Option<Vec<(usize, f64)>> =
            values.iter().map(|(at, value)| Some((*at, (*value)?))).collect();
        values?.into_iter().reduce(|worst, next| {
            let is_worse = if is_largest { next.1 < worst.1 } else { next.1 > worst.1 };
            if is_worse { next } else { worst }
        })
    }
}

impl Optimum {
    /// Whether every limit holds and the objective has a value.
    #[must_use]
    pub fn is_good(&self, verification: &Verification) -> bool {
        self.report.verdict == Verdict::Pass
            && (verification.objective.is_none() || self.objective.is_some())
    }
}

/// What to simulate for a set of values.
struct Plan<'a> {
    verification: &'a Verification,
    /// The conditions where a limit or the objective counts, in ascending order.
    conditions: Vec<usize>,
    /// The limits that apply under each of them.
    applying: Vec<Vec<usize>>,
    /// The most sets of values.
    trials: usize,
}

impl<'a> Plan<'a> {
    fn new(verification: &'a Verification, simulations: Option<usize>) -> SimResult<Self> {
        let request = |message: String| Err(SimError::Request(message));
        if verification.variables.is_empty() {
            return request(
                "the specification has no `.variable`, so nothing may change".to_owned(),
            );
        }
        let conditions = verification.needed_conditions();
        let most = simulations.unwrap_or_else(|| verification.usual_simulations());
        let trials = most / conditions.len().max(1);
        if trials == 0 {
            return request(format!(
                "one set of values needs {} simulations, one for each condition",
                conditions.len()
            ));
        }
        let limits = conditions.iter().map(|at| applying(&verification.requirements, *at));
        Ok(Self { verification, applying: limits.collect(), conditions, trials })
    }

    /// What the results of an attempt should be, in their order.
    fn goals(&self) -> Vec<Goal> {
        let mut goals = Vec::new();
        for (condition, limits) in self.conditions.iter().zip(&self.applying) {
            let bounds = limits.iter().map(|at| self.verification.requirements[*at].bounds);
            goals.extend(bounds.map(Goal::Within));
            if let Some(objective) = self.objective_at(*condition) {
                goals.push(if objective.is_largest { Goal::Largest } else { Goal::Smallest });
            }
        }
        goals
    }

    fn objective_at(&self, condition: usize) -> Option<&Objective> {
        let objective = self.verification.objective.as_ref();
        objective.filter(|objective| objective.conditions.binary_search(&condition).is_ok())
    }

    /// Simulates sets of values under every condition. Only complete sets are added.
    fn simulate(
        &self,
        sets: &[Vec<f64>],
        settings: &OptimizeSettings<'_>,
        attempts: &mut Vec<Attempt>,
    ) -> SimResult<()> {
        let point = |values: &Vec<f64>| {
            let change = self.verification.variation(values);
            let conditions = self.conditions.iter();
            conditions.map(move |at| self.verification.point(*at, None).combined(&change))
        };
        let points: Vec<Variation> = sets.iter().flat_map(point).collect();
        let observer = Shifted {
            inner: settings.observer,
            before: attempts.len() * self.conditions.len(),
            total: self.trials * self.conditions.len(),
        };
        let batch = BatchSettings {
            jobs: settings.jobs,
            observer: &observer,
            only_named: true,
            ..BatchSettings::new(settings.cancel)
        };
        let mut attempt = Attempt::default();
        self.verification.session.run_points(&points, &batch, |outcome| {
            if matches!(outcome.failure(), Some(SimError::Cancelled)) {
                return Err(SimError::Cancelled);
            }
            self.add(&mut attempt, &outcome);
            if attempt.judged.len() == self.conditions.len() {
                attempts.push(std::mem::take(&mut attempt));
            }
            Ok(())
        })
    }

    /// Adds the results under the next condition.
    fn add(&self, attempt: &mut Attempt, outcome: &PointOutcome) {
        let place = attempt.judged.len();
        let condition = self.conditions[place];
        let requirements = &self.verification.requirements;
        let judged = Judged::new(requirements, &self.applying[place], condition, outcome);
        attempt.results.extend(judged.findings.iter().map(|(_, finding)| finding.value()));
        if let Some(objective) = self.objective_at(condition) {
            let found = find(&objective.measurement, &objective.bounds(), outcome);
            // The other values of a failed simulation do not count either.
            let value = found.value().filter(|_| judged.failure.is_none());
            attempt.results.push(value);
            attempt.objective.push((condition, value));
        }
        for warning in outcome.analyses.iter().flat_map(|run| &run.warnings) {
            // A failure is a result, which the report shows.
            if !warning.is_failure() && !attempt.warnings.iter().any(|(_, known)| known == warning)
            {
                attempt.warnings.push((condition, warning.clone()));
            }
        }
        attempt.judged.push(judged);
    }
}

#[cfg(test)]
mod tests;
