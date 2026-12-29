//! `trnoise` and `trrandom`: sources that are random over time.
//!
//! The values are drawn while the netlist is compiled, for the whole of
//! `.tran`. So they do not depend on the steps that the simulation takes.

use ohmic_base::Random;
use ohmic_device::Waveform;

use super::Parts;
use super::source::Part;
use crate::code;
use crate::elaborate::Elaborator;

/// Most values that one source may take.
const MAX_SAMPLES: f64 = 1e7;

/// What `trnoise(na ts nalpha namp rtsam rtscapt rtsemt)` asks for.
struct Noise {
    /// Deviation of the white noise.
    white: f64,
    /// Exponent and size of the noise that falls with frequency.
    exponent: f64,
    pink: f64,
    /// Height of the random telegraph signal, and its mean times off and on.
    height: f64,
    off: f64,
    on: f64,
}

impl Elaborator {
    pub(super) fn random_waveform(&mut self, parts: &Parts<'_>, part: &Part) -> Option<Waveform> {
        self.has_noise_sources = true;
        let stop = self.transient.map_or(0.0, |(_, stop)| stop);
        let mut numbers = part.numbers.clone();
        if part.keyword.text == "trnoise" && numbers.len() == 5 && numbers[4] != 0.0 {
            let message = "the jumps are left out, because their mean times are missing";
            self.scopes.warn(code::WAVEFORM_ADJUSTED, message, part.keyword.span);
            numbers.truncate(4);
        }
        // Every source has its own stream, whatever else the netlist holds.
        let changes = &self.scopes.changes;
        let run = changes.sample.map_or(changes.noise_run, |sample| sample.number);
        let mut random = Random::for_run(self.scopes.seed.of_source(&parts.name), run);
        let drawn = if part.keyword.text == "trnoise" {
            if self.scopes.changes.no_noise_over_time && numbers.len() >= 2 {
                numbers.splice(.., [0.0, 0.0]);
            }
            noise(&numbers, stop, &mut random)
        } else {
            held_values(&numbers, stop, &mut random)
        };
        match drawn {
            Ok(points) => Some(Waveform::Random { points: points.into() }),
            Err(message) => {
                self.scopes.error(code::BAD_VALUE, message, part.keyword.span);
                None
            }
        }
    }
}

/// How many intervals of `step` cover the time up to `stop`.
fn intervals(step: f64, stop: f64) -> Result<usize, String> {
    let count = (stop / step).ceil() + 1.0;
    if step > 0.0 && count <= MAX_SAMPLES {
        Ok(count as usize)
    } else {
        Err(format!("a time step of {step} s is not possible in a simulation of {stop} s"))
    }
}

fn noise(numbers: &[f64], stop: f64, random: &mut Random) -> Result<Vec<(f64, f64)>, String> {
    if numbers.len() < 2 || numbers.len() > 7 {
        return Err(format!("`trnoise` takes 2 to 7 values, not {}", numbers.len()));
    }
    let value = |index: usize| numbers.get(index).copied().unwrap_or(0.0);
    let step = value(1);
    let [white, exponent, pink] = [value(0), value(2), value(3)];
    let noise = Noise { white, exponent, pink, height: value(4), off: value(5), on: value(6) };
    if noise.pink != 0.0 && !(0.0..=2.0).contains(&noise.exponent) {
        return Err(format!("the exponent {} is not between 0 and 2", noise.exponent));
    }
    let mut points = vec![(0.0, 0.0)];
    if step != 0.0 {
        let count = intervals(step, stop)?;
        let mut values: Vec<f64> = (0..=count).map(|_| noise.white * random.gaussian()).collect();
        if noise.exponent > 0.0 && noise.pink > 0.0 {
            let pink = power_law(count + 1, noise.exponent, random);
            for (value, more) in values.iter_mut().zip(&pink) {
                *value += noise.pink * (more - pink[0]);
            }
        }
        // The operating point at time zero has no noise.
        points.extend((1..=count).map(|at| (at as f64 * step, values[at])));
    } else {
        points.push((stop, 0.0));
    }
    if noise.height > 0.0 {
        if !(noise.off > 0.0 && noise.on > 0.0) {
            return Err("the capture and emission times must be greater than zero".to_owned());
        }
        intervals(noise.off + noise.on, stop)?;
        points = add_telegraph(&points, &noise, stop, random);
    }
    Ok(points)
}

