//! The equations for a better start of the period.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::Topology;
use ohmic_engine::toolkit::eigenvalues;

use super::bundle::Bundle;
use super::dense::Dense;
use super::pass::Column;
use crate::settings::MOST_VALUES;

/// A gain above this means that the equations are singular but for rounding
/// errors. A resonance would need as many periods to settle.
const MOST_GAIN: f64 = 1e9;
/// Steps of inverse iteration.
const GAIN_STEPS: usize = 3;
/// Spreads the first vector of it.
const GOLDEN: f64 = 0.618_034;

/// The equations that hold a charge. The charges there are the state.
#[derive(Clone, Debug, Default)]
pub(super) struct States {
    /// The equation of each state, ascending.
    pub(super) rows: Vec<usize>,
    /// The charge that belongs to a change by one volt or ampere, which gives
    /// all states like units.
    pub(super) scale: Vec<f64>,
}

impl States {
    /// Takes the rows marked in `has_charge`. `capacitances` belong to the
    /// slots of the matrix.
    pub(super) fn new(topology: &Topology, has_charge: &[bool], capacitances: &[f64]) -> Self {
        let mut sums = vec![0.0; has_charge.len()];
        for (&(row, column), value) in topology.entries.iter().zip(capacitances) {
            if !column.is_ground() {
                sums[row.index()] += value.abs();
            }
        }
        let rows: Vec<usize> = (1..has_charge.len()).filter(|&row| has_charge[row]).collect();
        let largest = sums.iter().copied().fold(0.0, f64::max);
        let scale = |&row: &usize| match sums[row] {
            0.0 if largest > 0.0 => largest,
            0.0 => 1.0,
            sum => sum,
        };
        Self { scale: rows.iter().map(scale).collect(), rows }
    }

    /// The states of a vector of charges, in like units.
    fn scaled(&self, charges: &[f64]) -> Vec<f64> {
        self.rows.iter().zip(&self.scale).map(|(&row, scale)| charges[row] / scale).collect()
    }

    /// A column for each state.
    pub(super) fn bundle(&self, unknowns: usize) -> Bundle {
        let state = |(&row, &scale): (&usize, &f64)| {
            let mut charges = vec![0.0; unknowns];
            charges[row] = scale;
            Column::new(charges, 0.0)
        };
        Bundle::new(self.rows.iter().zip(&self.scale).map(state).collect())
    }

    /// Fails if the columns would take too much memory.
    pub(super) fn check_storage(&self, unknowns: usize) -> SimResult<()> {
        let count = self.rows.len() + 1;
        // Four vectors for each column. The dense matrix has rows, values and
        // two factors.
        if count.saturating_mul(4 * unknowns + 4 * count) <= MOST_VALUES {
            return Ok(());
        }
        Err(SimError::Request(format!(
            "`.pss` cannot shoot with {} charges, because the matrix between the ends of the \
             period would take too much memory; use `.tran` until the circuit has settled",
            self.rows.len()
        )))
    }
}

/// How a change at the start of the period arrives at its end:
/// `(I - M) z - v s = gap`, where `s` is the relative change of an unknown
/// period. The change of the start must not run along the waveform then, which
/// would only shift the phase.
///
/// `M` is a product `C S^T` with a column for each one that is kept, often far
/// fewer than states. With `y = S^T z` the solution is `z = gap + v s + C y`,
/// and only the equations for `y` and `s` need factors.
pub(super) struct System {
    states: States,
    /// The derivatives at the end of the period.
    bundle: Bundle,
    /// Those by the unknown period.
    stretched: Option<Column>,
    /// The direction in which the state moves at the start, of length 1.
    along: Vec<f64>,
    factors: Dense,
}

/// A change of the start.
#[derive(Clone, Debug)]
pub(super) struct Correction {
    /// The change of the charges, by unknown.
    pub(super) charges: Vec<f64>,
    /// The relative change of the period.
    pub(super) stretch: f64,
    /// What becomes of the solution at the end of the period.
    pub(super) end: Vec<f64>,
}

impl System {
    /// Builds the system from what has been carried along a period. `flow` has
    /// the static currents at the start, which are the rates of the charges.
    ///
    /// Returns `None` if it is singular: some charge then stays whatever it is.
    pub(super) fn new(
        states: &States,
        bundle: Bundle,
        stretched: Option<Column>,
        flow: &[f64],
        cancel: &CancelToken,
    ) -> SimResult<Option<Self>> {
        let rates = states.rows.iter().zip(&states.scale);
        let mut along: Vec<f64> = rates.map(|(&row, scale)| flow[row] / scale).collect();
        let speed = along.iter().map(|value| value * value).sum::<f64>().sqrt();
        along.iter_mut().for_each(|value| *value /= speed);
        let kept = bundle.kept.len();
        let size = kept + usize::from(stretched.is_some());
        let mut cells = vec![0.0; size * size];
        for (at, column) in bundle.kept.iter().chain(&stretched).enumerate() {
            cancel.check()?;
            let arrival = states.scaled(&column.charges);
            for (row, share) in bundle.gather(&arrival).into_iter().enumerate() {
                cells[row * size + at] = if row == at { 1.0 - share } else { -share };
            }
            if stretched.is_some() {
                cells[kept * size + at] = dot(&along, &arrival);
            }
        }
        let Some(factors) = Dense::new(size, cells, cancel)? else { return Ok(None) };
        let system = Self { states: states.clone(), bundle, stretched, along, factors };
        Ok((system.gain() <= MOST_GAIN).then_some(system))
    }

