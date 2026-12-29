//! The fast Fourier transform.

use std::f64::consts::TAU;

use num_complex::Complex64;

use crate::value::{Data, Vector};

/// Transforms in place. The length must be a power of two. `sign` is -1 for
/// the forward transform and 1 for the inverse one, which is not scaled.
fn butterflies(values: &mut [Complex64], sign: f64) {
    let count = values.len();
    let bits = count.trailing_zeros();
    if bits == 0 {
        return;
    }
    for at in 0..count {
        let mirrored = at.reverse_bits() >> (usize::BITS - bits);
        if at < mirrored {
            values.swap(at, mirrored);
        }
    }
    // One table of factors is more exact than repeated multiplication.
    let factors: Vec<Complex64> =
        (0..count / 2).map(|at| Complex64::cis(sign * TAU * at as f64 / count as f64)).collect();
    let mut half = 1;
    while half < count {
        let stride = count / (2 * half);
        for block in values.chunks_exact_mut(2 * half) {
            let (low, high) = block.split_at_mut(half);
            for (at, (a, b)) in low.iter_mut().zip(high).enumerate() {
                let turned = *b * factors[at * stride];
                (*a, *b) = (*a + turned, *a - turned);
            }
        }
        half *= 2;
    }
}

/// Pads with zeros to a power of two.
fn padded(values: impl Iterator<Item = Complex64>) -> Vec<Complex64> {
    let mut values: Vec<Complex64> = values.collect();
    values.resize(values.len().next_power_of_two(), Complex64::ZERO);
    values
}

/// The amplitudes of the frequencies from zero to half the sampling rate.
/// `length` is the number of samples before padding.
fn amplitudes(samples: Vec<Complex64>, length: usize) -> Vec<Complex64> {
    let mut values = samples;
    let count = values.len();
    butterflies(&mut values, -1.0);
    values.truncate(count / 2 + 1);
    let scale = length as f64;
    let last = values.len() - 1;
    for (at, value) in values.iter_mut().enumerate() {
        // The first and the last frequency have no partner on the negative side.
        *value *= if at == 0 || at == last { 1.0 } else { 2.0 } / scale;
    }
    values
}

/// `fft(x)`: amplitudes, with a window over the samples at the places `scale`.
/// Unlike [`transform`] the window ends at the last sample, as in ngspice. Complex data have a
/// value for the negative frequencies too, which follow the positive ones.
pub(super) fn forward(x: &Vector, scale: &[f64], window: Window) -> Vector {
    let last = scale.last().copied().unwrap_or(0.0);
    let span = last - scale.first().copied().unwrap_or(0.0);
    let part = |at: f64| if span > 0.0 { (last - at) / span } else { 0.0 };
    let weighted = x.data.iter().zip(scale).map(|(value, &at)| value * window.weight(part(at)));
    let mut values = padded(weighted);
    if x.data.is_complex() {
        butterflies(&mut values, -1.0);
        let count = x.len() as f64;
        values.iter_mut().for_each(|value| *value /= count);
    } else {
        values = amplitudes(values, x.len());
    }
    x.with(Data::Complex(values))
}

/// `ifft(x)`: the signal whose amplitudes [`forward`] gives. `samples` is the
/// length that the signal had if [`forward`] had to pad it. Any other number
/// stands for a signal that was not padded. One value more than a power of two is what a real signal
/// leaves. Otherwise there are values for negative frequencies, and the signal is complex.
pub(super) fn inverse(x: &Vector, samples: usize) -> Vector {
    if x.len() > 2 && !(x.len() - 1).is_power_of_two() {
        let mut values = padded(x.data.iter());
        restore(&mut values, samples);
        return x.with(Data::Complex(values));
    }
    let half = (x.len().max(2) - 1).next_power_of_two();
    let count = 2 * half;
    let mut values = vec![Complex64::ZERO; count];
    for (at, value) in x.data.iter().enumerate() {
        if at == 0 || at == half {
            values[at] = value;
        } else {
            values[at] = value / 2.0;
            values[count - at] = value.conj() / 2.0;
        }
    }
    restore(&mut values, samples);
    x.with(Data::Real(values.into_iter().map(|value| value.re).collect()))
}

