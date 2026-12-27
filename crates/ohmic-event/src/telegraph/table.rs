//! The answers of a line that have no closed form, as polynomials in the
//! logarithm of the time.
//!
//! They are made when a transient analysis first needs them, since their
//! [inversion](super::inversion) takes about a thousand times as long as a look
//! at the table.

use std::f64::consts::{LN_2, PI};
use std::sync::OnceLock;

use super::inversion::{Arrival, Waves};

/// Coefficients of a polynomial.
const TERMS: usize = 10;
/// The error of an answer times its time, as a share of the larger of 1 and the
/// answer times its time.
const TOLERANCE: f64 = 1e-9;
/// How often an interval may be cut in half.
const DEEPEST: u32 = 12;
/// A table begins at this share of the time in which nothing special happens.
const BEGIN: f64 = 0.004;
/// It begins at the latest and ends after these shares of the delay, for steps
/// that are much shorter or much longer than that. A line of a few centimetres in
/// an analysis of seconds has seen 1e11 delays, and a decade costs less than a
/// millisecond.
const RANGE: [f64; 2] = [1e-10, 1e15];

/// An interval of time, and Chebyshev coefficients of `N` functions there.
#[derive(Clone, Debug)]
struct Cell<const N: usize> {
    from: f64,
    to: f64,
    /// The logarithms of both.
    logarithms: [f64; 2],
    terms: [[f64; N]; TERMS],
    /// The shortest interval from here on.
    shortest: f64,
}

/// `N` functions of time.
#[derive(Clone, Debug)]
struct Curve<const N: usize>(Vec<Cell<N>>);

impl<const N: usize> Curve<N> {
    /// Reads `function` between two times.
    fn new(from: f64, to: f64, function: impl Fn(f64) -> [f64; N]) -> Self {
        let count = ((to / from).ln() / LN_2).ceil().max(1.0);
        let width = (to / from).ln() / count;
        let place = |k: f64| k.mul_add(width, from.ln());
        // The next interval is the last one of the list.
        let starts = (0..count as u32).rev().map(f64::from);
        let mut waiting: Vec<_> = starts.map(|k| (place(k), place(k + 1.0), 0)).collect();
        let mut cells: Vec<Cell<N>> = Vec::new();
        while let Some((low, high, depth)) = waiting.pop() {
            let (terms, is_fine) = fit(low, high, &function);
            if is_fine || depth == DEEPEST {
                let from = cells.last().map_or(from, |cell| cell.to);
                let logarithms = [low, high];
                cells.push(Cell { from, to: high.exp(), logarithms, terms, shortest: 0.0 });
            } else {
                let middle = f64::midpoint(low, high);
                waiting.extend([(middle, high, depth + 1), (low, middle, depth + 1)]);
            }
        }
        let mut shortest = f64::INFINITY;
        for cell in cells.iter_mut().rev() {
            shortest = shortest.min(cell.to - cell.from);
            cell.shortest = shortest;
        }
        Self(cells)
    }

    /// The interval of this time. Nothing before and after the table.
    fn cell(&self, time: f64) -> Option<&Cell<N>> {
        let index = self.0.partition_point(|cell| cell.to <= time);
        self.0.get(index).filter(|cell| cell.from <= time)
    }

    /// The end of a span from `time` in which the functions are smooth, if the
    /// table knows one.
    fn end(&self, time: f64) -> Option<f64> {
        self.cell(time).map(|cell| cell.to)
    }

    /// The length of any span from `time` on in which the functions are smooth.
    fn smooth(&self, time: f64) -> f64 {
        self.cell(time).map_or(time, |cell| cell.shortest)
    }
}

impl<const N: usize> Cell<N> {
    fn at(&self, time: f64) -> [f64; N] {
        let [low, high] = self.logarithms;
        let x = (2.0 * time.ln() - low - high) / (high - low);
        // The recursion of Clenshaw.
        let (mut next, mut after) = ([0.0; N], [0.0; N]);
        for terms in self.terms[1..].iter().rev() {
            let new = std::array::from_fn(|n| 2.0 * x * next[n] - after[n] + terms[n]);
            (after, next) = (next, new);
        }
        std::array::from_fn(|n| (x * next[n] - after[n] + self.terms[0][n]) / time)
    }
}

/// The coefficients of a function times its time between two logarithms, and
/// whether they are enough.
fn fit<const N: usize>(
    low: f64,
    high: f64,
    function: impl Fn(f64) -> [f64; N],
) -> ([[f64; N]; TERMS], bool) {
    let mut terms = [[0.0; N]; TERMS];
    let mut largest = [1.0_f64; N];
    for k in 0..TERMS {
        let angle = PI * (k as f64 + 0.5) / TERMS as f64;
        let time = (f64::midpoint(low, high) + (high - low) / 2.0 * angle.cos()).exp();
        let values = function(time).map(|value| time * value);
        for (order, terms) in terms.iter_mut().enumerate() {
            let share = if order == 0 { 1.0 } else { 2.0 } / TERMS as f64;
            let weight = share * (order as f64 * angle).cos();
            terms.iter_mut().zip(values).for_each(|(term, value)| *term += weight * value);
        }
        largest.iter_mut().zip(values).for_each(|(most, value)| *most = most.max(value.abs()));
    }
    let is_small = |terms: &[f64; N]| {
        terms.iter().zip(largest).all(|(term, largest)| term.abs() <= TOLERANCE * largest)
    };
    (terms, terms[TERMS - 2..].iter().all(is_small))
}

