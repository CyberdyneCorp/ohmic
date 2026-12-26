//! The equations of a transmission line in the circuit.

use num_complex::Complex64;
use ohmic_base::{DriveSlot, MatrixSlot, SimResult, Unknown};
use ohmic_device::{DeviceModel, EvalContext, Layout, NoiseSource, Options, Stamps};

use super::DRIVES;
use super::exact::Exact;
use super::law::{Rows, Telegraph};
use super::wiring::{Probe, Stamp, Wiring};

/// Boltzmann constant in joules per kelvin, exact by definition.
const BOLTZMANN: f64 = 1.380_649e-23;

/// A line between the terminals of two ends. The currents into all conductors
/// are unknowns, each with an equation of the line.
///
/// At rest and for small signals these are the equations of [`Telegraph`]. While
/// time passes, they are those that [`Memory`](super::Memory) explains. While
/// the engine lets a circuit settle to find its operating point, the line has a
/// flux and a charge: they decide the currents in a loop of lossless lines, as
/// they do in a loop of inductors.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    name: String,
    copies: f64,
    temperature: f64,
    /// Currents that are the same in every analysis.
    stamps: Vec<Stamp>,
    /// Each conductor or, if there are several, each mode of each section.
    threads: Vec<Thread>,
    /// For small signals, in place of the threads if they are not exact.
    exact: Option<Exact>,
}

/// A line with one conductor inside another one.
#[derive(Clone, Debug)]
pub(super) struct Thread {
    law: Telegraph,
    rows: [Unknown; 2],
    probes: [Probe; 4],
    /// Numbers from the memory, if the line has one.
    drives: Option<[DriveSlot; DRIVES]>,
    /// In both equations, the entries of all unknowns of all probes.
    entries: [Vec<MatrixSlot>; 2],
}

impl Thread {
    pub(super) fn new(
        layout: &mut dyn Layout,
        law: Telegraph,
        rows: [Unknown; 2],
        probes: [Probe; 4],
        drives: Option<[DriveSlot; DRIVES]>,
    ) -> Self {
        let entries = rows.map(|row| {
            let unknowns = probes.iter().flat_map(|probe| &probe.0);
            unknowns.map(|&(column, _)| layout.entry(row, column)).collect()
        });
        Self { law, rows, probes, drives, entries }
    }

    /// The entries of one equation, each with its number for these factors of
    /// `v1`, `v2`, `i1` and `i2`.
    fn spread<T>(&self, index: usize, factors: [T; 4]) -> impl Iterator<Item = (MatrixSlot, T)>
    where
        T: Copy + std::ops::Mul<f64, Output = T>,
    {
        let probes = self.probes.iter().zip(factors);
        let numbers =
            probes.flat_map(|(probe, factor)| probe.0.iter().map(move |&(_, w)| factor * w));
        self.entries[index].iter().copied().zip(numbers)
    }

    /// The factors in both equations, and what is left on the other side.
    fn rows(&self, cx: &EvalContext<'_>) -> (Rows<f64>, [f64; 2]) {
        match self.drives {
            Some(slots) if cx.transient && cx.time > 0.0 => {
                let [first, second, own, wave, drop] = slots.map(|slot| cx.drives[slot.index()]);
                let rows = [[1.0, -wave, -own, -drop], [-wave, 1.0, -drop, -own]];
                (rows, [first, second])
            }
            _ => (self.at_rest(), [0.0; 2]),
        }
    }

    fn at_rest(&self) -> Rows<f64> {
        self.law.rows(0.0).map(|row| row.map(|factor| factor.re))
    }

