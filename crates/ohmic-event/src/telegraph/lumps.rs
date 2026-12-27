//! Shared losses that grow with the frequency, between the sections of a line.
//!
//! Losses that belong to one mode are in its [kernel](super::kernel). Those that
//! modes share sit in lumps, and each lump is a sum of relaxations:
//!
//! - `sqrt(s / pi) = pi^-1.5 int exp(y / 2) s / (s + exp(y)) dy`
//! - `F(z) = 1 / pi int 1 / cosh(y) s / (s + p(y)) dy`, with
//!   `p(y) = 2 pi fgd / sqrt(1 + exp(-2 y))`, for the [dielectric](super::growth)
//!
//! over all `y`. The trapezoidal rule converges very fast for both. A relaxation
//! needs one number of its past, so a step costs the same at any time.
//!
//! The matrix of a shared loss is a sum of `size q q^T`. Each `q` is a [`Channel`]:
//! it reads `size q x`, and its answer acts with the weights `q`, so that the lump
//! is passive as a whole. With `|q| = 1` the answers are voltages or currents of
//! the circuit, for which the tolerances are made.
//!
//! The relaxations of a line [from a table](super::sampled) each have a matrix of
//! their own. A channel for each mode then reads all modes, every one with its own
//! weights of the relaxations.

use std::f64::consts::{PI, TAU};

use ohmic_base::{DriveSlot, MatrixSlot, Unknown};
use ohmic_device::{EvalContext, Layout, Stamps};

use super::growth::Relaxation;
use super::matrix::Matrix;
use super::modes::Modes;
use super::wiring::Probe;

/// The distance of two relaxations in `y`. The error is about
/// `2 exp(-pi^2 / SPACING)`.
const SPACING: f64 = 0.7;
/// The slowest and the fastest relaxation, as multiples of the reciprocal of the
/// duration of the line.
const RANGE: [f64; 2] = [1e-9, 1e9];
/// Beyond this `y` a dielectric has no relaxations worth to count.
const LAST: f64 = 40.0;
/// Eigenvalues below this share of the trace are rounding.
const NEGLIGIBLE: f64 = 1e-12;

/// What a channel stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Skin,
    Dielectric,
    /// Relaxations of the impedance or of the admittance.
    Series,
    Shunt,
}

impl Kind {
    pub(super) const ALL: [Self; 4] = [Self::Skin, Self::Dielectric, Self::Series, Self::Shunt];
}

/// What one channel adds to the shared losses of all modes.
#[derive(Clone, Debug)]
pub(super) struct Term {
    pub(super) kind: Kind,
    /// Sums of all modes that the channel reads, each with the weights of the
    /// relaxations if those are not the same for the whole kind.
    pub(super) inputs: Vec<(Vec<f64>, Option<Vec<f64>>)>,
    /// How the answer acts on each mode.
    pub(super) output: Vec<f64>,
}

/// The shared losses of the impedance.
pub(super) fn of_series(modes: &Modes) -> Vec<Term> {
    let mut terms = terms(Kind::Skin, &modes.skin);
    terms.extend(relaxed(Kind::Series, &modes.relaxations[0]));
    terms
}

/// The shared losses of the admittance.
pub(super) fn of_shunt(modes: &Modes) -> Vec<Term> {
    let mut terms = terms(Kind::Dielectric, &modes.leak);
    terms.extend(relaxed(Kind::Shunt, &modes.relaxations[1]));
    terms
}

fn relaxed(kind: Kind, relaxations: &[Relaxation<Matrix<f64>>]) -> Vec<Term> {
    let size = relaxations.first().map_or(0, |first| first.size.size());
    let alone = |mode: usize| (0..size).map(|k| if k == mode { 1.0 } else { 0.0 }).collect();
    let term = |row: usize| {
        let weights = |column| relaxations.iter().map(|term| term.size.at(row, column)).collect();
        let inputs = (0..size).map(|column| (alone(column), Some(weights(column))));
        Term { kind, inputs: inputs.collect(), output: alone(row) }
    };
    (0..size).map(term).collect()
}

