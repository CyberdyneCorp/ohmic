//! What changes of the parts do to a measurement, and what they do together.

use super::{Origin, Source};
use crate::verify::{Bounds, Finding};

/// How far the results at both ends may be from a straight line, as a part of the change.
const STRAIGHT: f64 = 0.1;

/// A change must be so many times the error of the solver to count.
const ABOVE_ERROR: f64 = 3.0;

/// The error that every result has from rounding, as a part of it.
const ROUNDING: f64 = 1e-9;

/// How good the result for one part is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Twice the change would do twice as much.
    Linear,
    /// Both ends do not do the same in opposite directions, so that the sums are rough.
    Curved,
    /// The result changes less than the solver is exact. The numbers mean nothing but that.
    Lost,
    /// The result does not change at all.
    None,
    /// At one end or both there is no result.
    Missing,
}

/// What one source does.
#[derive(Clone, Debug)]
pub struct Effect {
    /// The source by its place in [`Ranking::sources`](super::Ranking::sources).
    pub source: usize,
    /// How much the measurement changes at the upper end, or why it has no value there.
    pub up: Result<f64, String>,
    /// The same at the lower end.
    pub down: Result<f64, String>,
    /// How good these numbers are.
    pub state: State,
    /// Whether the sums count it.
    pub counts: bool,
    /// What it adds to the standard deviation, by itself.
    pub deviation: f64,
    /// Its part of the variance, from 0 to 1. Zero if it does not count.
    pub share: f64,
}

/// The standard deviation of the parabola through both ends and the middle. Without its bend, a
/// result that rises at both ends would have no spread.
fn spread(up: f64, down: f64, source: &Source) -> f64 {
    let slope = (up - down) / 2.0 * source.deviation;
    let bend = f64::midpoint(up, down) * source.deviation.powi(2);
    slope.hypot(bend * (source.kurtosis - 1.0).sqrt())
}

impl Effect {
    /// The larger one of both changes, without its sign. No value is larger than any.
    #[must_use]
    pub fn size(&self) -> f64 {
        let size =
            |change: &Result<f64, String>| change.as_ref().map_or(f64::INFINITY, |v| v.abs());
        size(&self.up).max(size(&self.down))
    }

    /// How far it can lower the measurement and raise it.
    fn range(&self) -> (f64, f64) {
        let [up, down] = [&self.up, &self.down].map(|change| *change.as_ref().unwrap_or(&0.0));
        (up.min(down).min(0.0), up.max(down).max(0.0))
    }

    fn is_sum(&self) -> bool {
        self.counts && matches!(self.state, State::Linear | State::Curved)
    }
}

/// What all sources do to a measurement under one condition.
#[derive(Clone, Debug)]
pub struct Effects {
    /// The condition by its place in the list.
    pub condition: usize,
    /// The result without any change.
    pub nominal: Finding,
    /// Changes below this are lost in the tolerances of the solver.
    pub floor: f64,
    /// The sources, the largest effect first.
    pub effects: Vec<Effect>,
    /// The result if everything that counts changes in the bad direction at once, as far as the
    /// circuit is linear.
    pub lowest: f64,
    /// The same in the other direction.
    pub highest: f64,
    /// The standard deviation of the result if the sources are independent.
    pub deviation: f64,
    /// Whether the sums lack a source, as there was no result with it.
    pub is_incomplete: bool,
}

impl Effects {
    /// The result without changes, and its value with a more exact solver.
    pub(super) fn new(condition: usize, nominal: Finding, exact: Option<f64>, reltol: f64) -> Self {
        let value = nominal.value().unwrap_or(f64::NAN);
        let error = exact.map_or(reltol * value.abs(), |exact| ABOVE_ERROR * (exact - value).abs());
        Self {
            condition,
            floor: error.max(ROUNDING * value.abs()),
            nominal,
            effects: Vec::new(),
            lowest: value,
            highest: value,
            deviation: 0.0,
            is_incomplete: false,
        }
    }

    /// Works out the effects from the results at the `ends` of every source.
    pub(super) fn fill<'a>(
        &mut self,
        sources: &[Source],
        counts_assumed: bool,
        ends: impl Fn(usize) -> [&'a Finding; 2],
    ) {
        let Some(nominal) = self.nominal.value() else { return };
        for (at, source) in sources.iter().enumerate() {
            let change = |finding: &Finding| match finding {
                Finding::Value { value, .. } => Ok(value - nominal),
                Finding::Nothing(reason) => Err(reason.clone()),
            };
            let [up, down] = ends(at).map(change);
            let deviation = match (&up, &down) {
                (Ok(up), Ok(down)) => spread(*up, *down, source),
                _ => 0.0,
            };
            let counts = counts_assumed || source.origin != Origin::Assumed;
            let state = self.state(&up, &down);
            self.effects.push(Effect {
                source: at,
                up,
                down,
                state,
                counts,
                deviation,
                share: 0.0,
            });
        }
        self.effects.sort_by(|a, b| b.size().total_cmp(&a.size()));
        let counted = || self.effects.iter().filter(|effect| effect.is_sum());
        let variance: f64 = counted().map(|effect| effect.deviation.powi(2)).sum();
        self.lowest = nominal + counted().map(|effect| effect.range().0).sum::<f64>();
        self.highest = nominal + counted().map(|effect| effect.range().1).sum::<f64>();
        self.deviation = variance.sqrt();
        let is_missing = |effect: &Effect| effect.counts && effect.state == State::Missing;
        self.is_incomplete = self.effects.iter().any(is_missing);
        for effect in self.effects.iter_mut().filter(|effect| effect.is_sum() && variance > 0.0) {
            effect.share = effect.deviation.powi(2) / variance;
        }
    }