/// Turns amplitudes into the signal, and leaves out what was padded.
fn restore(values: &mut Vec<Complex64>, samples: usize) {
    let count = values.len();
    butterflies(values, 1.0);
    let fits = samples > 1 && samples.next_power_of_two() == count;
    let samples = if fits { samples } else { count };
    values.truncate(samples);
    let share = samples as f64 / count as f64;
    values.iter_mut().for_each(|value| *value *= share);
}

/// A window, which makes signals that do not fit the time span spread less.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Window {
    Rectangular,
    Hanning,
    Hamming,
    Triangle,
    Blackman,
    FlatTop,
    /// A normal distribution. The ends of the time are this many standard deviations away.
    Gaussian(u8),
}

impl Window {
    /// The window with the name that `set specwindow` takes. `order` is that of `gaussian`.
    pub(crate) fn named(name: &str, order: u8) -> Option<Self> {
        Some(match name {
            "none" | "rectangular" => Self::Rectangular,
            "hanning" | "cosine" => Self::Hanning,
            "hamming" => Self::Hamming,
            "triangle" | "bartlet" | "bartlett" => Self::Triangle,
            "blackman" => Self::Blackman,
            "flattop" => Self::FlatTop,
            "gaussian" => Self::Gaussian(order),
            _ => return None,
        })
    }

    /// The weight at `part` of the time span, counted from its end. The mean weight is 1, so that
    /// amplitudes keep their size.
    fn weight(self, part: f64) -> f64 {
        let cosine = |factor: f64, turns: f64| factor * (TAU * turns * part).cos();
        match self {
            Self::Rectangular => 1.0,
            Self::Hanning => 1.0 - (TAU * part).cos(),
            Self::Hamming => 1.0 - 0.46 / 0.54 * (TAU * part).cos(),
            Self::Triangle => 2.0 - (4.0 * part - 2.0).abs(),
            Self::Blackman => 1.0 - cosine(0.5 / 0.42, 1.0) + cosine(0.08 / 0.42, 2.0),
            Self::FlatTop => {
                1.0 - cosine(1.93, 1.0) + cosine(1.29, 2.0) - cosine(0.388, 3.0)
                    + cosine(0.032, 4.0)
            }
            Self::Gaussian(order) => {
                // The share of a normal distribution within `order` standard deviations.
                let share = match order {
                    2 => 0.954_499_736,
                    3 => 0.997_300_204,
                    4 => 0.999_936_658,
                    _ => 1.0,
                };
                let order = f64::from(order);
                let distance = order * (2.0 * part - 1.0);
                2.0 * order / (TAU.sqrt() * share) * (-0.5 * distance * distance).exp()
            }
        }
    }
}

/// The spectrum of samples taken at the times `scale`, with its frequencies.
pub(crate) fn transform(
    scale: &[f64],
    signals: &[Vec<f64>],
    window: Window,
) -> Result<(Vec<f64>, Vec<Vec<Complex64>>), String> {
    let Sampling { count, frequencies, weights, .. } = Sampling::new(scale, window)?;
    let spectra = signals
        .iter()
        .map(|signal| {
            let weighted =
                signal.iter().zip(&weights).map(|(value, weight)| (value * weight).into());
            amplitudes(padded(weighted), count)
        })
        .collect();
    Ok((frequencies, spectra))
}