/// Adds a signal that jumps between zero and a height at random times.
fn add_telegraph(
    points: &[(f64, f64)],
    noise: &Noise,
    stop: f64,
    random: &mut Random,
) -> Vec<(f64, f64)> {
    let mut jumps = Vec::new();
    let mut time = 0.0;
    while time < stop {
        let mean = if jumps.len() % 2 == 0 { noise.off } else { noise.on };
        time += exponential(mean, random);
        jumps.push(time);
    }
    let mut jumps = jumps.into_iter().peekable();
    let (mut level, mut last) = (0.0, points[0]);
    let mut result = vec![last];
    for &(time, value) in &points[1..] {
        while let Some(jump) = jumps.next_if(|jump| *jump < time) {
            let between = last.1 + (value - last.1) * (jump - last.0) / (time - last.0);
            result.push((jump, between + level));
            level = noise.height - level;
            result.push((jump, between + level));
        }
        result.push((time, value + level));
        last = (time, value);
    }
    result
}

/// `trrandom(type ts td p1 p2)`: a new value every `ts` seconds after `td`.
fn held_values(numbers: &[f64], stop: f64, random: &mut Random) -> Result<Vec<(f64, f64)>, String> {
    if numbers.len() < 2 || numbers.len() > 5 {
        return Err(format!("`trrandom` takes 2 to 5 values, not {}", numbers.len()));
    }
    let value = |index: usize, default: f64| numbers.get(index).copied().unwrap_or(default);
    let (step, delay) = (value(1, 0.0), value(2, 0.0).max(0.0));
    let (size, offset) = (value(3, 1.0), value(4, 0.0));
    let kind = match numbers[0] {
        1.0 => uniform,
        2.0 => gaussian,
        3.0 => exponential,
        4.0 => poisson,
        kind => return Err(format!("there is no kind {kind}; the kinds are 1 to 4")),
    };
    if numbers[0] == 4.0 && !(0.0..=MAX_POISSON).contains(&size) {
        return Err(format!("the mean {size} is not between 0 and {MAX_POISSON}"));
    }
    let count = intervals(step, stop)?;
    let mut points = vec![(0.0, offset)];
    for at in 0..=count {
        let time = delay + at as f64 * step;
        let before = points[points.len() - 1].1;
        points.push((time, before));
        points.push((time, offset + kind(size, random)));
    }
    Ok(points)
}

/// Largest mean for which `exp(-mean)` is not zero.
const MAX_POISSON: f64 = 700.0;

fn uniform(size: f64, random: &mut Random) -> f64 {
    size * (2.0 * random.uniform() - 1.0)
}

fn gaussian(size: f64, random: &mut Random) -> f64 {
    size * random.gaussian()
}

fn exponential(mean: f64, random: &mut Random) -> f64 {
    -mean * (1.0 - random.uniform()).ln()
}

/// By multiplying uniform numbers (Knuth).
fn poisson(mean: f64, random: &mut Random) -> f64 {
    let limit = (-mean).exp();
    let mut product = random.uniform();
    let mut count = 0.0;
    while product > limit {
        product *= random.uniform();
        count += 1.0;
    }
    count
}

/// Noise whose power falls with the given power of the frequency: white noise
/// of deviation 1 through the filter of Kasdin ("Discrete simulation of
/// colored noise", Proceedings of the IEEE 83, 1995). The filter is applied
/// around a circle, so the noise has the same size from the start.
fn power_law(count: usize, exponent: f64, random: &mut Random) -> Vec<f64> {
    let size = count.next_power_of_two();
    let mut weight = 1.0;
    // The filter goes in the real part and the noise in the imaginary part.
    let mut both: Vec<[f64; 2]> = (0..size)
        .map(|at| {
            if at > 0 {
                weight *= (exponent / 2.0 + at as f64 - 1.0) / at as f64;
            }
            [weight, random.gaussian()]
        })
        .collect();
    transform(&mut both);
    // For two real signals x and y, the transform of x + iy holds both:
    // X = (Z + Z*) / 2 and Y = (Z - Z*) / 2i, with Z* mirrored. So the product
    // is (Z^2 - Z*^2) / 4i. The conjugate prepares the way back.
    let square = |[re, im]: [f64; 2]| [re * re - im * im, 2.0 * re * im];
    let mut product: Vec<[f64; 2]> = (0..size)
        .map(|at| {
            let [a, b] = square(both[at]);
            let [mirror_re, mirror_im] = both[(size - at) % size];
            let [c, d] = square([mirror_re, -mirror_im]);
            [(b - d) / 4.0, (a - c) / 4.0]
        })
        .collect();
    transform(&mut product);
    product.iter().take(count).map(|value| value[0] / size as f64).collect()
}

