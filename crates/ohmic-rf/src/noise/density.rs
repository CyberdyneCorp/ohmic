//! What the noise generators add up to at the output.
//!
//! A generator is a stationary noise times a strength that follows the bias over
//! the period. With the transfer `p(t)` to the output at the frequency `f`, noise
//! from the frequency `f + k f0` arrives by the factor
//!
//! ```text
//! H(k) = mean over the period of p(t) a(t) e^(j 2 pi k f0 t)
//! ```
//!
//! where `a` is the strength. White noise has the same density everywhere, so
//! that the sum of `|H(k)|^2` over all `k` is the mean of `|p a|^2`, which leaves
//! out nothing. Other noise needs the sum.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_device::{Circuit, NoiseSource, Topology};

use super::adjoint::charge_product;
use super::samples::{Generator, Samples, transfer};

/// `k` in joules per kelvin.
const BOLTZMANN: f64 = 1.380_649e-23;
/// Fewest pairs of harmonics that are summed beyond that of the output.
const FEWEST: usize = 8;
/// The sum ends when this many pairs together add less than `REST` of it.
const PATIENCE: usize = 4;
const REST: f64 = 1e-5;
/// An unknown that loses more than this share of its size within a step is not
/// resolved.
const RESOLVED: f64 = 0.2;

/// The output noise at one frequency.
pub(super) struct Density {
    /// White and flicker noise of each generator in V²/Hz.
    pub(super) parts: Vec<f64>,
    /// What each step may get wrong of their sum.
    pub(super) local: Vec<f64>,
    /// The part of this that shorter steps may not show either.
    pub(super) hidden: Vec<f64>,
}

impl Density {
    pub(super) fn total(&self) -> f64 {
        self.parts.iter().sum()
    }
}

/// The frequencies that noise comes from.
#[derive(Clone, Copy)]
pub(super) struct Folding {
    /// The frequency of the output.
    pub(super) output: f64,
    /// The fundamental.
    pub(super) fundamental: f64,
    /// The harmonic next to which the output lies.
    pub(super) harmonic: u32,
    /// Flicker noise from below this frequency counts as coming from there. At a
    /// multiple of the fundamental it would otherwise have no limit.
    pub(super) slowest: f64,
}

/// Sums up all generators, given the transfer at every stage.
pub(super) fn density(
    samples: &Samples,
    course: &[Vec<Complex64>],
    folding: &Folding,
    circuit: &Circuit,
) -> Density {
    let mut parts = Vec::with_capacity(2 * samples.generators.len());
    let mut power = vec![0.0; course.len()];
    for generator in &samples.generators {
        let paths = paths(generator, course);
        let mut white = 0.0;
        let mut flickers = false;
        for (((path, source), stage), power) in
            paths.iter().zip(&generator.at).zip(&samples.stages).zip(&mut power)
        {
            let Some(source) = source else { continue };
            let squared = path.norm_sqr();
            white += stage.weight * squared * source.white;
            let mut density = source.white;
            if source.flicker != 0.0 {
                flickers = true;
                density += source.flicker / folding.output.powf(source.exponent);
            }
            *power += squared * density;
        }
        if generator.at.iter().flatten().any(|source| source.induced.is_some()) {
            white += induced(samples, generator, course, folding);
        }
        parts.push(white);
        parts.push(if flickers { flicker(samples, generator, &paths, folding) } else { 0.0 });
    }
    let mut local = quadrature_errors(samples, &power);
    let mut hidden = lost_energy(samples, course, &circuit.topology);
    for (local, hidden) in local.iter_mut().zip(&mut hidden) {
        *hidden *= 2.0 * BOLTZMANN * circuit.options.temperature;
        *local += *hidden;
    }
    Density { parts, local, hidden }
}