    /// Adds the flux and the charge at `values`.
    fn store(&self, [v1, v2, i1, i2]: [f64; 4], out: &mut Stamps<'_>) {
        let [flux, charge] = self.law.storage();
        let totals = [flux * (i2 - i1), charge * (v1 + v2)];
        let slopes = [[0.0, 0.0, -flux, flux], [charge, charge, 0.0, 0.0]];
        for (index, (total, slopes)) in totals.into_iter().zip(slopes).enumerate() {
            out.add_q(self.rows[index], total);
            for (slot, slope) in self.spread(index, slopes) {
                out.add_c(slot, slope);
            }
        }
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let values = [0, 1, 2, 3].map(|k| self.probes[k].read(cx.x));
        let (rows, starts) = self.rows(cx);
        for (index, (row, start)) in rows.into_iter().zip(starts).enumerate() {
            let sum: f64 = row.iter().zip(values).map(|(factor, value)| factor * value).sum();
            out.add_f(self.rows[index], sum - start);
            for (slot, factor) in self.spread(index, row) {
                out.add_g(slot, factor);
            }
        }
        // Charges change at time zero only on the way to an operating point.
        let settles = cx.accepted.is_some() && cx.time == 0.0;
        if settles && self.drives.is_some() {
            self.store(values, out);
        }
    }

    /// Adds what the frequency changes in both equations.
    fn dispersion(&self, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        let rows = self.law.rows(omega).into_iter().zip(self.at_rest());
        for (index, (row, rest)) in rows.enumerate() {
            out.extend(self.spread(index, std::array::from_fn(|k| row[k] - rest[k])));
        }
    }
}

impl Line {
    pub(super) fn new(
        layout: &mut dyn Layout,
        (name, copies): (&str, f64),
        wiring: &Wiring,
        threads: Vec<Thread>,
        exact: impl FnOnce(&mut dyn Layout, Vec<(MatrixSlot, f64)>) -> Option<Exact>,
    ) -> Self {
        let lumps = wiring.lumps.iter().map(|stamp| (stamp.slot, stamp.factor));
        let at_rest = threads.iter().flat_map(|thread| {
            let rows = thread.at_rest().into_iter().enumerate();
            rows.flat_map(|(index, row)| thread.spread(index, row))
        });
        let exact = exact(layout, lumps.chain(at_rest).collect());
        Self {
            name: name.to_owned(),
            copies,
            temperature: Options::default().temperature,
            stamps: wiring.terminals.iter().chain(&wiring.lumps).copied().collect(),
            threads,
            exact,
        }
    }

    fn is_reactive(&self) -> bool {
        self.threads.iter().any(|thread| thread.drives.is_some())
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
        let stamps = self.stamps.iter().map(|stamp| stamp.slot);
        let threads = self.threads.iter().flat_map(|thread| thread.entries.iter().flatten());
        let exact = self.exact.iter().flat_map(Exact::slots);
        stamps.chain(threads.copied()).chain(exact).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        for stamp in &self.stamps {
            out.add_f(stamp.row, stamp.factor * cx.at(stamp.column));
            out.add_g(stamp.slot, stamp.factor);
        }
        for thread in &self.threads {
            thread.eval(cx, out);
        }
    }

    fn dispersion(
        &self,
        _cx: &EvalContext<'_>,
        omega: f64,
        out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
        if !self.is_reactive() || omega == 0.0 {
            return;
        }
        match &self.exact {
            Some(exact) => exact.dispersion(omega, out),
            None => self.threads.iter().for_each(|thread| thread.dispersion(omega, out)),
        }
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        self.is_reactive()
    }

    /// The thermal noise of the losses, as an error in each equation. Lines in
    /// parallel share a voltage, so their errors average out.
    fn noise_at(&self, _cx: &EvalContext<'_>, frequency: f64, out: &mut Vec<NoiseSource>) {
        let thermal = 4.0 * BOLTZMANN * self.temperature / self.copies;
        let omega = std::f64::consts::TAU * frequency;
        let sources: Vec<(Unknown, f64)> = match &self.exact {
            Some(exact) => exact.noise(omega, thermal),
            None => {
                let of_thread =
                    |thread: &Thread| thread.rows.into_iter().zip(thread.law.noise(omega, thermal));
                self.threads.iter().flat_map(of_thread).collect()
            }
        };
        let is_single = sources.len() == 2;
        for (index, (branch, density)) in sources.into_iter().enumerate() {
            let mode = ["odd", "even"][index % 2];
            let number = if is_single { String::new() } else { (index / 2 + 1).to_string() };
            out.push(NoiseSource {
                name: format!("{}.{mode}{number}", self.name),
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
