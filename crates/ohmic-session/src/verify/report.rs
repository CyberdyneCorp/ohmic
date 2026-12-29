//! The answer to a specification.

use super::binomial::Interval;
use super::limit::Finding;
use super::sampling::{Stop, Verdict};
use super::tally::Tally;

/// What came out for all limits.
#[derive(Clone, Debug)]
pub struct Report {
    /// The whole answer. Only [`Verdict::Pass`] means that the circuit is good.
    pub verdict: Verdict,
    /// One entry for each of [`Verification::requirements`](super::Verification::requirements).
    pub limits: Vec<LimitReport>,
    /// The yield, if there were random samples.
    pub overall: Option<Yield>,
    /// How many points were simulated.
    pub points: usize,
    /// How many of them failed as a whole, for instance because they did not converge. Each
    /// counts as missed for every limit that applies there.
    pub failed: usize,
    /// The first of those.
    pub failures: Vec<Failure>,
    /// Whether the run was cancelled. The rest is about what was finished before.
    pub interrupted: bool,
}

/// The share of good samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Yield {
    /// Samples within every limit under every condition where it applies.
    pub good: usize,
    /// All samples.
    pub total: usize,
    /// What the true yield is likely to be.
    pub interval: Interval,
    /// Why the run ended before the number of samples that was asked for, if it did.
    pub stop: Option<Stop>,
}

impl Yield {
    /// The share of good samples. After an early stop it is slightly biased; the interval is
    /// not.
    #[must_use]
    pub fn share(&self) -> f64 {
        self.good as f64 / self.total as f64
    }
}

/// What came out for one limit.
#[derive(Clone, Debug)]
pub struct LimitReport {
    /// The answer for this limit alone. `None` if it was not looked at, because only some
    /// conditions were selected.
    pub verdict: Option<Verdict>,
    /// The yield if this were the only limit.
    pub share: Option<Yield>,
    /// The results under each of [`Requirement::conditions`](super::Requirement::conditions),
    /// with the place of the condition in the list of all.
    pub tallies: Vec<(usize, Tally)>,
}

/// The worst result of a limit.
#[derive(Clone, Debug, PartialEq)]
pub struct WorstPoint {
    /// The place of its condition in the list.
    pub condition: usize,
    /// The number of the sample, from 1, if there are random samples.
    pub sample: Option<u64>,
    /// What was found.
    pub finding: Finding,
}

impl LimitReport {
    /// The worst result over all conditions and samples, the first of several.
    #[must_use]
    pub fn worst(&self) -> Option<WorstPoint> {
        let mut found: Option<WorstPoint> = None;
        for (condition, tally) in &self.tallies {
            let Some(worst) = &tally.worst else { continue };
            if found.as_ref().is_none_or(|found| worst.finding.is_worse_than(&found.finding)) {
                let finding = worst.finding.clone();
                found = Some(WorstPoint { condition: *condition, sample: worst.sample, finding });
            }
        }
        found
    }
}

/// A point that gave no results.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// The place of its condition in the list.
    pub condition: usize,
    /// The number of the sample, from 1, if there are random samples.
    pub sample: Option<u64>,
    /// What went wrong.
    pub reason: String,
}
