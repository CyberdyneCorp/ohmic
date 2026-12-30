//! The harmonics of sources, from their waveforms instead of from samples.
//!
//! A pulse between two points in time leaves no trace in the samples, and its
//! corners have harmonics that look like slower ones there. A source announces
//! its corners. Where its waveform is a line between them, a formula gives the
//! harmonics.

use std::array::from_ref;
use std::f64::consts::{PI, TAU};

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult};

use super::transform::Transform;
use crate::circuit::PeriodicCircuit;
use crate::sources::{Single, Wave, Witness};
use crate::spectrum::{Grid, Instant};

/// The least share of the alternating power of a source that its harmonics have
/// to hold. A sine has all of it, and a square wave needs three harmonics.
const LEAST_POWER: f64 = 0.9;
/// Most corners in a period.
const MOST_CORNERS: usize = 1 << 20;
/// The distance from a line, as a share of the swing, that is none.
const STRAIGHT: f64 = 1e-6;
/// Where each line is looked at.
const PLACES: [f64; 3] = [0.25, 0.5, 0.75];
/// Times at which the harmonics of a curved waveform are compared with it.
const CHECKS: u32 = 64;
/// Spreads these times without a pattern that a harmonic could share.
const GOLDEN: f64 = 0.618_034;
/// The angle below which a series replaces a difference of almost equal numbers.
const SMALL: f64 = 0.1;

/// What the samples of the sources get wrong.
#[derive(Debug, Default)]
pub(super) struct Drives {
    /// The components of the currents of all sources less those of their
    /// samples. The last equations are left out if there is no difference.
    correction: Vec<f64>,
    /// An equation with a source most of whose waveform is lost.
    pub(super) lost: Option<usize>,
}

impl Drives {
    /// Compares every source with its samples on `grid`.
    pub(super) fn new(
        circuit: &PeriodicCircuit,
        grid: &Grid,
        transform: &Transform,
        cancel: &CancelToken,
    ) -> SimResult<Self> {
        let mut drives = Self::default();
        let mut witness = circuit.witness();
        let instants = grid.instants();
        for (tone, sources) in circuit.driven().iter().enumerate() {
            let tone = Tone::new(tone, grid, &instants);
            for source in sources {
                cancel.check()?;
                drives.compare(from_ref(source), &tone, transform, &mut witness, cancel)?;
            }
        }
        for tuner in circuit.tuners() {
            let place = drives.place(tuner.row, transform.components());
            for (product, lost) in &tuner.lost_source {
                // The constant part comes first, then the two parts of each product.
                let found = grid.products().iter().position(|other| other == product);
                if let Some(at @ 1..) = found {
                    place[2 * at - 1] += lost.re;
                    place[2 * at] += lost.im;
                }
            }
        }
        Ok(drives)
    }

    /// The correction of an equation, counted without ground.
    fn place(&mut self, row: usize, size: usize) -> &mut [f64] {
        if self.correction.len() < (row + 1) * size {
            self.correction.resize((row + 1) * size, 0.0);
        }
        &mut self.correction[row * size..(row + 1) * size]
    }

    fn compare(
        &mut self,
        source: Single<'_>,
        tone: &Tone,
        transform: &Transform,
        witness: &mut Witness<'_>,
        cancel: &CancelToken,
    ) -> SimResult<()> {
        let lines = Lines::find(source, tone, witness);
        let rows: Vec<usize> = lines.iter().map(|lines| lines.row).collect();
        for Wave { row, values } in witness.waves(source, &tone.times, &rows) {
            let mut sampled = vec![0.0; transform.components()];
            transform.analyse(&tone.spread(&values, transform.times()), &mut sampled);
            let power = if let Some(lines) = lines.iter().find(|lines| lines.row == row) {
                let exact = lines.amplitudes(tone, cancel)?;
                self.correct(row, tone, &exact, &sampled);
                lines.power(&exact)
            } else {
                tone.power(source, row, &sampled, witness)
            };
            if power < LEAST_POWER {
                self.lost.get_or_insert(row);
            }
        }
        Ok(())
    }