/// The terms `size q q^T` of a matrix without negative eigenvalues.
fn terms(kind: Kind, matrix: &Matrix<f64>) -> Vec<Term> {
    let (values, vectors) = matrix.eigen();
    let least = NEGLIGIBLE * matrix.trace();
    let large = values.iter().enumerate().filter(|(_, value)| **value > least);
    let term = |(k, value): (usize, &f64)| {
        let output = vectors.row(k).to_vec();
        let input = output.iter().map(|cell| value * cell).collect();
        Term { kind, inputs: vec![(input, None)], output }
    };
    large.map(term).collect()
}

/// A number of the circuit that a channel reads.
#[derive(Clone, Debug)]
pub(super) struct Input {
    pub(super) probe: Probe,
    /// See [`Term::inputs`].
    pub(super) weights: Option<Vec<f64>>,
}

/// A number of the circuit that follows from the past of others.
#[derive(Clone, Debug)]
pub(super) struct Channel {
    pub(super) kind: Kind,
    /// The answer, and its equation. At rest it is zero.
    pub(super) output: Unknown,
    pub(super) inputs: Vec<Input>,
}

/// The equation of a [`Channel`], apart from the output itself.
#[derive(Clone, Debug)]
pub(super) struct Link {
    channel: Channel,
    /// The factor on each new input.
    shares: Vec<DriveSlot>,
    /// What follows from the past.
    known: DriveSlot,
    /// The entries of all unknowns of all inputs.
    pub(super) entries: Vec<MatrixSlot>,
}

impl Link {
    pub(super) fn new(
        layout: &mut dyn Layout,
        channel: Channel,
        mut drive: impl FnMut(&mut dyn Layout) -> DriveSlot,
    ) -> Self {
        let unknowns = channel.inputs.iter().flat_map(|input| &input.probe.0);
        let entries = unknowns.map(|&(column, _)| layout.entry(channel.output, column)).collect();
        let shares = channel.inputs.iter().map(|_| drive(layout)).collect();
        Self { channel, shares, known: drive(layout), entries }
    }

    /// Only for a moment that has a past.
    pub(super) fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let output = self.channel.output;
        let mut entries = self.entries.iter();
        let mut sum = cx.drives[self.known.index()];
        for (Input { probe, .. }, share) in self.channel.inputs.iter().zip(&self.shares) {
            let share = cx.drives[share.index()];
            sum += share * probe.read(cx.x);
            for (&(_, weight), slot) in probe.0.iter().zip(&mut entries) {
                out.add_g(*slot, -share * weight);
            }
        }
        out.add_f(output, -sum);
    }
}

/// `sum w s / (s + p) + constant + rate s`.
#[derive(Clone, Debug, Default)]
struct Relaxations {
    /// `p` and `w`.
    terms: Vec<[f64; 2]>,
    /// All relaxations that are too slow to see.
    constant: f64,
    /// Those that are over at once.
    rate: f64,
}

impl Relaxations {
    /// `rates` are those of a line from a table, whose inputs have the weights.
    fn new(kind: Kind, cutoff: f64, duration: f64, rates: &[f64]) -> Self {
        let [slowest, fastest] = RANGE.map(|limit| limit / duration);
        match kind {
            Kind::Skin => Self::of_skin(slowest, fastest),
            Kind::Dielectric => Self::of_dielectric(cutoff, slowest, fastest),
            Kind::Series | Kind::Shunt => {
                Self { terms: rates.iter().map(|&rate| [rate, 0.0]).collect(), ..Self::default() }
            }
        }
    }

