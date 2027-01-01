//! Tells which of two attempts is better.

use std::cmp::Ordering;

use crate::verify::Bounds;

/// What one result of an attempt should be.
#[derive(Clone, Copy, Debug)]
pub(super) enum Goal {
    /// Within limits.
    Within(Bounds),
    /// As small as possible.
    Smallest,
    /// As large as possible.
    Largest,
}

/// The results of an attempt, one for each goal. A simulation that failed gives none.
pub(super) type Results = Vec<Option<f64>>;

/// All goals, with the size of what counts as far away from each.
#[derive(Clone, Debug)]
pub(super) struct Goals {
    goals: Vec<Goal>,
    sizes: Vec<f64>,
}

/// How good an attempt is, by the rules of Deb (Comput. Methods Appl. Mech. Eng. 186, 2000): one
/// that keeps all limits is better than one that does not. Of two that do, the objective decides,
/// and of two that do not, the sum of what is missing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Score {
    /// Results without a number.
    pub(super) missing: usize,
    /// The distances beyond all limits, without a unit. Zero if every limit holds.
    pub(super) beyond: f64,
    /// The objective at its worst, turned so that less is better. Zero without one.
    pub(super) cost: f64,
}

impl Goals {
    pub(super) fn new(goals: Vec<Goal>) -> Self {
        let size = |goal: &Goal| match goal {
            Goal::Within(Bounds { least, most, .. }) => {
                let sizes = [least, most].map(|bound| bound.map_or(0.0, f64::abs));
                sizes[0].max(sizes[1])
            }
            _ => 1.0,
        };
        Self { sizes: goals.iter().map(size).collect(), goals }
    }

    /// Whether something should be as small or large as possible.
    pub(super) fn has_objective(&self) -> bool {
        self.goals.iter().any(|goal| !matches!(goal, Goal::Within(_)))
    }

    /// Finds a size for limits of zero, which have none of their own, from the first results.
    pub(super) fn settle<'a>(&mut self, results: impl Iterator<Item = &'a Results> + Clone) {
        for (at, size) in self.sizes.iter_mut().enumerate().filter(|(_, size)| **size == 0.0) {
            let found = results.clone().filter_map(|results| results[at]).map(f64::abs);
            let largest = found.fold(0.0, f64::max);
            *size = if largest > 0.0 { largest } else { 1.0 };
        }
    }

    pub(super) fn score(&self, results: &[Option<f64>]) -> Score {
        self.score_within(results, 0.0)
    }

    /// The score if each limit were tighter by this share of its size.
    pub(super) fn score_within(&self, results: &[Option<f64>], tighter: f64) -> Score {
        let mut score = Score { missing: 0, beyond: 0.0, cost: f64::NEG_INFINITY };
        for ((goal, size), result) in self.goals.iter().zip(&self.sizes).zip(results) {
            let Some(value) = *result else {
                score.missing += 1;
                continue;
            };
            match goal {
                Goal::Within(bounds) => {
                    let room = bounds.least.zip(bounds.most).map(|(least, most)| most - least);
                    let edge = (tighter * size).min(room.unwrap_or(f64::INFINITY) / 2.0);
                    let beyond = (edge - bounds.margin(value)).max(0.0);
                    // The logarithm keeps one result that is far off from hiding all others.
                    score.beyond += (beyond / size.max(f64::MIN_POSITIVE)).ln_1p();
                }
                Goal::Smallest => score.cost = score.cost.max(value),
                Goal::Largest => score.cost = score.cost.max(-value),
            }
        }
        if score.cost == f64::NEG_INFINITY {
            score.cost = 0.0;
        }
        score
    }
}

/// The part by which a result must be better for a search to go on in the same way.
const CLEAR: f64 = 1e-4;

impl Score {
    /// The worst of all.
    pub(super) const NONE: Self =
        Self { missing: usize::MAX, beyond: f64::INFINITY, cost: f64::INFINITY };

    /// Whether every limit holds.
    pub(super) fn is_met(&self) -> bool {
        self.missing == 0 && self.beyond == 0.0
    }

    /// Less is better.
    pub(super) fn order(&self, other: &Self) -> Ordering {
        let limits = self.missing.cmp(&other.missing).then(self.beyond.total_cmp(&other.beyond));
        // The objective says nothing about attempts that keep no limits.
        limits.then_with(|| match self.is_met() {
            true => self.cost.total_cmp(&other.cost),
            false => Ordering::Equal,
        })
    }

    pub(super) fn is_better_than(&self, other: &Self) -> bool {
        self.order(other) == Ordering::Less
    }

    /// Whether this is better than `other` by more than the noise of a simulation.
    pub(super) fn is_clearly_better_than(&self, other: &Self) -> bool {
        if !self.is_better_than(other) || self.missing < other.missing {
            return self.is_better_than(other);
        }
        if other.is_met() {
            other.cost - self.cost > CLEAR * other.cost.abs()
        } else {
            self.is_met() || self.beyond < (1.0 - CLEAR) * other.beyond
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_least(least: f64) -> Goal {
        Goal::Within(Bounds { least: Some(least), ..Bounds::default() })
    }

    #[test]
    fn limits_go_before_the_objective() {
        let goals = Goals::new(vec![at_least(10.0), Goal::Smallest, Goal::Smallest]);
        let score = |values: [f64; 3]| goals.score(&values.map(Some));
        let (good, cheap) = (score([10.0, 5.0, 7.0]), score([11.0, 6.0, 6.0]));
        assert!(good.is_met() && cheap.is_better_than(&good), "the worst of several counts");
        let near = score([9.0, 0.0, 0.0]);
        assert!(!near.is_met() && good.is_better_than(&near));
        assert!(near.is_better_than(&score([8.0, -9.0, -9.0])));
        let nothing = goals.score(&[Some(12.0), None, Some(1.0)]);
        assert!(near.is_better_than(&nothing) && nothing.is_better_than(&Score::NONE));
        assert!(!good.is_better_than(&good) && !near.is_better_than(&near));
    }

    #[test]
    fn small_gains_are_not_clear() {
        let goals = Goals::new(vec![at_least(1.0), Goal::Largest]);
        let score = |limit, objective| goals.score(&[Some(limit), Some(objective)]);
        let base = score(1.0, 100.0);
        assert!(score(1.0, 101.0).is_clearly_better_than(&base));
        let little = score(1.0, 100.001);
        assert!(little.is_better_than(&base) && !little.is_clearly_better_than(&base));
        assert!(base.is_clearly_better_than(&score(1.0 - 1e-9, 0.0)));
    }

    #[test]
    fn a_limit_of_zero_gets_its_size_from_results() {
        let mut goals = Goals::new(vec![at_least(0.0)]);
        let results = [vec![Some(-2e-6)], vec![None], vec![Some(1e-6)]];
        goals.settle(results.iter());
        assert_eq!(goals.score(&[Some(-2e-6)]).beyond, 1_f64.ln_1p());
        assert!(goals.score(&[Some(0.0)]).is_met());
        assert!(!goals.score_within(&[Some(0.0)], 0.1).is_met());
    }
}
