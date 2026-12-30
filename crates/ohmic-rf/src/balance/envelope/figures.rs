//! What a radio engineer reads from an envelope: spectrum, power in the channels and modulation
//! error.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_device::{Channel, Modulation, PulseFilter, Window};

use crate::balance::fourier::{Fourier, LANES, Lanes};

/// Symbols before and after its own that the filter of the receiver takes in.
const RECEIVER_REACH: f64 = 16.0;
/// The longest delay of a circuit that is looked for, in symbols.
const MOST_DELAY: f64 = 4.0;
/// Steps of the first search for the delay in each symbol.
const DELAY_STEPS: usize = 16;
/// Halvings of these steps that follow, each by the golden section.
const REFINEMENTS: usize = 40;
/// A smaller gain of the error is rounding. Where symbols hold, many delays fit as well, and the
/// shortest counts.
const NOTICEABLE: f64 = 1e-8;
const GOLDEN: f64 = 0.618_033_988_749_895;
/// Fewest symbols that say something about the error.
const FEWEST_SYMBOLS: usize = 4;

/// Powers in watts and their ratios.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channels {
    /// The mean power around the carrier, or in the channel if there is one.
    pub power: f64,
    /// The largest power over the mean one.
    pub peak: f64,
    /// The powers in the lower and in the upper neighbour over that in the channel.
    pub neighbours: Option<[f64; 2]>,
}

/// How a signal differs from the one it should be, apart from a factor and a delay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// The root mean square of the error vector as a share of that of the signal.
    pub error: f64,
    /// The largest error vector as a share of the same.
    pub peak: f64,
    /// The factor.
    pub gain: Complex64,
    /// The delay in seconds.
    pub delay: f64,
    /// How many symbols were compared.
    pub symbols: usize,
}

/// Evenly spread samples of an envelope.
#[derive(Clone, Copy, Debug)]
pub(super) struct Samples<'a> {
    pub(super) values: &'a [Complex64],
    pub(super) step: f64,
    /// The time of the first one.
    pub(super) start: f64,
}

fn weights(window: Window, count: usize) -> Vec<f64> {
    let hann = |n: usize| 0.5 - 0.5 * (TAU * n as f64 / count as f64).cos();
    (0..count).map(|n| if window == Window::Hann { hann(n) } else { 1.0 }).collect()
}

/// The distance from the carrier of each line of a spectrum, in ascending order.
pub(super) fn offsets(count: usize, step: f64) -> Vec<f64> {
    let below = (count / 2) as f64;
    (0..count).map(|k| (k as f64 - below) / (count as f64 * step)).collect()
}

/// The amplitudes at these distances for several envelopes, with phases that count from time zero. A
/// steady tone on a line shows with its amplitude.
pub(super) fn spectra(
    signals: &[Vec<Complex64>],
    window: Window,
    (step, start): (f64, f64),
) -> Vec<Vec<Complex64>> {
    let count = signals.first().map_or(0, Vec::len);
    let weights = weights(window, count);
    let sum: f64 = weights.iter().sum();
    let plan = Fourier::new(count);
    let offsets = offsets(count, step);
    let mut found = Vec::with_capacity(signals.len());
    for group in signals.chunks(LANES) {
        let mut input = vec![Lanes::ZERO; count];
        for (lane, signal) in group.iter().enumerate() {
            for ((to, value), weight) in input.iter_mut().zip(signal).zip(&weights) {
                (to.re[lane], to.im[lane]) = (weight / sum * value.re, weight / sum * value.im);
            }
        }
        let mut output = vec![Lanes::ZERO; count];
        plan.forward(&input, &mut output);
        for lane in 0..group.len() {
            let line = |(k, offset): (usize, &f64)| {
                let from = &output[(k + count - count / 2) % count];
                Complex64::new(from.re[lane], from.im[lane])
                    * Complex64::cis(-TAU * (offset * start).fract())
            };
            found.push(offsets.iter().enumerate().map(line).collect());
        }
    }
    found
}

