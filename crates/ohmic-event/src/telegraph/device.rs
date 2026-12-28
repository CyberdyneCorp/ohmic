//! The equations of a transmission line in the circuit.

use std::f64::consts::TAU;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{DriveSlot, MatrixSlot, SimResult, Unknown};
use ohmic_device::{DeviceModel, EvalContext, Layout, NoiseSource, Options, Stamps, Tunable};

use super::DRIVES;
use super::exact::Exact;
use super::guide::Guide;
use super::law::{Rows, Telegraph};
use super::lumps::Link;
use super::tuning::{Tuned, Tuning};
use super::wiring::{Probe, Stamp, Strand, Wiring};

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
    tuning: Tuning,
    /// The currents at the terminals.
    terminals: Vec<Stamp>,
    /// See [`Wiring::conductors`].
    conductors: Vec<[Unknown; 4]>,
    /// See [`Wiring::joints`].
    joints: Vec<Stamp>,
    /// See [`Wiring::lumps`].
    lumps: Vec<Stamp>,
    /// Each conductor or, if there are several, each mode of each section.
    threads: Vec<Thread>,
    /// Shared losses that depend on the past.
    links: Vec<Link>,
    /// Fluxes in the equations of loops at rest, each with its thread. See
    /// [`ring`](super::ring).
    fluxes: Vec<(usize, Stamp)>,
    /// For small signals, in place of the threads if they are not exact.
    exact: Option<Exact>,
}

/// Where time passes without a memory of it, a strip has this resistance for each
/// henry, far too little to show. It divides the currents of a closed loop of strips
/// as their inductances do while the circuit comes to rest.
const LOOP: f64 = 100.0;

/// Whether the memories have set numbers for this moment.
const fn has_past(cx: &EvalContext<'_>) -> bool {
    is_moving(cx) && !cx.drives.is_empty()
}

/// Whether time passes.
const fn is_moving(cx: &EvalContext<'_>) -> bool {
    cx.transient && cx.time > 0.0
}

/// A line with one conductor inside another one.
#[derive(Clone, Debug)]
pub(super) struct Thread {
    law: Telegraph,
    rows: [Unknown; 2],
    probes: [Probe; 4],
    /// See [`Strand::drops`].
    drops: [usize; 2],
    /// Numbers from the memory, if the line has one.
    drives: Option<[DriveSlot; DRIVES]>,
    /// In both equations, the entries of all unknowns of all probes.
    entries: [Vec<MatrixSlot>; 2],
    /// What the line is for small signals, if that depends on their frequency in
    /// another way than `law` has it.
    guide: Option<Arc<dyn Guide>>,
    /// See [`Strand::weights`].
    weights: [Vec<f64>; 2],
}

impl Thread {
    pub(super) fn new(
        layout: &mut dyn Layout,
        law: &Telegraph,
        strand: &Strand,
        drives: Option<[DriveSlot; DRIVES]>,
    ) -> Self {
        let Strand { rows, probes, drops, weights } = strand.clone();
        let entries = rows.map(|row| {
            let unknowns = probes.iter().flat_map(|probe| &probe.0);
            unknowns.map(|&(column, _)| layout.entry(row, column)).collect()
        });
        let law = law.clone();
        Self { law, rows, probes, drops, drives, entries, guide: None, weights }
    }

    /// The same line with another law for small signals.
    pub(super) fn guided(self, guide: Option<Arc<dyn Guide>>) -> Self {
        Self { guide, ..self }
    }

    /// What the line is for small signals of the angular frequency `omega`.
    fn law_at(&self, omega: f64) -> Telegraph {
        match &self.guide {
            Some(guide) if omega != 0.0 => guide.wave((omega / TAU).abs()).law(),
            _ => self.law.clone(),
        }
    }

    /// Whether the line is more than a resistance.
    fn is_reactive(&self) -> bool {
        self.drives.is_some() || self.guide.is_some()
    }