/// `own`, `wave` and `drop` of the [kernel](super::kernel).
#[derive(Debug)]
pub(super) struct Table {
    waves: Waves,
    arrival: Arrival,
    own_scale: f64,
    /// See [`RANGE`].
    range: [f64; 2],
    own: OnceLock<Curve<1>>,
    far: OnceLock<Curve<2>>,
}

impl Table {
    /// The answers of `waves` with this delay.
    pub(super) fn new(waves: Waves, arrival: Arrival, delay: f64) -> Self {
        let own_scale = waves.own_scale();
        let range = RANGE.map(|share| share * delay);
        Self { waves, arrival, own_scale, range, own: OnceLock::new(), far: OnceLock::new() }
    }

    fn own_curve(&self) -> &Curve<1> {
        self.own.get_or_init(|| {
            let [begin, end] = self.range;
            let begin = begin.min(BEGIN * self.own_scale);
            Curve::new(begin, end, |t| [self.waves.own(t)])
        })
    }

    fn far_curve(&self) -> &Curve<2> {
        self.far.get_or_init(|| {
            let [begin, end] = self.range;
            let begin = begin.min(BEGIN * self.arrival.scale);
            Curve::new(begin, end, |after| self.waves.far(&self.arrival, after))
        })
    }

    pub(super) fn own(&self, t: f64) -> f64 {
        let cell = self.own_curve().cell(t);
        cell.map_or_else(|| self.waves.own(t), |cell| cell.at(t)[0])
    }

    pub(super) fn far(&self, after: f64) -> [f64; 2] {
        let cell = self.far_curve().cell(after);
        cell.map_or_else(|| self.waves.far(&self.arrival, after), |cell| cell.at(after))
    }

    /// The end of a span from `t` in which `own` is smooth.
    pub(super) fn own_end(&self, t: f64) -> f64 {
        if t < self.own_scale {
            return self.own_scale;
        }
        self.own_curve().end(t).unwrap_or(2.0 * t)
    }

    /// The same for `wave` and `drop`.
    pub(super) fn far_end(&self, after: f64) -> f64 {
        if after < self.arrival.scale {
            return self.arrival.scale;
        }
        self.far_curve().end(after).unwrap_or(2.0 * after)
    }

    /// The length of a span in which all answers are smooth from now on, at the
    /// time `t` and thus `after` the delay.
    pub(super) fn age(&self, t: f64, after: f64) -> f64 {
        self.own_curve().smooth(t).min(self.far_curve().smooth(after))
    }
}

#[cfg(test)]
mod tests {
    use super::super::growth::Growth;
    use super::super::law::Telegraph;
    use super::*;

    /// A line that is short beside the analysis, or long beside its steps, still
    /// finds its answers in the table.
    #[test]
    fn a_table_covers_short_and_long_analyses() {
        for growth in [
            Growth { skin: 1e-3, leak: 0.0, cutoff: 1e13 },
            Growth { skin: 0.0, leak: 1.2e-13, cutoff: 1e13 },
        ] {
            let line = Telegraph {
                resistance: 0.0,
                inductance: 2.5e-9,
                conductance: 0.0,
                capacitance: 1e-12,
                growth,
            };
            let waves = Waves::new(&line);
            let table = Table::new(waves, waves.arrival(), 50e-12);
            for t in [1e-19, 1e-3, 1.0, 1e4] {
                let is_there = table.own_curve().cell(t).is_some();
                assert!(is_there && table.far_curve().cell(t).is_some(), "{t} {growth:?}");
                let exact = waves.own(t);
                assert!((table.own(t) - exact).abs() <= 1e-7 * exact.abs(), "{t} {growth:?}");
            }
        }
    }

    /// The table has the answers of the direct inversion, also outside its range.
    #[test]
    fn a_table_replaces_the_inversion() {
        for growth in [
            Growth { skin: 1e-5, leak: 0.0, cutoff: 1e13 },
            Growth { skin: 3e-4, leak: 1.2e-11, cutoff: 1e13 },
            Growth { skin: 0.0, leak: 1.2e-11, cutoff: 5e9 },
        ] {
            let line = Telegraph {
                resistance: 0.0,
                inductance: 250e-9,
                conductance: 0.0,
                capacitance: 80e-12,
                growth,
            };
            let waves = Waves::new(&line);
            let arrival = waves.arrival();
            let table = Table::new(waves, arrival, 5e-9);
            let near = |found: f64, exact: f64, scale: f64| {
                assert!((found - exact).abs() <= 1e-7 * scale, "{found} {exact} {growth:?}");
            };
            for exponent in -23..=34 {
                let t = 5e-9 * 10.0_f64.powf(0.47 * f64::from(exponent));
                let exact = waves.own(t);
                near(table.own(t), exact, exact.abs());
                let exact = waves.far(&arrival, t);
                for (found, exact) in table.far(t).into_iter().zip(exact) {
                    near(found, exact, exact.abs() + 1e-3 / t);
                }
            }
        }
    }
}
