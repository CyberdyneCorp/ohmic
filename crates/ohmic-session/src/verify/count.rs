//! Compares results with limits and counts them.

use ohmic_base::Severity;

use super::Requirement;
use super::limit::{Bounds, Finding};
use super::report::{Failure, LimitReport, Report, Yield};
use super::sampling::{Sampling, Stop, Verdict};
use super::tally::Tally;
use crate::PointOutcome;

/// Failed points that a report names. The others are only counted.
const NAMED_FAILURES: usize = 20;

/// The results of a sample under one condition.
#[derive(Clone, Debug)]
pub(crate) struct Judged {
    pub(crate) condition: usize,
    /// The limits that apply, by their place in the list, with what was found.
    pub(crate) findings: Vec<(usize, Finding)>,
    /// Why there are no results that count, if so.
    pub(crate) failure: Option<String>,
}

impl Judged {
    /// Compares one point with the limits that are `applying` there.
    pub(crate) fn new(
        requirements: &[Requirement],
        applying: &[usize],
        condition: usize,
        outcome: &PointOutcome,
    ) -> Self {
        let failure = failure(outcome);
        let finding = |&at: &usize| {
            let limit = &requirements[at];
            let finding = match &failure {
                Some(reason) => Finding::Nothing(reason.clone()),
                None => find(&limit.measurement, &limit.bounds, outcome),
            };
            (at, finding)
        };
        Self { condition, findings: applying.iter().map(finding).collect(), failure }
    }
}

/// The limits that apply under a condition, by their place in the list.
pub(crate) fn applying(requirements: &[Requirement], condition: usize) -> Vec<usize> {
    let limits = requirements.iter().enumerate();
    let own = limits.filter(|(_, limit)| limit.conditions.binary_search(&condition).is_ok());
    own.map(|(at, _)| at).collect()
}

/// What is known of one limit.
struct LimitState {
    tallies: Vec<(usize, Tally)>,
    /// The samples that keep this limit under every condition.
    good: usize,
}

/// What is known of all limits.
pub(crate) struct Count {
    limits: Vec<LimitState>,
    /// Finished samples, and those that keep all limits.
    pub(super) total: usize,
    pub(super) good: usize,
    pub(super) points: usize,
    failed: usize,
    failures: Vec<Failure>,
}

impl Count {
    /// Nothing yet, for these conditions in ascending order.
    pub(crate) fn new(requirements: &[Requirement], conditions: &[usize]) -> Self {
        let state = |limit: &Requirement| {
            let own = limit.conditions.iter().filter(|at| conditions.binary_search(at).is_ok());
            LimitState { tallies: own.map(|at| (*at, Tally::default())).collect(), good: 0 }
        };
        let limits = requirements.iter().map(state).collect();
        Self { limits, total: 0, good: 0, points: 0, failed: 0, failures: Vec::new() }
    }

    /// Adds a sample with its results under all conditions.
    pub(crate) fn add(&mut self, sample: &[Judged], number: Option<u64>) {
        let mut holds = vec![true; self.limits.len()];
        for Judged { condition, findings, failure } in sample {
            self.points += 1;
            if let Some(reason) = failure {
                self.failed += 1;
                if self.failures.len() < NAMED_FAILURES {
                    let (condition, reason) = (*condition, reason.clone());
                    self.failures.push(Failure { condition, sample: number, reason });
                }
            }
            for (limit, finding) in findings {
                holds[*limit] &= finding.holds();
                let tallies = &mut self.limits[*limit].tallies;
                if let Ok(place) = tallies.binary_search_by_key(condition, |(at, _)| *at) {
                    tallies[place].1.add(finding, number);
                }
            }
        }
        self.total += 1;
        self.good += usize::from(holds.iter().all(|holds| *holds));
        for (limit, holds) in self.limits.iter_mut().zip(holds) {
            limit.good += usize::from(holds);
        }
    }

    pub(crate) fn report(
        self,
        sampling: Option<Sampling>,
        interrupted: bool,
        stop: Option<Stop>,
    ) -> Report {
        let total = self.total;
        let share = |good| {
            let sampling = sampling.filter(|_| total > 0)?;
            Some(Yield { good, total, interval: sampling.interval(good, total), stop })
        };
        // Without samples each condition has been counted like one, which must be good.
        let verdict = |good| match sampling {
            _ if interrupted => Verdict::Undecided,
            Some(sampling) => sampling.verdict(good, total),
            None if good == total => Verdict::Pass,
            None => Verdict::Miss,
        };
        let limit = |limit: LimitState| LimitReport {
            verdict: (!limit.tallies.is_empty()).then(|| verdict(limit.good)),
            share: share(limit.good).filter(|_| !limit.tallies.is_empty()),
            tallies: limit.tallies,
        };
        Report {
            verdict: verdict(self.good),
            overall: share(self.good),
            limits: self.limits.into_iter().map(limit).collect(),
            points: self.points,
            failed: self.failed,
            failures: self.failures,
            interrupted,
        }
    }
}

/// Why a point has no results that count, if so.
pub(crate) fn failure(outcome: &PointOutcome) -> Option<String> {
    if let Some(error) = &outcome.error {
        // What the compiler says is more useful than that there was an error.
        let mut errors = outcome.diagnostics.iter().filter(|d| d.severity == Severity::Error);
        return Some(errors.next().map_or_else(|| error.to_string(), |d| d.message.clone()));
    }
    outcome.analyses.iter().find_map(|run| {
        let failed = run.warnings.iter().find(|warning| warning.is_failure());
        let reason = run.error.as_ref().map(ToString::to_string);
        let reason = reason.or_else(|| failed.map(ToString::to_string))?;
        Some(format!("{}: {reason}", run.spec.name()))
    })
}

/// The value of a measurement at a point. If several analyses give it, the worst one counts.
pub(crate) fn find(measurement: &str, bounds: &Bounds, outcome: &PointOutcome) -> Finding {
    let measurements = outcome.analyses.iter().flat_map(|run| &run.measurements);
    let own = measurements.filter(|found| found.name.eq_ignore_ascii_case(measurement));
    let findings = own.map(|found| Finding::new(found.value.clone(), bounds));
    let worst =
        findings.reduce(|worst, next| if next.is_worse_than(&worst) { next } else { worst });
    worst.unwrap_or_else(|| {
        let mut errors = outcome.diagnostics.iter().filter(|d| d.severity == Severity::Error);
        let reason = errors.next().map(|error| error.message.clone());
        Finding::Nothing(reason.unwrap_or_else(|| "it was not measured".to_owned()))
    })
}