    fn of_skin(slowest: f64, fastest: f64) -> Self {
        let scale = PI.powf(-1.5);
        let count = ((fastest / slowest).ln() / SPACING).ceil() as u32;
        let place = |k: f64| SPACING.mul_add(k, slowest.ln());
        let term = |k: u32| {
            let y = place(f64::from(k));
            [y.exp(), SPACING * scale * (y / 2.0).exp()]
        };
        Self {
            terms: (0..=count).map(term).collect(),
            constant: 2.0 * scale * (place(-0.5) / 2.0).exp(),
            rate: 2.0 * scale * (-place(f64::from(count) + 0.5) / 2.0).exp(),
        }
    }

    fn of_dielectric(cutoff: f64, slowest: f64, fastest: f64) -> Self {
        let corner = TAU * cutoff;
        let first = (slowest / corner).ln().min(-LAST);
        let mut all = Self::default();
        for k in 0..((LAST - first) / SPACING) as u32 {
            let y = SPACING.mul_add(f64::from(k), first);
            let rate = corner / (1.0 + (-2.0 * y).exp()).sqrt();
            let weight = SPACING * cutoff / (PI * y.cosh());
            if rate > fastest {
                all.rate += weight / rate;
            } else if rate < slowest {
                all.constant += weight;
            } else {
                all.terms.push([rate, weight]);
            }
        }
        all
    }

    /// For a step, what is left of every relaxation, and its answer to an input
    /// that rises by 1 in a straight line.
    fn steps(&self, step: f64) -> impl Iterator<Item = [f64; 2]> + '_ {
        self.terms.iter().map(move |[rate, _]| {
            let lost = -(-rate * step).exp_m1();
            [1.0 - lost, lost / (rate * step)]
        })
    }
}

/// The past of one channel.
#[derive(Clone, Debug)]
struct Past {
    inputs: Vec<Trace>,
    known: DriveSlot,
}

/// The past of one input, as deviations from the start.
#[derive(Clone, Debug)]
struct Trace {
    probe: Probe,
    share: DriveSlot,
    /// Of all relaxations.
    weights: Vec<f64>,
    rest: f64,
    last: f64,
    /// The answers of all relaxations, without their weights.
    states: Vec<f64>,
}

/// The pasts of all channels of one kind.
#[derive(Clone, Debug)]
pub(crate) struct Lumps {
    relaxations: Relaxations,
    channels: Vec<Past>,
    /// The last point.
    time: f64,
}

impl Lumps {
    /// `duration` is that of the line. Of `links` those of this kind count.
    pub(super) fn new<'a>(
        kind: Kind,
        (cutoff, duration): (f64, f64),
        rates: &[f64],
        links: impl Iterator<Item = &'a Link>,
    ) -> Self {
        let relaxations = Relaxations::new(kind, cutoff, duration, rates);
        let states = vec![0.0; relaxations.terms.len()];
        let common: Vec<f64> = relaxations.terms.iter().map(|[_, weight]| *weight).collect();
        let trace = |(input, &share): (&Input, &DriveSlot)| Trace {
            probe: input.probe.clone(),
            share,
            weights: input.weights.clone().unwrap_or_else(|| common.clone()),
            rest: 0.0,
            last: 0.0,
            states: states.clone(),
        };
        let past = |link: &Link| {
            let inputs = link.channel.inputs.iter().zip(&link.shares);
            Past { inputs: inputs.map(trace).collect(), known: link.known }
        };
        let channels = links.filter(|link| link.channel.kind == kind).map(past).collect();
        Self { relaxations, channels, time: 0.0 }
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    /// Starts with a past in which nothing has changed.
    pub(super) fn begin(&mut self, x: &[f64]) {
        self.time = 0.0;
        for trace in self.channels.iter_mut().flat_map(|past| &mut past.inputs) {
            trace.rest = trace.probe.read(x);
            trace.last = 0.0;
            trace.states.fill(0.0);
        }
    }

    /// Sets the numbers for a step that ends at `time`.
    pub(super) fn write(&self, time: f64, drives: &mut [f64]) {
        let step = time - self.time;
        if step <= 0.0 {
            return;
        }
        let Relaxations { constant, rate, .. } = &self.relaxations;
        let steps: Vec<_> = self.relaxations.steps(step).collect();
        for past in &self.channels {
            let mut known = 0.0;
            for trace in &past.inputs {
                let weighted = trace.weights.iter().zip(&steps);
                // The factor on a change during the step.
                let sudden: f64 = weighted.clone().map(|(w, [_, gain])| w * gain).sum();
                let sudden = sudden + rate / step;
                let each = weighted.zip(&trace.states);
                let left: f64 = each.map(|((w, [left, _]), state)| w * left * state).sum();
                let share = sudden + constant;
                known += left - sudden * trace.last - share * trace.rest;
                drives[trace.share.index()] = share;
            }
            drives[past.known.index()] = known;
        }
    }

    pub(super) fn accept(&mut self, time: f64, x: &[f64]) {
        let step = time - self.time;
        if step <= 0.0 {
            return;
        }
        let steps: Vec<_> = self.relaxations.steps(step).collect();
        for trace in self.channels.iter_mut().flat_map(|past| &mut past.inputs) {
            let new = trace.probe.read(x) - trace.rest;
            for (state, [left, gain]) in trace.states.iter_mut().zip(&steps) {
                *state = left * *state + gain * (new - trace.last);
            }
            trace.last = new;
        }
        self.time = time;
    }
}