    /// Makes the piece longer by this factor.
    fn stretch(&mut self, factor: f64) {
        self.law = self.law.shortened(1.0 / factor);
        for (Probe(terms), count) in self.probes.iter_mut().zip(self.drops) {
            terms.iter_mut().rev().take(count).for_each(|(_, weight)| *weight *= factor);
        }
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
            Some(slots) if has_past(cx) => {
                let [first, second, own, wave, drop] = slots.map(|slot| cx.drives[slot.index()]);
                let rows = [[1.0, -wave, -own, -drop], [-wave, 1.0, -drop, -own]];
                (rows, [first, second])
            }
            _ if self.guide.is_some() && is_moving(cx) => {
                let law = Telegraph { resistance: LOOP * self.law.inductance, ..self.law.clone() };
                (law.rows(0.0).map(|row| row.map(|factor| factor.re)), [0.0; 2])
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
        if settles && self.is_reactive() {
            self.store(values, out);
        }
    }

    /// Adds what the frequency changes in both equations.
    fn dispersion(&self, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        let rows = self.law_at(omega).rows(omega).into_iter().zip(self.at_rest());
        for (index, (row, rest)) in rows.enumerate() {
            out.extend(self.spread(index, std::array::from_fn(|k| row[k] - rest[k])));
        }
    }
}

impl Line {
    pub(super) fn new(
        (name, copies): (&str, f64),
        wiring: Wiring,
        threads: Vec<Thread>,
        exact: Option<Exact>,
        tuning: Tuning,
    ) -> Self {
        Self {
            name: name.to_owned(),
            copies,
            temperature: Options::default().temperature,
            tuning,
            terminals: wiring.terminals,
            conductors: wiring.conductors,
            joints: wiring.joints,
            lumps: wiring.lumps,
            threads,
            links: Vec::new(),
            fluxes: Vec::new(),
            exact,
        }
    }

    pub(super) fn with_links(self, links: Vec<Link>) -> Self {
        Self { links, ..self }
    }

    /// How large the line is: the square of its conductors for each section.
    pub(crate) fn cells(&self) -> usize {
        // The threads of all modes in all sections, times the conductors.
        self.threads.len() * self.terminals.len() / 4
    }

    /// The conductors of a line that is nothing but wires at rest. See
    /// [`Wiring::conductors`].
    pub(super) fn wires(&self) -> &[[Unknown; 4]] {
        let is_wire = |thread: &Thread| {
            thread.law.resistance == 0.0 && thread.weights[0].len() == self.conductors.len()
        };
        if self.links.is_empty() && self.threads.iter().all(is_wire) {
            &self.conductors
        } else {
            &[]
        }
    }

    /// The time that the slowest mode needs.
    pub(super) fn duration(&self) -> f64 {
        let of_thread = |thread: &Thread| thread.law.storage().iter().product::<f64>().sqrt();
        self.threads.iter().map(of_thread).fold(0.0, f64::max)
    }

    /// The equations that hold both ends of a conductor at one voltage, with weights
    /// that add something to its equation only.
    pub(super) fn equations(&self, conductor: usize) -> impl Iterator<Item = (Unknown, f64)> {
        self.threads.iter().map(move |thread| (thread.rows[0], thread.weights[0][conductor]))
    }

    /// Adds `factor` times the flux of a conductor to an equation at rest.
    pub(super) fn add_flux(
        &mut self,
        layout: &mut dyn Layout,
        row: Unknown,
        conductor: usize,
        factor: f64,
    ) {
        for (index, thread) in self.threads.iter().enumerate() {
            let factor = factor * thread.weights[1][conductor];
            let [_, _, near, far] = &thread.probes;
            // At rest one current is the other one, but for the leakage.
            for (Probe(terms), share) in [(near, 0.5), (far, -0.5)] {
                self.fluxes.extend(terms.iter().filter(|_| factor != 0.0).map(|&(column, w)| {
                    let slot = layout.entry(row, column);
                    let stamp = Stamp { row, column, slot, factor: factor * share * w };
                    (index, stamp)
                }));
            }
        }
    }