/// The transfer of a generator to the output at every stage.
fn paths(generator: &Generator, course: &[Vec<Complex64>]) -> Vec<Complex64> {
    let path = |(source, adjoint): (&Option<NoiseSource>, &Vec<Complex64>)| match source {
        Some(source) => transfer(adjoint, [source.from, source.to]),
        None => Complex64::ZERO,
    };
    generator.at.iter().zip(course).map(path).collect()
}

/// The squared gain from a signal at `f_out + k f0`, given by the equations that
/// it enters.
pub(super) fn gain(
    samples: &Samples,
    course: &[Vec<Complex64>],
    input: &[(usize, f64)],
    harmonic: i32,
) -> f64 {
    let stages = samples.stages.iter().zip(course);
    let sum: Complex64 = stages
        .map(|(stage, adjoint)| {
            let path: Complex64 = input.iter().map(|&(row, value)| adjoint[row - 1] * value).sum();
            path * stage.weight * Complex64::cis(TAU * (f64::from(harmonic) * stage.turn).fract())
        })
        .sum();
    sum.norm_sqr()
}

/// The largest squared gain that any harmonic could have. It tells how large
/// errors of [`gain`] may be.
pub(super) fn largest_gain(
    samples: &Samples,
    course: &[Vec<Complex64>],
    input: &[(usize, f64)],
) -> f64 {
    let stages = samples.stages.iter().zip(course);
    stages
        .map(|(stage, adjoint)| {
            let path: Complex64 = input.iter().map(|&(row, value)| adjoint[row - 1] * value).sum();
            path.norm_sqr() * stage.weight
        })
        .sum()
}

/// Noise with a density that falls with the frequency, summed over harmonics.
fn flicker(
    samples: &Samples,
    generator: &Generator,
    paths: &[Complex64],
    folding: &Folding,
) -> f64 {
    let rows = paths.iter().zip(&generator.at).zip(&samples.stages);
    // Weighted path and exponent.
    let terms: Vec<(Complex64, f64)> = rows
        .map(|((path, source), stage)| match source {
            Some(source) => (path * stage.weight * source.flicker.sqrt(), source.exponent),
            None => (Complex64::ZERO, 1.0),
        })
        .collect();
    let mut exponents =
        terms.iter().filter(|(path, _)| *path != Complex64::ZERO).map(|term| term.1);
    let first = exponents.next().unwrap_or(1.0);
    let is_fixed = exponents.all(|exponent| exponent == first);
    sum_harmonics(samples, folding, |frequency, turns| {
        let size = frequency.abs().max(folding.slowest);
        if is_fixed {
            let sum: Complex64 = terms.iter().zip(turns).map(|((path, _), turn)| path * turn).sum();
            return sum.norm_sqr() / size.powf(first);
        }
        let sum: Complex64 = terms
            .iter()
            .zip(turns)
            .map(|((path, exponent), turn)| path * turn * size.powf(-0.5 * exponent))
            .sum();
        sum.norm_sqr()
    })
}

/// What the induced currents of a generator add to its white noise. They come
/// from the same fluctuation, so that both add up before they are squared.
fn induced(
    samples: &Samples,
    generator: &Generator,
    course: &[Vec<Complex64>],
    folding: &Folding,
) -> f64 {
    let rows: Vec<_> = generator
        .at
        .iter()
        .zip(course)
        .zip(&samples.stages)
        .filter_map(|((source, adjoint), stage)| {
            let source = source.as_ref()?;
            let own = transfer(adjoint, [source.from, source.to]) * source.white.sqrt();
            let other = source.induced.as_ref().map_or((Complex64::ZERO, 0.0), |induced| {
                let paths = induced.paths().map(|(ends, share)| transfer(adjoint, ends) * share);
                let path = paths[0] + paths[1];
                (path * induced.white.sqrt(), induced.delay)
            });
            Some((own * stage.weight, other.0 * stage.weight, other.1))
        })
        .collect();
    let places: Vec<usize> = (0..course.len()).filter(|&at| generator.at[at].is_some()).collect();
    sum_harmonics(samples, folding, |frequency, turns| {
        let (mut own, mut both) = (Complex64::ZERO, Complex64::ZERO);
        for (&(direct, other, delay), &place) in rows.iter().zip(&places) {
            let turn = TAU * frequency * delay;
            let share = Complex64::new(0.0, turn / turn.hypot(1.0));
            own += direct * turns[place];
            both += (direct + other * share) * turns[place];
        }
        both.norm_sqr() - own.norm_sqr()
    })
}