    fn state(&self, up: &Result<f64, String>, down: &Result<f64, String>) -> State {
        let (Ok(up), Ok(down)) = (up, down) else { return State::Missing };
        let size = up.abs().max(down.abs());
        if size == 0.0 {
            State::None
        } else if size <= self.floor {
            State::Lost
        } else if (up + down).abs() > (STRAIGHT * (up.abs() + down.abs())).max(self.floor) {
            State::Curved
        } else {
            State::Linear
        }
    }

    /// The distance from the worst case to the nearest limit, negative beyond it. No result is
    /// worse than any.
    #[must_use]
    pub fn margin(&self, bounds: &Bounds) -> f64 {
        if self.nominal.value().is_none() {
            return f64::NEG_INFINITY;
        }
        bounds.margin(self.lowest).min(bounds.margin(self.highest))
    }

    /// The source that pushes the result furthest beyond the limit that the worst case breaks most.
    pub(super) fn largest_push(&self, bounds: &Bounds) -> Option<usize> {
        let below = bounds.least.map_or(f64::NEG_INFINITY, |least| least - self.lowest);
        let above = bounds.most.map_or(f64::NEG_INFINITY, |most| self.highest - most);
        if below.max(above).is_nan() || below.max(above) <= 0.0 {
            return None;
        }
        let push = |effect: &&Effect| {
            let (down, up) = effect.range();
            if above >= below { up } else { -down }
        };
        let counted = self.effects.iter().filter(|effect| effect.is_sum());
        let largest = counted.max_by(|a, b| push(a).total_cmp(&push(b)))?;
        (push(&largest) > 0.0).then_some(largest.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(value: f64) -> Finding {
        Finding::Value { value, margin: 0.0 }
    }

    fn source(origin: Origin) -> Source {
        Source {
            name: String::new(),
            nominal: 1.0,
            reach: 0.1,
            deviation: 0.5,
            kurtosis: 3.0,
            origin,
        }
    }

    #[test]
    fn sums_count_what_is_given_and_real() {
        let mut effects = Effects::new(0, value(10.0), Some(10.0 - 1e-3), 1e-3);
        let given = || source(Origin::Netlist);
        let sources = [given(), given(), given(), source(Origin::Assumed), given()];
        let ends = [[11.0, 9.0], [10.0, 12.0], [10.002, 9.998], [90.0, -70.0], [10.0, 10.0]];
        let ends = ends.map(|pair| pair.map(value));
        effects.fill(&sources, false, |at| [&ends[at][0], &ends[at][1]]);
        let states: Vec<_> = effects.effects.iter().map(|e| (e.source, e.state)).collect();
        let expected = [State::Linear, State::Curved, State::Linear, State::Lost, State::None];
        assert_eq!(states, [3, 1, 0, 2, 4].into_iter().zip(expected).collect::<Vec<_>>());
        assert_eq!((effects.lowest, effects.highest), (9.0, 13.0));
        // The bent one has the slope 1 and the bend 1, whose variance is twice 0.5 to the fourth.
        let bent: f64 = 0.25 + 0.125;
        assert!((effects.deviation - (0.25 + bent).sqrt()).abs() < 1e-12);
        let shares = [bent / (0.25 + bent), 0.25 / (0.25 + bent)];
        let own = effects.effects[1..3].iter().zip(shares);
        assert!(own.clone().all(|(effect, share)| (effect.share - share).abs() < 1e-12));
        let most = |most| Bounds { most: Some(most), ..Bounds::default() };
        assert_eq!(effects.largest_push(&most(12.0)), Some(1));
        assert_eq!(effects.largest_push(&most(13.5)), None);
        let least = Bounds { least: Some(9.5), ..Bounds::default() };
        assert_eq!(effects.largest_push(&least), Some(0));
    }

    #[test]
    fn a_source_without_a_result_is_first_and_leaves_the_sums_incomplete() {
        let mut effects = Effects::new(0, value(1.0), Some(1.0), 1e-3);
        let sources = [source(Origin::Netlist), source(Origin::Netlist)];
        let (good, none) = ([value(1.1), value(0.9)], Finding::Nothing("no edge".to_owned()));
        effects.fill(&sources, false, |at| {
            if at == 0 { [&good[0], &good[1]] } else { [&none, &good[1]] }
        });
        assert!(effects.is_incomplete);
        assert_eq!((effects.effects[0].source, effects.effects[0].state), (1, State::Missing));
        assert!((effects.highest - 1.1).abs() < 1e-12);
    }
}