/// The powers of an envelope whose square times `factor` is a power.
pub(super) fn channels(
    samples: Samples<'_>,
    window: Window,
    factor: f64,
    channel: Option<Channel>,
) -> Channels {
    let squares = || samples.values.iter().map(|value| factor * value.norm_sqr());
    let count = samples.values.len();
    let mean = squares().sum::<f64>() / count as f64;
    let peak = squares().fold(0.0, f64::max) / mean;
    let Some(Channel { width, spacing }) = channel else {
        return Channels { power: mean, peak, neighbours: None };
    };
    let weights = weights(window, count);
    let sum: f64 = weights.iter().sum();
    let squared: f64 = weights.iter().map(|weight| weight * weight).sum();
    let scale = factor * sum * sum / (count as f64 * squared);
    let lines = spectra(&[samples.values.to_vec()], window, (samples.step, samples.start));
    let offsets = offsets(count, samples.step);
    let line = 1.0 / (count as f64 * samples.step);
    let around = |middle: f64| -> f64 {
        let each = lines[0].iter().zip(&offsets).map(|(value, offset)| {
            // A line at the edge of the channel counts by the part of it that lies inside.
            let inside = (0.5 * width - (offset - middle).abs()) / line + 0.5;
            inside.clamp(0.0, 1.0) * scale * value.norm_sqr()
        });
        each.sum()
    };
    let power = around(0.0);
    let neighbours = [-spacing, spacing].map(|middle| around(middle) / power);
    Channels { power, peak, neighbours: Some(neighbours) }
}

/// What the signal should be, and when its symbols are.
pub(super) enum Ideal<'a> {
    Source(&'a Modulation),
    Samples(Samples<'a>, f64),
}

impl Ideal<'_> {
    fn symbol(&self) -> f64 {
        match self {
            Self::Source(modulation) => modulation.symbol,
            Self::Samples(_, symbol) => *symbol,
        }
    }

    /// The middle of the first symbol. Those of a voltage are at time zero and so on.
    fn first(&self) -> f64 {
        match self {
            Self::Source(modulation) => modulation.delay + 0.5 * modulation.symbol,
            Self::Samples(..) => 0.0,
        }
    }

    fn filter(&self) -> PulseFilter {
        match self {
            Self::Source(modulation) => modulation.filter,
            Self::Samples(..) => PulseFilter::Hold,
        }
    }
}

/// Compares an envelope with the ideal one at the middle of every symbol, both behind the filter of
/// the receiver, with the factor and the delay that suit best. Returns nothing if there are too few
/// symbols.
pub(super) fn quality(samples: Samples<'_>, ideal: &Ideal<'_>) -> Option<Quality> {
    let symbol = ideal.symbol();
    let receiver = Receiver::new(ideal.filter(), symbol, samples.step);
    let end = samples.start + (samples.values.len() - 1) as f64 * samples.step;
    let least = samples.start + receiver.reach();
    let most = end - receiver.reach() - MOST_DELAY * symbol;
    let first = ((least - ideal.first()) / symbol - 1e-6).ceil();
    let times: Vec<f64> = (0..)
        .map(|k| ideal.first() + (first + f64::from(k)) * symbol)
        .take_while(|&time| time <= most)
        .collect();
    if times.len() < FEWEST_SYMBOLS {
        return None;
    }
    let ideal_at = |time: f64| match ideal {
        Ideal::Source(modulation) => {
            let [i, q] = modulation.envelope(time);
            Complex64::new(i, q)
        }
        Ideal::Samples(samples, _) => samples.at(time),
    };
    let wanted: Vec<Complex64> =
        times.iter().map(|&time| receiver.receive(ideal_at, time)).collect();
    let compare = |delay: f64| {
        let found = times.iter().map(|time| receiver.receive(|t| samples.at(t), time + delay));
        compare(&found.collect::<Vec<_>>(), &wanted, delay)
    };
    let steps = MOST_DELAY as usize * DELAY_STEPS;
    let step = symbol / DELAY_STEPS as f64;
    let better = |a: Quality, b: Quality| if b.error < a.error - NOTICEABLE { b } else { a };
    let mut best = (0..=steps).map(|k| compare(k as f64 * step)).reduce(better)?;
    let (mut from, mut to) = ((best.delay - step).max(0.0), best.delay + step);
    for _ in 0..REFINEMENTS {
        let [a, b] = [to - GOLDEN * (to - from), from + GOLDEN * (to - from)].map(compare);
        if a.error < b.error {
            to = b.delay
        } else {
            from = a.delay
        }
        best = better(better(best, a), b);
    }
    Some(best)
}