/// Adds up a term for every harmonic, given its frequency and `e^(j 2 pi k f0 t)`
/// at every stage, until the terms no longer matter.
fn sum_harmonics(
    samples: &Samples,
    folding: &Folding,
    mut term: impl FnMut(f64, &[Complex64]) -> f64,
) -> f64 {
    let base: Vec<Complex64> =
        samples.stages.iter().map(|stage| Complex64::cis(TAU * stage.turn)).collect();
    let mut turns = vec![Complex64::ONE; base.len()];
    let Folding { output, fundamental, harmonic, .. } = *folding;
    let mut sum = term(output, &turns);
    let mut recent = [f64::INFINITY; PATIENCE];
    let fewest = FEWEST + harmonic as usize;
    // Beyond these the steps show no harmonics.
    let most = (samples.stages.len() / 4).max(fewest);
    for k in 1..=most {
        turns.iter_mut().zip(&base).for_each(|(turn, base)| *turn *= base);
        let shift = k as f64 * fundamental;
        let above = term(output + shift, &turns);
        turns.iter_mut().for_each(|turn| *turn = turn.conj());
        let below = term(output - shift, &turns);
        turns.iter_mut().for_each(|turn| *turn = turn.conj());
        sum += above + below;
        recent[k % PATIENCE] = (above + below).abs();
        if k >= fewest && recent.iter().sum::<f64>() <= REST * sum.abs() {
            break;
        }
    }
    sum
}

/// How far the integral over each step is from that of a straight line between
/// its ends. Both rules are of second order.
fn quadrature_errors(samples: &Samples, power: &[f64]) -> Vec<f64> {
    let steps = samples.mesh.len();
    let error = |step: usize| {
        let (inner, start) = (2 * step, 2 * step + 1);
        let end = 2 * ((step + 1) % steps) + 1;
        let width = samples.mesh.step(step).width;
        let stages = [inner, start].map(|at| samples.stages[at].weight * power[at]);
        (0.5 * width * (power[start] + power[end]) - stages[0] - stages[1]).abs()
    };
    (0..steps).map(error).collect()
}

/// How much of `p^T C p` each step loses that is too long to follow the loss.
///
/// In a circuit of resistors at the temperature `T`, `2 k T` times the loss is
/// exactly the noise that they add in the step. If that happens in a small part
/// of a step, no value within the step shows it. An unknown with a size of its own counts in
/// this size, as nothing else makes it and its equation comparable to volts and amperes.
fn lost_energy(samples: &Samples, course: &[Vec<Complex64>], topology: &Topology) -> Vec<f64> {
    let steps = samples.mesh.len();
    let energies: Vec<Vec<f64>> = (0..steps)
        .map(|step| {
            let values = &course[2 * step + 1];
            let charges = charge_product(samples, 2 * step + 1, values);
            let sizes = topology.unknowns[1..].iter().map(|info| info.size);
            let pairs = values.iter().zip(charges).zip(sizes);
            pairs.map(|((p, q), size)| (p.conj() * q).re * (size.value * size.equation)).collect()
        })
        .collect();
    let loss = |step: usize| -> f64 {
        let pairs = energies[step].iter().zip(&energies[(step + 1) % steps]);
        pairs
            .map(|(start, end)| {
                let change = (end - start).abs();
                if change > RESOLVED * start.abs().max(end.abs()) { change } else { 0.0 }
            })
            .sum()
    };
    (0..steps).map(loss).collect()
}