/// The discrete Fourier transform, for a power of two (Cooley and Tukey).
fn transform(data: &mut [[f64; 2]]) {
    let size = data.len();
    if size < 2 {
        return;
    }
    let shift = usize::BITS - size.trailing_zeros();
    for at in 0..size {
        let mirrored = at.reverse_bits() >> shift;
        if at < mirrored {
            data.swap(at, mirrored);
        }
    }
    let mut half = 1;
    while half < size {
        let turns: Vec<(f64, f64)> = (0..half)
            .map(|at| (-std::f64::consts::PI * at as f64 / half as f64).sin_cos())
            .collect();
        for block in data.chunks_exact_mut(2 * half) {
            let (low, high) = block.split_at_mut(half);
            for ((a, b), (sin, cos)) in low.iter_mut().zip(high).zip(&turns) {
                let turned = [b[0] * cos - b[1] * sin, b[0] * sin + b[1] * cos];
                *b = [a[0] - turned[0], a[1] - turned[1]];
                *a = [a[0] + turned[0], a[1] + turned[1]];
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deviation(points: &[(f64, f64)]) -> f64 {
        let count = points.len() as f64;
        let mean = points.iter().map(|point| point.1).sum::<f64>() / count;
        (points.iter().map(|point| (point.1 - mean).powi(2)).sum::<f64>() / count).sqrt()
    }

    #[test]
    fn colored_noise_is_the_noise_through_the_filter() {
        // The same numbers through the filter, one by one around the circle.
        let mut random = Random::new(3);
        let drawn: Vec<f64> = (0..16).map(|_| random.gaussian()).collect();
        let mut filter = vec![1.0];
        for at in 1..16 {
            filter.push(filter[at - 1] * (0.6 + at as f64 - 1.0) / at as f64);
        }
        let found = power_law(16, 1.2, &mut Random::new(3));
        for (at, found) in found.iter().enumerate() {
            let expected: f64 =
                (0..16).map(|back| filter[back] * drawn[(16 + at - back) % 16]).sum();
            assert!((found - expected).abs() < 1e-12, "{at}: {found} is not {expected}");
        }
    }

    #[test]
    fn white_noise_has_its_deviation_and_starts_from_zero() {
        let points = noise(&[0.5, 1e-3], 100.0, &mut Random::new(1)).unwrap();
        assert_eq!(points[0], (0.0, 0.0));
        assert!((deviation(&points) - 0.5).abs() < 0.006);
    }

    #[test]
    fn telegraph_noise_is_on_for_its_share_of_the_time() {
        let points = noise(&[0.0, 0.0, 0.0, 0.0, 2.0, 1.0, 3.0], 1e5, &mut Random::new(1)).unwrap();
        assert!(points.iter().all(|point| point.1 == 0.0 || point.1 == 2.0));
        assert!(points.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        let on: f64 = points
            .windows(2)
            .filter(|pair| pair[0].1 > 0.0 && pair[1].1 > 0.0)
            .map(|pair| pair[1].0 - pair[0].0)
            .sum();
        assert!((on / 1e5 - 0.75).abs() < 0.01, "{on}");
    }

    #[test]
    fn held_values_have_the_right_mean_and_deviation() {
        for (kind, mean, spread) in [
            (1.0, 5.0, 2.0 / 3_f64.sqrt()),
            (2.0, 5.0, 2.0),
            (3.0, 7.0, 2.0),
            (4.0, 7.0, 2_f64.sqrt()),
        ] {
            let points =
                held_values(&[kind, 1.0, 0.0, 2.0, 5.0], 1e5, &mut Random::new(1)).unwrap();
            let found = points.iter().map(|point| point.1).sum::<f64>() / points.len() as f64;
            assert!((found - mean).abs() < 0.03, "{kind}: {found}");
            assert!((deviation(&points) - spread).abs() < 0.03, "{kind}");
        }
    }

    #[test]
    fn impossible_noise_is_refused() {
        let random = &mut Random::new(1);
        for numbers in [&[1.0][..], &[1.0, -1.0], &[1.0, 1e-12], &[0.0, 1.0, 3.0, 1.0]] {
            assert!(noise(numbers, 1.0, random).is_err(), "{numbers:?}");
        }
        for numbers in [&[5.0, 1.0][..], &[1.0, 0.0], &[4.0, 1.0, 0.0, 1e6]] {
            assert!(held_values(numbers, 1.0, random).is_err(), "{numbers:?}");
        }
    }
}