/// The errors after the factor of least squares.
fn compare(found: &[Complex64], wanted: &[Complex64], delay: f64) -> Quality {
    let size: f64 = wanted.iter().map(Complex64::norm_sqr).sum();
    let product: Complex64 =
        found.iter().zip(wanted).map(|(found, wanted)| found * wanted.conj()).sum();
    let gain = product / size;
    let errors = found.iter().zip(wanted).map(|(found, wanted)| (found - gain * wanted).norm_sqr());
    let (sum, most) = errors.fold((0.0, 0.0), |(sum, most), e| (sum + e, f64::max(most, e)));
    let signal = gain.norm_sqr() * size;
    Quality {
        error: (sum / signal).sqrt(),
        peak: (most * found.len() as f64 / signal).sqrt(),
        gain,
        delay,
        symbols: found.len(),
    }
}

impl Samples<'_> {
    /// The value between two samples, on the cubic through the four around it.
    fn at(&self, time: f64) -> Complex64 {
        let place = (time - self.start) / self.step;
        let last = self.values.len().saturating_sub(4) as f64;
        let first = (place.floor() - 1.0).clamp(0.0, last);
        let x = place - first;
        let near = &self.values[first as usize..];
        let factor = |own: usize| -> f64 {
            let others = (0..4_usize).filter(|&other| other != own);
            others.map(|other| (x - other as f64) / (own as f64 - other as f64)).product()
        };
        near.iter().take(4).enumerate().map(|(own, value)| value * factor(own)).sum()
    }
}

/// The filter of a receiver: that of a root cosine once more, or none.
struct Receiver {
    filter: PulseFilter,
    symbol: f64,
    /// The distance between two places at which the signal is taken.
    step: f64,
}

impl Receiver {
    const fn new(filter: PulseFilter, symbol: f64, step: f64) -> Self {
        Self { filter, symbol, step }
    }

    const fn is_matched(&self) -> bool {
        matches!(self.filter, PulseFilter::RootCosine(_))
    }

    fn reach(&self) -> f64 {
        if self.is_matched() { RECEIVER_REACH * self.symbol } else { 0.0 }
    }