    /// Solves for the change of the scaled state, the shares of the kept columns
    /// and the stretch. `rate` is what the change along the waveform has to be.
    fn solve(&self, gap: &[f64], rate: f64) -> (Vec<f64>, Vec<f64>, f64) {
        let mut shares = self.bundle.gather(gap);
        if self.stretched.is_some() {
            shares.push(rate - dot(&self.along, gap));
        }
        self.factors.solve(&mut shares);
        let mut change = gap.to_vec();
        for (column, share) in self.bundle.kept.iter().chain(&self.stretched).zip(&shares) {
            let ends = self.states.rows.iter().zip(&self.states.scale);
            for (sum, (&row, scale)) in change.iter_mut().zip(ends) {
                *sum += share * column.charges[row] / scale;
            }
        }
        let stretch = if self.stretched.is_some() { shares.pop() } else { None };
        (change, shares, stretch.unwrap_or(0.0))
    }

    /// The largest factor by which the inverse of the equations stretches a
    /// vector, found by a few steps of inverse iteration. Its reciprocal is about
    /// the distance of the smallest eigenvalue from zero.
    fn gain(&self) -> f64 {
        let count = self.states.rows.len();
        let size = count + usize::from(self.stretched.is_some());
        let mut vector: Vec<f64> = (0..size).map(|k| 1.0 + (k as f64 * GOLDEN).fract()).collect();
        let mut gain = 0.0;
        for _ in 0..GAIN_STEPS {
            let rate = vector.get(count).copied().unwrap_or(0.0);
            let (change, _, stretch) = self.solve(&vector[..count], rate);
            vector[..count].copy_from_slice(&change);
            vector[count..].fill(stretch);
            gain = vector.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
            if !(gain.is_finite() && gain > 0.0) {
                return if size == 0 { 0.0 } else { f64::INFINITY };
            }
            vector.iter_mut().for_each(|value| *value /= gain);
        }
        gain
    }

    /// The change of the start that closes a gap between the ends, which is the
    /// charge at the end less that at the start.
    pub(super) fn correct(&self, gap: &[f64]) -> Correction {
        let (change, shares, stretch) = self.solve(&self.states.scaled(gap), 0.0);
        let mut charges = vec![0.0; gap.len()];
        for ((&row, scale), value) in self.states.rows.iter().zip(&self.states.scale).zip(change) {
            charges[row] = scale * value;
        }
        let mut end = vec![0.0; gap.len()];
        let columns = self.bundle.kept.iter().chain(&self.stretched);
        for (column, share) in columns.zip(shares.iter().chain([&stretch])) {
            end.iter_mut().zip(&column.x).for_each(|(sum, value)| *sum += share * value);
        }
        Correction { charges, stretch, end }
    }

    /// The Floquet multipliers, the largest first. A disturbance of the start
    /// is that many times larger after a period. Those that are zero but for
    /// rounding errors may be missing.
    ///
    /// They are the eigenvalues of `M`. This is the product of the kept columns
    /// with the mixing matrix, and the product in the other order has the same
    /// eigenvalues except for zeros.
    ///
    /// A shift along the waveform of an oscillator comes back unchanged, which
    /// is no matter of stability. Taking this direction out of the end leaves
    /// the other multipliers as they are.
    pub(super) fn multipliers(&self, cancel: &CancelToken) -> SimResult<Vec<Complex64>> {
        let States { rows, scale } = &self.states;
        let size = self.bundle.kept.len();
        let along = self.stretched.is_some().then(|| self.along_kept());
        let mut cells = vec![0.0; size * size];
        for (state, (&row, scale)) in rows.iter().zip(scale).enumerate() {
            cancel.check()?;
            for at in 0..size {
                let share = self.bundle.share(state, at) / scale;
                let line = &mut cells[at * size..(at + 1) * size];
                for (k, (cell, column)) in line.iter_mut().zip(&self.bundle.kept).enumerate() {
                    let shift = along.as_ref().map_or(0.0, |along| along[k] * self.along[state]);
                    *cell += share * (column.charges[row] - scale * shift);
                }
            }
        }
        let mut found = eigenvalues(size, &cells, cancel)?;
        found.sort_by(|a, b| b.norm().total_cmp(&a.norm()).then(b.im.total_cmp(&a.im)));
        Ok(found)
    }

    /// How many times larger a shift along the waveform of an oscillator is
    /// after a period. It is 1 but for the errors of the derivatives.
    pub(super) fn phase(&self) -> Option<f64> {
        self.stretched.as_ref()?;
        let share = |at: usize| -> f64 {
            self.along.iter().enumerate().map(|(k, z)| z * self.bundle.share(k, at)).sum()
        };
        Some(self.along_kept().iter().enumerate().map(|(at, part)| share(at) * part).sum())
    }

    /// The part of each kept column that points along the waveform.
    fn along_kept(&self) -> Vec<f64> {
        let States { rows, scale } = &self.states;
        let part = |column: &Column| {
            let ends = rows.iter().zip(scale).map(|(&row, scale)| column.charges[row] / scale);
            ends.zip(&self.along).map(|(end, along)| end * along).sum()
        };
        self.bundle.kept.iter().map(part).collect()
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