    fn correct(&mut self, row: usize, tone: &Tone, exact: &[Complex64], sampled: &[f64]) {
        let place = self.place(row - 1, sampled.len());
        for (&(product, _), exact) in tone.harmonics.iter().zip(exact) {
            if product == 0 {
                place[0] += exact.re - sampled[0];
                continue;
            }
            let at = 2 * product - 1;
            place[at] += exact.re - sampled[at];
            place[at + 1] += exact.im - sampled[at + 1];
        }
    }

    /// Adds the difference to a residual that comes from samples, for sources
    /// of `scale` times their size.
    pub(super) fn add(&self, residual: &mut [f64], scale: f64) {
        for (residual, value) in residual.iter_mut().zip(&self.correction) {
            *residual += scale * value;
        }
    }
}

/// One tone of a grid.
struct Tone {
    start: f64,
    period: f64,
    /// The times in one period.
    times: Vec<f64>,
    /// How many points of the grid in a row have the same time.
    repeats: usize,
    /// Its harmonics among the products, each with its number. The first is the
    /// constant part, and the numbers go up by one.
    harmonics: Vec<(usize, u32)>,
}

impl Tone {
    fn new(tone: usize, grid: &Grid, instants: &[Instant]) -> Self {
        let counts = grid.counts();
        let repeats = if tone == 0 { 1 } else { counts[0] };
        let times: Vec<f64> = (0..counts[tone]).map(|at| instants[at * repeats][tone]).collect();
        let pure = grid.products().iter().enumerate();
        let pure = pure.filter(|(_, product)| product[1 - tone] == 0);
        Self {
            start: times[0],
            period: grid.frequency(if tone == 0 { [1, 0] } else { [0, 1] }).recip(),
            times,
            repeats,
            harmonics: pure.map(|(at, product)| (at, product[tone].unsigned_abs())).collect(),
        }
    }

    /// The values at all points of the grid of a signal that follows this tone.
    fn spread(&self, values: &[f64], points: usize) -> Vec<f64> {
        (0..points).map(|at| values[at / self.repeats % values.len()]).collect()
    }

    /// The share of the alternating power of a waveform that `components` hold.
    /// It is negative if they are far from the waveform.
    fn power(
        &self,
        source: Single<'_>,
        row: usize,
        components: &[f64],
        witness: &mut Witness<'_>,
    ) -> f64 {
        let shares: Vec<f64> = (1..=CHECKS).map(|k| (f64::from(k * k) * GOLDEN).fract()).collect();
        let times: Vec<f64> = shares.iter().map(|share| self.start + share * self.period).collect();
        let waves = witness.waves(source, &times, &[row]);
        let Some(wave) = waves.iter().find(|wave| wave.row == row) else { return 1.0 };
        let (mut lost, mut all) = (0.0, 0.0);
        for (share, value) in shares.iter().zip(&wave.values) {
            let step = Complex64::cis(TAU * share);
            let mut turn = step;
            let mut rest = value - components[0];
            all += rest * rest;
            for &(at, _) in &self.harmonics[1..] {
                rest -= components[2 * at - 1] * turn.re - components[2 * at] * turn.im;
                turn *= step;
            }
            lost += rest * rest;
        }
        if all > 0.0 { 1.0 - lost / all } else { 1.0 }
    }
}

/// A waveform of lines between corners.
struct Lines {
    row: usize,
    /// Each with its middle and its length as shares of the period, and the
    /// values at its ends.
    lines: Vec<[f64; 4]>,
}

