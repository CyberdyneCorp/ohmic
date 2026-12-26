//! The equations of a transmission line in the circuit.

use num_complex::Complex64;
use ohmic_base::{DriveSlot, MatrixSlot, SimResult, Unknown};
use ohmic_device::{DeviceModel, EvalContext, Layout, NoiseSource, Options, Stamps};

use super::law::{Rows, Telegraph};
use super::{DRIVES, LineInstance};

/// Boltzmann constant in joules per kelvin, exact by definition.
const BOLTZMANN: f64 = 1.380_649e-23;

/// A line between two pairs of nodes. The currents into both ends are unknowns,
/// each with an equation of the line.
///
/// At rest and for small signals these are the equations of [`Telegraph`]. While
/// time passes, they are those that [`Memory`](super::Memory) explains. While
/// the engine lets a circuit settle to find its operating point, the line has a
/// flux and a charge: they decide the currents in a loop of lossless lines, as
/// they do in a loop of inductors.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    name: String,
    law: Telegraph,
    nodes: [Unknown; 4],
    branches: [Unknown; 2],
    copies: f64,
    temperature: f64,
    /// Numbers from the memory, if the line has one.
    drives: Option<[DriveSlot; DRIVES]>,
    /// The current of each node.
    currents: [MatrixSlot; 4],
    /// In both equations, the entries of the nodes and then of the currents.
    entries: [[MatrixSlot; 6]; 2],
}

/// Spreads factors of `v1`, `v2`, `i1` and `i2` over the nodes and currents.
fn spread<T: Copy + std::ops::Neg<Output = T>>([v1, v2, i1, i2]: [T; 4]) -> [T; 6] {
    [v1, -v1, v2, -v2, i1, i2]
}

impl Line {
    pub(super) fn new(
        layout: &mut dyn Layout,
        instance: &LineInstance,
        law: Telegraph,
        branches: [Unknown; 2],
        drives: Option<[DriveSlot; DRIVES]>,
    ) -> Self {
        let [a, b, c, d] = instance.nodes;
        let [first, second] = branches;
        let currents =
            [(a, first), (b, first), (c, second), (d, second)].map(|(n, i)| layout.entry(n, i));
        let entries =
            branches.map(|row| [a, b, c, d, first, second].map(|column| layout.entry(row, column)));
        Self {
            name: instance.name.clone(),
            law,
            nodes: instance.nodes,
            branches,
            copies: instance.copies,
            temperature: Options::default().temperature,
            drives,
            currents,
            entries,
        }
    }

    /// The factors in both equations, and what is left on the other side.
    fn rows(&self, cx: &EvalContext<'_>) -> (Rows<f64>, [f64; 2]) {
        match self.drives {
            Some(slots) if cx.transient && cx.time > 0.0 => {
                let [first, second, own, wave, drop] = slots.map(|slot| cx.drives[slot.index()]);
                let rows = [[1.0, -wave, -own, -drop], [-wave, 1.0, -drop, -own]];
                (rows, [first, second])
            }
            _ => (self.law.rows(0.0).map(|row| row.map(|factor| factor.re)), [0.0; 2]),
        }
    }

    /// Adds the flux and the charge at `values`.
    fn store(&self, [v1, v2, i1, i2]: [f64; 4], out: &mut Stamps<'_>) {
        let [flux, charge] = self.law.storage();
        let totals = [flux * (i2 - i1), charge * (v1 + v2)];
        let slopes = [[0.0, 0.0, -flux, flux], [charge, charge, 0.0, 0.0]];
        for (index, (total, slopes)) in totals.into_iter().zip(slopes).enumerate() {
            out.add_q(self.branches[index], total);
            for (slot, slope) in self.entries[index].iter().zip(spread(slopes)) {
                out.add_c(*slot, slope);
            }
        }
    }
}

impl DeviceModel for Line {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature = options.temperature;
        Ok(())
    }

    fn is_linear(&self) -> bool {
        true
    }

    /// Nothing ties the voltages of one end to those of the other.
    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        self.currents.iter().chain(self.entries.iter().flatten()).copied().collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        for (index, (&node, &slot)) in self.nodes.iter().zip(&self.currents).enumerate() {
            let sign = if index % 2 == 0 { self.copies } else { -self.copies };
            out.add_f(node, sign * cx.at(self.branches[index / 2]));
            out.add_g(slot, sign);
        }
        let [a, b, c, d] = self.nodes;
        let [i1, i2] = self.branches.map(|branch| cx.at(branch));
        let values = [cx.across(a, b), cx.across(c, d), i1, i2];
        let (rows, starts) = self.rows(cx);
        for (index, (row, start)) in rows.into_iter().zip(starts).enumerate() {
            let sum: f64 = row.iter().zip(values).map(|(factor, value)| factor * value).sum();
            out.add_f(self.branches[index], sum - start);
            for (slot, factor) in self.entries[index].iter().zip(spread(row)) {
                out.add_g(*slot, factor);
            }
        }
        // Charges change at time zero only on the way to an operating point.
        let settles = cx.accepted.is_some() && cx.time == 0.0;
        if settles && self.drives.is_some() {
            self.store(values, out);
        }
    }

    fn dispersion(
        &self,
        _cx: &EvalContext<'_>,
        omega: f64,
        out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
        if self.drives.is_none() {
            return;
        }
        let rows = self.law.rows(omega).into_iter().zip(self.law.rows(0.0));
        for ((row, rest), slots) in rows.zip(&self.entries) {
            let change = std::array::from_fn(|k| row[k] - rest[k]);
            out.extend(slots.iter().copied().zip(spread(change)));
        }
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        self.drives.is_some()
    }

    /// The thermal noise of the losses, as an error in each equation. Lines in
    /// parallel share a voltage, so their errors average out.
    fn noise_at(&self, _cx: &EvalContext<'_>, frequency: f64, out: &mut Vec<NoiseSource>) {
        let thermal = 4.0 * BOLTZMANN * self.temperature / self.copies;
        let densities = self.law.noise(std::f64::consts::TAU * frequency, thermal);
        for ((density, branch), mode) in
            densities.into_iter().zip(self.branches).zip(["odd", "even"])
        {
            out.push(NoiseSource {
                name: format!("{}.{mode}", self.name),
                from: Unknown::GROUND,
                to: branch,
                white: density,
                flicker: 0.0,
                exponent: 1.0,
                induced: None,
            });
        }
    }
}