    /// Those of [`add_flux`](Self::add_flux), with their numbers.
    fn fluxes(&self) -> impl Iterator<Item = (&Stamp, f64)> {
        let number = |(thread, stamp): &'_ (usize, Stamp)| {
            self.threads[*thread].law.inductance * stamp.factor
        };
        self.fluxes.iter().map(move |flux| (&flux.1, number(flux)))
    }

    fn stamps(&self) -> impl Iterator<Item = &Stamp> {
        self.terminals.iter().chain(&self.joints).chain(&self.lumps)
    }

    /// All that the sections add to the matrix at rest.
    fn sections(&self) -> impl Iterator<Item = (MatrixSlot, f64)> {
        let stamps = self.joints.iter().chain(&self.lumps);
        let at_rest = self.threads.iter().flat_map(|thread| {
            let rows = thread.at_rest().into_iter().enumerate();
            rows.flat_map(|(index, row)| thread.spread(index, row))
        });
        stamps.map(|stamp| (stamp.slot, stamp.factor)).chain(at_rest)
    }

    fn is_reactive(&self) -> bool {
        self.threads.iter().any(Thread::is_reactive)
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
        let stamps = self.stamps().map(|stamp| stamp.slot);
        let threads = self.threads.iter().flat_map(|thread| thread.entries.iter().flatten());
        let exact = self.exact.iter().flat_map(Exact::slots);
        let links = self.links.iter().flat_map(|link| &link.entries);
        let fluxes = self.fluxes.iter().map(|(_, stamp)| stamp.slot);
        stamps.chain(threads.chain(links).copied()).chain(exact).chain(fluxes).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        for stamp in self.stamps() {
            out.add_f(stamp.row, stamp.factor * cx.at(stamp.column));
            out.add_g(stamp.slot, stamp.factor);
        }
        for thread in &self.threads {
            thread.eval(cx, out);
        }
        if has_past(cx) {
            self.links.iter().for_each(|link| link.eval(cx, out));
        } else {
            for (stamp, factor) in self.fluxes() {
                out.add_f(stamp.row, factor * cx.at(stamp.column));
                out.add_g(stamp.slot, factor);
            }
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
            Some(exact) => exact.dispersion(omega, self.sections(), out),
            None => self.threads.iter().for_each(|thread| thread.dispersion(omega, out)),
        }
        out.extend(self.fluxes().map(|(stamp, factor)| (stamp.slot, (-factor).into())));
    }

    /// Changes the equations at rest and for small signals only.
    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        match self.tuning.set(name, value) {
            None => return Ok(false),
            Some(Tuned::Single(law)) => {
                self.threads.iter_mut().for_each(|thread| thread.law = law.clone());
            }
            Some(Tuned::Longer(factor)) => {
                self.lumps.iter_mut().for_each(|lump| lump.factor *= factor);
                self.threads.iter_mut().for_each(|thread| thread.stretch(factor));
                self.exact.iter_mut().for_each(|exact| exact.stretch(factor));
            }
        }
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        self.tuning.tunables()
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        self.is_reactive()
    }

    /// The thermal noise of the losses, as an error in each equation. Lines in
    /// parallel share a voltage, so their errors average out.
    fn noise_at(&self, _cx: &EvalContext<'_>, frequency: f64, out: &mut Vec<NoiseSource>) {
        let thermal = 4.0 * BOLTZMANN * self.temperature / self.copies;
        let omega = TAU * frequency;
        let sources: Vec<(Unknown, f64)> = match &self.exact {
            Some(exact) => exact.noise(omega, thermal),
            None => {
                let of_thread = |thread: &Thread| {
                    thread.rows.into_iter().zip(thread.law_at(omega).noise(omega, thermal))
                };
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