impl Lines {
    /// Finds the waveforms of a source, unless it has no corners or is curved
    /// between them.
    fn find(source: Single<'_>, tone: &Tone, witness: &mut Witness<'_>) -> Vec<Self> {
        let end = tone.start + tone.period;
        let mut nodes = vec![tone.start];
        let mut last = tone.start;
        while let Some(next) = source[0].next_breakpoint(last).filter(|&next| next > last) {
            if next >= end || nodes.len() == MOST_CORNERS {
                break;
            }
            nodes.push(next);
            last = next;
        }
        if nodes.len() == 1 || !source[0].is_linear() {
            return Vec::new();
        }
        nodes.push(end);
        let inside = |pair: &[f64]| PLACES.map(|share| pair[0] + share * (pair[1] - pair[0]));
        let times: Vec<f64> = nodes.windows(2).flat_map(inside).collect();
        let waves = witness.waves(source, &times, &[]);
        let found: Option<Vec<Self>> =
            waves.iter().map(|wave| Self::through(wave, &nodes, tone)).collect();
        found.unwrap_or_default()
    }

    /// The lines through three values between any two nodes, if they are lines.
    fn through(wave: &Wave, nodes: &[f64], tone: &Tone) -> Option<Self> {
        let most = wave.values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let least = wave.values.iter().copied().fold(f64::INFINITY, f64::min);
        let line = |(pair, values): (&[f64], &[f64; 3])| {
            let [early, middle, late] = *values;
            let is_straight = (0.5 * (early + late) - middle).abs() <= STRAIGHT * (most - least);
            let rise = late - early;
            is_straight.then_some([
                (0.5 * (pair[0] + pair[1]) - tone.start) / tone.period,
                (pair[1] - pair[0]) / tone.period,
                middle - rise,
                middle + rise,
            ])
        };
        let lines = nodes.windows(2).zip(wave.values.as_chunks::<3>().0).map(line);
        Some(Self { row: wave.row, lines: lines.collect::<Option<_>>()? })
    }

    /// The mean, then the amplitude of every harmonic of the tone.
    fn amplitudes(&self, tone: &Tone, cancel: &CancelToken) -> SimResult<Vec<Complex64>> {
        let amplitude = |&(_, harmonic): &(usize, u32)| {
            cancel.check()?;
            let sides = if harmonic == 0 { 1.0 } else { 2.0 };
            let k = f64::from(harmonic);
            let part = |&[middle, length, from, to]: &[f64; 4]| {
                let (mean, slope) = moments(PI * k * length);
                let turn = Complex64::cis(-TAU * (k * middle).fract());
                let value = Complex64::new(0.5 * (from + to) * mean, -0.5 * (to - from) * slope);
                sides * length * turn * value
            };
            Ok(self.lines.iter().map(part).sum())
        };
        tone.harmonics.iter().map(amplitude).collect()
    }

    /// The share of the alternating power that these amplitudes have.
    fn power(&self, amplitudes: &[Complex64]) -> f64 {
        let mean = amplitudes[0].re;
        let square = |&[_, length, from, to]: &[f64; 4]| {
            let (from, to) = (from - mean, to - mean);
            length * (from * from + from * to + to * to) / 3.0
        };
        let all: f64 = self.lines.iter().map(square).sum();
        let kept: f64 = amplitudes[1..].iter().map(|value| 0.5 * value.norm_sqr()).sum();
        if all > 0.0 { kept / all } else { 1.0 }
    }
}

/// The means over `-1 < u < 1` of `cos(a u)` and of `u sin(a u)`.
fn moments(angle: f64) -> (f64, f64) {
    if angle < SMALL {
        let square = angle * angle;
        let mean = 1.0 - square / 6.0 * (1.0 - square / 20.0 * (1.0 - square / 42.0));
        let slope =
            angle / 3.0 * (1.0 - square / 10.0 * (1.0 - square / 28.0 * (1.0 - square / 54.0)));
        return (mean, slope);
    }
    let (sin, cos) = angle.sin_cos();
    (sin / angle, (sin - angle * cos) / (angle * angle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_series_continues_the_formula() {
        let (above, below) = (moments(SMALL), moments(SMALL * (1.0 - 1e-12)));
        assert!((above.0 - below.0).abs() < 1e-12 && (above.1 - below.1).abs() < 1e-12);
        assert_eq!(moments(0.0), (1.0, 0.0));
    }
}
