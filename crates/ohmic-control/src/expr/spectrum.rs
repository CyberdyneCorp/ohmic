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
    for (at, value) in values.iter_mut().enumerate() {
        *value *= if at == 0 { 1.0 } else { 2.0 } / scale;
    }
    values
}

/// `fft(x)`: amplitudes, with a window over the samples at the places `scale`.
/// Of complex data the real parts count. Unlike [`transform`] the window ends
/// at the last sample, as in ngspice.
pub(super) fn forward(x: &Vector, scale: &[f64], window: Window) -> Vector {
    let last = scale.last().copied().unwrap_or(0.0);
    let span = last - scale.first().copied().unwrap_or(0.0);
    let part = |at: f64| if span > 0.0 { (last - at) / span } else { 0.0 };
    let weighted =
        x.data.iter().zip(scale).map(|(value, &at)| (value.re * window.weight(part(at))).into());
    x.with(Data::Complex(amplitudes(padded(weighted), x.len())))
}

/// `ifft(x)`: the signal whose amplitudes [`forward`] gives. `samples` is the
/// length that the signal had if [`forward`] had to pad it. Any other number
/// stands for a signal that was not padded.
pub(super) fn inverse(x: &Vector, samples: usize) -> Vector {
    let half = (x.len().max(2) - 1).next_power_of_two();
    let count = 2 * half;
    let mut values = vec![Complex64::ZERO; count];
    for (at, value) in x.data.iter().enumerate() {
        if at == 0 {
            values[at] = value;
        } else if at == half {
            // This one is its own partner, and `forward` doubles it too.
            values[at] = value / 2.0;
        } else {
            values[at] = value / 2.0;
            values[count - at] = value.conj() / 2.0;
        }
    }
    butterflies(&mut values, 1.0);
    let fits = samples > 1 && samples.next_power_of_two() == count;
    let samples = if fits { samples } else { count };
    values.truncate(samples);
    let share = samples as f64 / count as f64;
    x.with(Data::Real(values.into_iter().map(|value| value.re * share).collect()))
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
}

impl Window {
    /// The window with the name that `set specwindow` takes.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "none" | "rectangular" => Self::Rectangular,
            "hanning" | "cosine" => Self::Hanning,
            "hamming" => Self::Hamming,
            "triangle" | "bartlet" | "bartlett" => Self::Triangle,
            "blackman" => Self::Blackman,
            "flattop" => Self::FlatTop,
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
        }
    }
}

/// The spectrum of samples taken at the times `scale`, with its frequencies.
pub(crate) fn transform(
    scale: &[f64],
    signals: &[Vec<f64>],
    window: Window,
) -> Result<(Vec<f64>, Vec<Vec<Complex64>>), String> {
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
    let weights: Vec<f64> = scale.iter().map(|t| window.weight((last - t) / period)).collect();
    let padded_count = count.next_power_of_two();
    let step = count as f64 / padded_count as f64 / period;
    let frequencies = (0..=padded_count / 2).map(|at| at as f64 * step).collect();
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

#[cfg(test)]
mod tests {
    use super::*;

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
        for name in ["none", "hanning", "hamming", "triangle", "blackman", "flattop"] {
            let window = Window::named(name).unwrap();
            let count = 4096;
            let mean = (0..count).map(|at| window.weight(f64::from(at) / 4096.0)).sum::<f64>();
            assert!((mean / f64::from(count) - 1.0).abs() < 1e-6, "{name}");
        }
        assert!(Window::named("square").is_none());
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