    /// The signal behind the filter at `time`.
    fn receive(&self, signal: impl Fn(f64) -> Complex64, time: f64) -> Complex64 {
        if !self.is_matched() {
            return signal(time);
        }
        let count = (self.reach() / self.step) as i32;
        let sum: Complex64 = (-count..=count)
            .map(|at| {
                let distance = f64::from(at) * self.step;
                self.filter.pulse(distance / self.symbol) * signal(time + distance)
            })
            .sum();
        sum * (self.step / self.symbol)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

    use super::*;

    fn wave(count: usize, value: impl Fn(f64) -> Complex64) -> Vec<Complex64> {
        (0..count).map(|n| value(n as f64)).collect()
    }

    #[test]
    fn a_tone_shows_with_its_amplitude_and_phase() {
        let tone = |n: f64| Complex64::from_polar(3.0, TAU * 5.0 * (n + 7.0) / 40.0 + 0.4);
        for window in [Window::Rectangular, Window::Hann] {
            let lines = spectra(&[wave(40, tone)], window, (0.5, 3.5));
            let offsets = offsets(40, 0.5);
            assert_eq!((offsets[0], offsets[20], offsets[25]), (-1.0, 0.0, 0.25));
            assert!((lines[0][25] - Complex64::from_polar(3.0, 0.4)).norm() < 1e-12);
            assert!(lines[0][30].norm() < 1e-12);
        }
    }

    #[test]
    fn powers_add_up_over_the_channels() {
        // 2 V at the carrier and 0.2 V in the upper neighbour, at 50 ohms.
        let signal = wave(400, |n| Complex64::new(2.0, 0.0) + 0.2 * Complex64::cis(TAU * n / 8.0));
        let samples = Samples { values: &signal, step: 1.0, start: 0.0 };
        let channel = Channel { width: 0.1, spacing: 0.125 };
        for window in [Window::Rectangular, Window::Hann] {
            let found = channels(samples, window, 0.01, Some(channel));
            assert!((found.power - 0.04).abs() < 1e-12, "{found:?}");
            let [lower, upper] = found.neighbours.unwrap();
            assert!((upper - 0.01).abs() < 1e-12 && lower < 1e-12, "{found:?}");
            assert!((found.peak - 2.2 * 2.2 / 4.04).abs() < 1e-12);
        }
        let all = channels(samples, Window::Hann, 0.01, None);
        assert!((all.power - 0.0404).abs() < 1e-12 && all.neighbours.is_none());
    }

    fn source(filter: PulseFilter) -> Modulation {
        let symbols = [[1, 1], [1, -1], [-1, -1], [1, 1], [-1, 1], [-1, -1], [-1, 1]];
        Modulation {
            amplitude: 1.0,
            frequency: 1.0,
            phase: 0.0,
            symbol: 1.0,
            delay: 0.0,
            symbols: symbols.map(|symbol| symbol.map(f64::from)).to_vec(),
            filter,
        }
    }

    /// A signal that comes late, larger and turned has no error, and a known one shows.
    #[test]
    fn the_error_leaves_out_a_factor_and_a_delay() {
        let gain = Complex64::from_polar(3.0, 1.0);
        for filter in [PulseFilter::Cosine(0.4), PulseFilter::RootCosine(0.3)] {
            let source = source(filter);
            let at = |n: f64| {
                let [i, q] = source.envelope(n / 16.0 - 1.27);
                gain * Complex64::new(i, q)
            };
            let signal = wave(1000, at);
            let samples = Samples { values: &signal, step: 1.0 / 16.0, start: 0.0 };
            let found = quality(samples, &Ideal::Source(&source)).unwrap();
            assert!(found.error < 2e-4, "{found:?}");
            assert!((found.delay - 1.27).abs() < 1e-3 && (found.gain - gain).norm() < 1e-3);
            assert!(found.symbols > 20);
            let short = Samples { values: &signal[..64], ..samples };
            assert!(quality(short, &Ideal::Source(&source)).is_none());
        }
        // An offset of a tenth of each symbol, whose mean of 1/7 and 1/7 the factor takes in part.
        let source = source(PulseFilter::Hold);
        let signal = wave(1601, |n| {
            let [i, q] = source.envelope((n / 16.0 - 1e-9).max(0.0));
            Complex64::new(i + 0.1, q)
        });
        let samples = Samples { values: &signal, step: 1.0 / 16.0, start: 0.0 };
        let found = quality(samples, &Ideal::Source(&source)).unwrap();
        assert!((found.error - 0.1 / 2.0_f64.sqrt()).abs() < 2e-3, "{found:?}");
        let itself = quality(samples, &Ideal::Samples(samples, 1.0)).unwrap();
        assert!(itself.error < 1e-9 && itself.delay < 1e-9, "{itself:?}");
    }

    /// Rounding would choose any place within a symbol that holds.
    #[test]
    fn the_shortest_of_equal_delays_counts() {
        let source = source(PulseFilter::Hold);
        let signal = wave(1000, |n| {
            let [i, q] = source.envelope(n / 16.0);
            Complex64::new(i, q) * (1.0 + 1e-12 * (7.0 * n).sin())
        });
        let samples = Samples { values: &signal, step: 1.0 / 16.0, start: 0.0 };
        let found = quality(samples, &Ideal::Source(&source)).unwrap();
        assert!(found.delay.abs() < f64::EPSILON && found.error < 1e-9, "{found:?}");
    }

    /// Symbols of a voltage are at whole multiples of their length, wherever the samples begin.
    #[test]
    fn symbols_of_a_voltage_count_from_time_zero() {
        let source = source(PulseFilter::Cosine(0.4));
        let ideal = wave(1000, |n| {
            let [i, q] = source.envelope((n + 6.0) / 16.0 + 0.5);
            Complex64::new(i, q)
        });
        // Wrong everywhere but close to the symbols.
        let actual: Vec<Complex64> = ideal
            .iter()
            .enumerate()
            .map(|(n, value)| if (3..14).contains(&((n + 6) % 16)) { value + 0.3 } else { *value })
            .collect();
        let samples = |values| Samples { values, step: 1.0 / 16.0, start: 6.0 / 16.0 };
        let found = quality(samples(&actual), &Ideal::Samples(samples(&ideal), 1.0)).unwrap();
        assert!(found.error < 1e-9, "{found:?}");
    }
}
