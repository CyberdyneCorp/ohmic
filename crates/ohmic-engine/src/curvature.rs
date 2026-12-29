//! How the matrix changes when the operating point moves.
//!
//! Devices give only first derivatives, so higher ones are differences of the
//! matrix along a direction. The step must be small beside the voltages over
//! which a device bends, but large beside the rounding of the unknowns. A
//! linear amplifier spoils a plain limit on the largest voltage: its output
//! moves far while the junction it listens to hardly moves at all. The steps
//! to try therefore reach from the largest voltage of all to the largest one
//! that the matrix depends on. The derivative of a voltage by time is no voltage: at
//! 1 MHz it is some million times as large.

use ohmic_device::{Circuit, UnknownInfo, UnknownKind};

use crate::evaluate::{Conditions, Evaluation, Solution};

/// Move of every unknown that shows which of them the matrix depends on.
const PROBE: f64 = 1e-3;
/// A smaller range of steps than this is not worth a search.
const NARROW: f64 = 4.0;
/// Factor from one step to the next.
const GROWTH: f64 = 10.0;
/// Fraction of a step that must give the same result. A half would not do: it
/// is often rounded in the same way as the whole.
const CHECK: f64 = 0.618;
/// Two steps that agree this well are both good.
const AGREEMENT: f64 = 1e-7;

/// Changes of `G` and `C` by matrix slot.
#[derive(Clone, Debug)]
pub(crate) struct MatrixChange {
    pub(crate) g: Vec<f64>,
    pub(crate) c: Vec<f64>,
}

impl MatrixChange {
    pub(crate) fn new(slots: usize) -> Self {
        Self { g: vec![0.0; slots], c: vec![0.0; slots] }
    }

    /// Adds the difference of two matrices, times `weight`.
    pub(crate) fn add(&mut self, weight: f64, matrix: &Evaluation, from: &Evaluation) {
        let parts = [(&mut self.g, &matrix.g, &from.g), (&mut self.c, &matrix.c, &from.c)];
        for (sum, values, from) in parts {
            for ((sum, value), from) in sum.iter_mut().zip(values).zip(from) {
                *sum += weight * (value - from);
            }
        }
    }

    /// The largest difference from another change, relative to the largest
    /// entry. A step that changes nothing was lost in rounding, or jumped over
    /// all that bends, and agrees with none.
    fn distance(&self, other: &Self) -> f64 {
        let peak = |values: &[f64]| values.iter().fold(0.0_f64, |peak, v| peak.max(v.abs()));
        let sizes = [&self.g, &self.c].map(|values| peak(values));
        if sizes == [0.0; 2] {
            return f64::INFINITY;
        }
        let parts = [(&self.g, &other.g, sizes[0]), (&self.c, &other.c, sizes[1])];
        parts.into_iter().fold(0.0, |worst, (a, b, size)| {
            let gap = a.iter().zip(b).fold(0.0_f64, |gap, (a, b)| gap.max((a - b).abs()));
            if gap == 0.0 { worst } else { worst.max(gap / size) }
        })
    }
}

/// What the matrix depends on near an operating point.
#[derive(Debug)]
pub(crate) struct Curvature {
    /// Whether the matrix changes with each unknown.
    bends: Vec<bool>,
    /// Which unknowns are voltages.
    voltages: Vec<bool>,
    center: Evaluation,
}

impl Curvature {
    pub(crate) fn new(circuit: &Circuit, conditions: &Conditions, center: &Solution) -> Self {
        let topology = &circuit.topology;
        let mut bends = vec![false; topology.unknowns.len()];
        let mut moved = center.clone();
        let [mut reference, mut other] = [Evaluation::new(topology), Evaluation::new(topology)];
        reference.run(&circuit.batches, &conditions.at(center, false));
        for side in [-PROBE, PROBE] {
            for (index, (x, center)) in moved.x.iter_mut().zip(&center.x).enumerate().skip(1) {
                // Unequal moves, so that no difference of two voltages stays.
                let probe = side * topology.unknowns[index].size.value;
                *x = probe.mul_add(1.0 + (index as f64 * 0.618_034).fract(), *center);
            }
            other.run(&circuit.batches, &conditions.at(&moved, false));
            for (slot, (_, column)) in topology.entries.iter().enumerate() {
                let same = other.g[slot] == reference.g[slot] && other.c[slot] == reference.c[slot];
                bends[column.index()] |= !same;
            }
        }
        let is_voltage = |info: &UnknownInfo| info.kind == UnknownKind::Voltage;
        let mut voltages: Vec<bool> = topology.unknowns.iter().map(is_voltage).collect();
        topology.derivatives.iter().for_each(|(slope, _)| voltages[slope.index()] = false);
        Self { bends, voltages, center: reference }
    }

    /// A derivative of the matrix along `direction`, or `None` if that is zero.
    /// `matrices` calls its second argument with matrices at some points a
    /// multiple of the step away, and the weight of each in the difference
    /// formula. The step moves no voltage that matters by more than `limit`.
    ///
    /// The weights of all points add up to zero with that of the center, whose
    /// matrix is subtracted from each. Entries that do not change then leave
    /// no rounding error.
    pub(crate) fn along(
        &self,
        circuit: &Circuit,
        direction: &[f64],
        limit: f64,
        mut matrices: impl FnMut(f64, &mut dyn FnMut(f64, &Evaluation)),
    ) -> Option<MatrixChange> {
        let mut difference = |step: f64| {
            let mut change = MatrixChange::new(circuit.topology.entries.len());
            matrices(step, &mut |weight, matrix| change.add(weight, matrix, &self.center));
            change
        };
        let largest = |bending: bool, voltage: bool| {
            let unknowns = self.voltages.iter().zip(&self.bends);
            let infos = &circuit.topology.unknowns;
            let sizes = direction.iter().zip(infos).map(|(value, info)| value / info.size.value);
            let sizes = sizes.zip(unknowns).skip(1);
            sizes
                .filter(|(_, (is_voltage, bends))| {
                    (**bends || !bending) && (**is_voltage || !voltage)
                })
                .fold(0.0_f64, |largest, (value, _)| largest.max(value.abs()))
        };
        // Currents and the like count only where there is no voltage.
        let either = |bending| match largest(bending, true) {
            0.0 => largest(bending, false),
            volts => volts,
        };
        let all = either(false);
        if all == 0.0 || !all.is_finite() {
            return None;
        }
        let mut step = limit / all;
        let longest = match either(true) {
            0.0 => step,
            bending => limit / bending,
        };
        if longest <= NARROW * step {
            return Some(difference(step));
        }
        let mut best = (f64::INFINITY, None);
        loop {
            let change = difference(step);
            let distance = change.distance(&difference(CHECK * step));
            if distance < best.0 || best.1.is_none() {
                best = (distance, Some(change));
            }
            if distance <= AGREEMENT || step >= longest {
                return best.1;
            }
            step = (step * GROWTH).min(longest);
        }
    }
}