/// The spectrum at any frequencies, by the sum that defines it: `spec` of ngspice. The first sample
/// stands for the time before it and does not count.
pub(crate) fn transform_at(
    frequencies: &[f64],
    scale: &[f64],
    signals: &[Vec<f64>],
    window: Window,
) -> Result<Vec<Vec<Complex64>>, String> {
    let (Some(&first), Some(&last)) = (scale.first(), scale.last()) else {
        return Err("a spectrum needs at least two points".to_owned());
    };
    let span = last - first;
    if !(span > 0.0 && span.is_finite()) {
        return Err("a spectrum needs a time scale that grows".to_owned());
    }
    let count = (scale.len() - 1) as f64;
    let weights: Vec<f64> =
        scale[1..].iter().map(|time| window.weight((last - time) / span)).collect();
    let part = |frequency: f64, signal: &[f64]| -> Complex64 {
        let samples = signal[1..].iter().zip(&weights).zip(&scale[1..]);
        let sum: Complex64 = samples
            .map(|((value, weight), time)| {
                Complex64::cis(TAU * frequency * (time - first)) * (value * weight)
            })
            .sum();
        // The half at the negative frequency belongs to it, except for the mean.
        sum * if frequency == 0.0 { 1.0 } else { 2.0 } / count
    };
    let spectrum = |signal: &Vec<f64>| frequencies.iter().map(|&f| part(f, signal)).collect();
    Ok(signals.iter().map(spectrum).collect())
}

/// What the times of samples say about their spectrum.
struct Sampling {
    /// The number of samples, and the time they stand for.
    count: usize,
    period: f64,
    frequencies: Vec<f64>,
    weights: Vec<f64>,
}

impl Sampling {
    fn new(scale: &[f64], window: Window) -> Result<Self, String> {
        let count = scale.len();
        if count < 2 {
            return Err("a spectrum needs at least two points".to_owned());
        }
        let (first, last) = (scale[0], scale[count - 1]);
        let span = last - first;
        // The samples stand for one step more than the distance between them.
        let period = span + last - scale[count - 2];
        if !(span > 0.0 && period.is_finite()) {
            return Err("a spectrum needs a time scale that grows".to_owned());
        }
        let weights = scale.iter().map(|t| window.weight((last - t) / period)).collect();
        let padded_count = count.next_power_of_two();
        let step = count as f64 / padded_count as f64 / period;
        let frequencies = (0..=padded_count / 2).map(|at| at as f64 * step).collect();
        Ok(Self { count, period, frequencies, weights })
    }
}

/// The frequencies, and the power density of each signal.
type Densities = (Vec<f64>, Vec<Vec<f64>>);

/// The power density over positive frequencies of samples taken at the times `scale`. Its integral
/// is the mean square of the samples, weighted by the square of the window.
pub(crate) fn densities(
    scale: &[f64],
    signals: &[Vec<f64>],
    window: Window,
) -> Result<Densities, String> {
    let Sampling { count, period, frequencies, weights } = Sampling::new(scale, window)?;
    let rate = count as f64 / period;
    let squares: f64 = weights.iter().map(|weight| weight * weight).sum();
    let density = |signal: &Vec<f64>| {
        let weighted = signal.iter().zip(&weights).map(|(value, weight)| (value * weight).into());
        let mut values = padded(weighted);
        butterflies(&mut values, -1.0);
        let last = values.len() / 2;
        let power = |(at, value): (usize, &Complex64)| {
            let sides = if at == 0 || at == last { 1.0 } else { 2.0 };
            sides * value.norm_sqr() / (rate * squares)
        };
        values[..=last].iter().enumerate().map(power).collect()
    };
    Ok((frequencies, signals.iter().map(density).collect()))
}

