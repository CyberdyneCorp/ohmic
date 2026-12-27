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

use std::f64::consts::{PI, TAU};

use ohmic_base::{DriveSlot, MatrixSlot, Unknown};
use ohmic_device::{EvalContext, Layout, Stamps};

use super::matrix::Matrix;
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
}

impl Kind {
    pub(super) const ALL: [Self; 2] = [Self::Skin, Self::Dielectric];
}

/// One term of a matrix without negative eigenvalues: `size q q^T`.
#[derive(Clone, Debug)]
pub(super) struct Term {
    /// `size q`
    pub(super) input: Vec<f64>,
    /// `q`
    pub(super) output: Vec<f64>,
}

pub(super) fn terms(matrix: &Matrix<f64>) -> Vec<Term> {
    let (values, vectors) = matrix.eigen();
    let least = NEGLIGIBLE * matrix.trace();
    let large = values.iter().enumerate().filter(|(_, value)| **value > least);
    let term = |(k, value): (usize, &f64)| {
        let output = vectors.row(k).to_vec();
        Term { input: output.iter().map(|cell| value * cell).collect(), output }
    };
    large.map(term).collect()
}

/// A number of the circuit that follows from the past of another one.
#[derive(Clone, Debug)]
pub(super) struct Channel {
    pub(super) kind: Kind,
    /// The answer, and its equation. At rest it is zero.
    pub(super) output: Unknown,
    pub(super) input: Probe,
}

/// The equation of a [`Channel`], apart from the output itself.
#[derive(Clone, Debug)]
pub(super) struct Link {
    channel: Channel,
    /// The factor on the new input, and what follows from the past.
    pub(super) drives: [DriveSlot; 2],
    /// The entries of all unknowns of the input.
    pub(super) entries: Vec<MatrixSlot>,
}

impl Link {
    pub(super) fn new(layout: &mut dyn Layout, channel: Channel, drives: [DriveSlot; 2]) -> Self {
        let unknowns = channel.input.0.iter();
        let entries = unknowns.map(|&(column, _)| layout.entry(channel.output, column)).collect();
        Self { channel, drives, entries }
    }

    /// Only for a moment that has a past.
    pub(super) fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let [share, known] = self.drives.map(|slot| cx.drives[slot.index()]);
        let Channel { output, input, .. } = &self.channel;
        out.add_f(*output, -share.mul_add(input.read(cx.x), known));
        for (slot, (_, weight)) in self.entries.iter().zip(&input.0) {
            out.add_g(*slot, -share * weight);
        }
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
    fn new(kind: Kind, cutoff: f64, duration: f64) -> Self {
        let [slowest, fastest] = RANGE.map(|limit| limit / duration);
        match kind {
            Kind::Skin => Self::of_skin(slowest, fastest),
            Kind::Dielectric => Self::of_dielectric(cutoff, slowest, fastest),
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

/// The past of one channel, as deviations from the start.
#[derive(Clone, Debug)]
struct Past {
    input: Probe,
    drives: [DriveSlot; 2],
    rest: f64,
    last: f64,
    /// The answers of all relaxations.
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
    /// `duration` is that of the line, and `links` are of this kind.
    pub(super) fn new<'a>(
        kind: Kind,
        cutoff: f64,
        duration: f64,
        links: impl Iterator<Item = &'a Link>,
    ) -> Self {
        let relaxations = Relaxations::new(kind, cutoff, duration);
        let states = vec![0.0; relaxations.terms.len()];
        let past = |link: &Link| Past {
            input: link.channel.input.clone(),
            drives: link.drives,
            rest: 0.0,
            last: 0.0,
            states: states.clone(),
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
        for past in &mut self.channels {
            past.rest = past.input.read(x);
            past.last = 0.0;
            past.states.fill(0.0);
        }
    }

    /// Sets the numbers for a step that ends at `time`.
    pub(super) fn write(&self, time: f64, drives: &mut [f64]) {
        let step = time - self.time;
        if step <= 0.0 {
            return;
        }
        let Relaxations { terms, constant, rate } = &self.relaxations;
        let steps: Vec<_> = self.relaxations.steps(step).collect();
        // The factor on a change during the step.
        let sudden: f64 = terms.iter().zip(&steps).map(|([_, w], [_, gain])| w * gain).sum();
        let sudden = sudden + rate / step;
        for past in &self.channels {
            let each = terms.iter().zip(&steps).zip(&past.states);
            let left: f64 = each.map(|(([_, w], [left, _]), state)| w * left * state).sum();
            let share = sudden + constant;
            let numbers = [share, left - sudden * past.last - share * past.rest];
            for (slot, number) in past.drives.iter().zip(numbers) {
                drives[slot.index()] = number;
            }
        }
    }

    pub(super) fn accept(&mut self, time: f64, x: &[f64]) {
        let step = time - self.time;
        if step <= 0.0 {
            return;
        }
        let steps: Vec<_> = self.relaxations.steps(step).collect();
        for past in &mut self.channels {
            let new = past.input.read(x) - past.rest;
            for (state, [left, gain]) in past.states.iter_mut().zip(&steps) {
                *state = left * *state + gain * (new - past.last);
            }
            past.last = new;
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
            let sums = Kind::ALL.map(|kind| Relaxations::new(kind, cutoff, 1e-9));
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
        let channel =
            Channel { kind: Kind::Skin, output: Unknown(2), input: Probe(vec![(Unknown(1), 2.0)]) };
        let link = Link { channel, drives: [DriveSlot(0), DriveSlot(1)], entries: Vec::new() };
        let mut lumps = Lumps::new(Kind::Skin, 1.0, 1.0, std::iter::once(&link));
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