#[cfg(test)]
mod tests {
    use num_complex::Complex64;

    use super::super::growth;
    use super::*;

    impl Relaxations {
        fn at(&self, s: Complex64) -> Complex64 {
            let sum: Complex64 = self.terms.iter().map(|[p, w]| w * s / (s + p)).sum();
            sum + self.constant + self.rate * s
        }
    }

    #[test]
    fn relaxations_are_those_of_the_losses() {
        // The last cutoff is slower than all that is of interest.
        for cutoff in [1e13, 3e9, 1e-6] {
            let sums = [Kind::Skin, Kind::Dielectric]
                .map(|kind| Relaxations::new(kind, cutoff, 1e-9, &[]));
            for exponent in -3..=6 {
                let s = Complex64::new(0.0, 1e9 * 10.0_f64.powi(exponent));
                let expected = [growth::skin(s), growth::polarization(s, cutoff)];
                for (sum, expected) in sums.iter().zip(expected) {
                    let error = (sum.at(s) / expected - 1.0).norm();
                    assert!(error < 1e-4, "{error} for {cutoff} at {s}");
                }
            }
        }
    }

    /// The answer of `sqrt(s / pi)` to a ramp is `2 / pi sqrt(t)`.
    #[test]
    fn a_ramp_through_the_skin_effect_gives_a_root() {
        let input = Input { probe: Probe(vec![(Unknown(1), 2.0)]), weights: None };
        let channel = Channel { kind: Kind::Skin, output: Unknown(2), inputs: vec![input] };
        let (shares, known) = (vec![DriveSlot(0)], DriveSlot(1));
        let link = Link { channel, shares, known, entries: Vec::new() };
        let mut lumps = Lumps::new(Kind::Skin, (1.0, 1.0), &[], std::iter::once(&link));
        lumps.begin(&[0.0, 5.0, 0.0]);
        let mut drives = [0.0; 2];
        for time in [1e-4, 0.01, 0.02, 0.5, 0.500_001, 3.0, 40.0_f64] {
            let x = [0.0, 5.0 + time / 2.0, 0.0];
            lumps.write(time, &mut drives);
            let found = drives[0] * 2.0 * x[1] + drives[1];
            lumps.accept(time, &x);
            let expected = 2.0 / PI * time.sqrt();
            assert!((found / expected - 1.0).abs() < 1e-5, "{found} {expected}");
        }
    }
}