/// The mean over `width` neighbours, fewer towards both ends.
pub(crate) fn smoothed(values: &[f64], width: usize) -> Vec<f64> {
    let last = values.len().saturating_sub(1);
    let mean = |at: usize| {
        let reach = (width / 2).min(at).min(last - at);
        let near = &values[at - reach..=at + reach];
        near.iter().sum::<f64>() / near.len() as f64
    };
    (0..values.len()).map(mean).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complex_signals_keep_both_sides() {
        let signal: Vec<Complex64> =
            wave(13).into_iter().map(|value| value * Complex64::new(1.0, 2.0)).collect();
        let scale: Vec<f64> = (0..13).map(f64::from).collect();
        let x = Vector::new("x", Data::Complex(signal.clone()));
        let spectrum = forward(&x, &scale, Window::Rectangular);
        assert_eq!(spectrum.len(), 16);
        let back = inverse(&spectrum, 13);
        assert_eq!(back.len(), 13);
        for (a, b) in signal.iter().zip(back.data.iter()) {
            assert!((a - b).norm() < 1e-13, "{a} {b}");
        }
    }

    /// The values are those of ngspice 47.
    #[test]
    fn the_highest_frequency_has_no_partner() {
        let mut samples = vec![0.5; 16];
        samples[3] = 1.5;
        let spectrum = plain(samples);
        let expected = [(0, 0.5625), (4, 0.125), (8, 0.0625)];
        for (at, size) in expected {
            assert!((spectrum.data.extended(at).norm() - size).abs() < 1e-14, "{at}");
        }
    }

    #[test]
    fn the_density_adds_up_to_the_mean_square() {
        for count in [16, 100] {
            let scale: Vec<f64> = (0..count).map(|at| at as f64 * 1e-6).collect();
            let signal = wave(count);
            let square = signal.iter().map(|value| value * value).sum::<f64>() / count as f64;
            let (frequencies, found) = densities(&scale, &[signal], Window::Rectangular).unwrap();
            let total = found[0].iter().sum::<f64>() * frequencies[1];
            assert!((total / square - 1.0).abs() < 1e-12, "{total} {square}");
        }
        assert_eq!(smoothed(&[9.0, 0.0, 0.0, 3.0, 0.0], 3), [9.0, 3.0, 1.0, 1.0, 0.0]);
    }

    fn wave(count: usize) -> Vec<f64> {
        let at = |i: usize| i as f64 / count as f64;
        (0..count).map(|i| 0.5 + 3.0 * (TAU * 5.0 * at(i)).sin()).collect()
    }

    fn plain(signal: Vec<f64>) -> Vector {
        let scale: Vec<f64> = (0..signal.len()).map(|at| at as f64).collect();
        forward(&Vector::real(signal), &scale, Window::Rectangular)
    }

    #[test]
    fn a_sine_gives_one_line() {
        let spectrum = plain(wave(64));
        assert_eq!(spectrum.len(), 33);
        for (at, value) in spectrum.data.iter().enumerate() {
            let expected = match at {
                0 => Complex64::new(0.5, 0.0),
                5 => Complex64::new(0.0, -3.0),
                _ => Complex64::ZERO,
            };
            assert!((value - expected).norm() < 1e-13, "{value} at {at}");
        }
    }

    #[test]
    fn the_inverse_restores_the_signal() {
        for count in [2, 32, 100, 501] {
            // The slope has a part at the highest frequency.
            let slope = |(at, value): (usize, f64)| value + 0.1 * at as f64;
            let signal: Vec<f64> = wave(count).into_iter().enumerate().map(slope).collect();
            let back = inverse(&plain(signal.clone()), count).data.reals();
            assert_eq!(back.len(), count);
            for (a, b) in signal.iter().zip(back) {
                assert!((a - b).abs() < 1e-11, "{a} {b} of {count}");
            }
        }
    }

    #[test]
    fn windows_keep_the_mean_amplitude() {
        let named = ["none", "hanning", "hamming", "triangle", "blackman", "flattop"];
        let named = named.map(|name| (name, 4));
        for (name, order) in named.into_iter().chain((2..=8).map(|order| ("gaussian", order))) {
            let window = Window::named(name, order).unwrap();
            let count = 4096;
            let mean = (0..count).map(|at| window.weight(f64::from(at) / 4096.0)).sum::<f64>();
            assert!((mean / f64::from(count) - 1.0).abs() < 1e-6, "{name} {order}");
        }
        assert!(Window::named("square", 2).is_none());
        assert!((Window::Hanning.weight(0.5) - 2.0).abs() < 1e-15);
    }

    #[test]
    fn frequencies_follow_from_the_time_span() {
        let scale: Vec<f64> = (0..5).map(f64::from).collect();
        let (frequencies, _) = transform(&scale, &[vec![0.0; 5]], Window::Rectangular).unwrap();
        // Five samples of 1 s stand for 5 s, and are padded to 8.
        assert_eq!(frequencies, [0.0, 0.125, 0.25, 0.375, 0.5]);
        assert!(transform(&[1.0], &[], Window::Hanning).is_err());
        assert!(transform(&[1.0, 1.0], &[], Window::Hanning).is_err());
    }
}
