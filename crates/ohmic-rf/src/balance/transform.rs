//! The way between the amplitudes of all signals and their values over time.

use num_complex::Complex64;
use rayon::prelude::*;

use super::fourier::{Fourier, LANES, Lanes};
use crate::spectrum::{Grid, Product};

/// Signals that share a transform, two real ones in each complex one.
const TOGETHER: usize = 2 * LANES;
/// Values above which several threads help.
const WORTH_SHARING: usize = 1 << 15;

/// Transforms signals between the times and the products of a [`Grid`].
///
/// A signal is a run of real numbers: its values at every time, or its
/// *components*, which are the constant part, then the real and the imaginary
/// part of every other product. Phases count from the start of the grid.
#[derive(Clone, Debug)]
pub(super) struct Transform {
    counts: [usize; 2],
    plans: [Fourier; 2],
    /// The places of every product and of its negative in the transform.
    places: Vec<[usize; 2]>,
}

impl Transform {
    pub(super) fn new(grid: &Grid) -> Self {
        let counts = grid.counts();
        let mut transform = Self { counts, plans: counts.map(Fourier::new), places: Vec::new() };
        let places = |&[a, b]: &Product| [transform.place([a, b]), transform.place([-a, -b])];
        transform.places = grid.products().iter().map(places).collect();
        transform
    }

    /// How many times there are.
    pub(super) const fn times(&self) -> usize {
        self.counts[0] * self.counts[1]
    }

    /// How many real numbers hold the amplitudes of a signal.
    pub(super) const fn components(&self) -> usize {
        2 * self.places.len() - 1
    }

    /// Where [`Self::coefficients`] puts a product, kept or not.
    pub(super) fn place(&self, product: Product) -> usize {
        let [first, second] = [0, 1].map(|tone| {
            let count = self.counts[tone] as i64;
            i64::from(product[tone]).rem_euclid(count) as usize
        });
        first + self.counts[0] * second
    }

    /// Turns the components of signals into their values.
    pub(super) fn synthesise(&self, components: &[f64], values: &mut [f64]) {
        let sizes = (TOGETHER * self.components(), TOGETHER * self.times());
        let work = |(components, values): (&[f64], &mut [f64])| {
            let mut buffer = Buffer::new(self);
            self.gather_components(components, &mut buffer.from);
            buffer.transform(self);
            let signals = values.chunks_exact_mut(self.times());
            for (signal, values) in signals.enumerate() {
                let lane = signal / 2;
                let pairs = values.iter_mut().zip(&buffer.to);
                if signal % 2 == 0 {
                    pairs.for_each(|(value, lanes)| *value = lanes.re[lane]);
                } else {
                    pairs.for_each(|(value, lanes)| *value = lanes.im[lane]);
                }
            }
        };
        if values.len() < WORTH_SHARING {
            components.chunks(sizes.0).zip(values.chunks_mut(sizes.1)).for_each(work);
        } else {
            components.par_chunks(sizes.0).zip(values.par_chunks_mut(sizes.1)).for_each(work);
        }
    }

    /// Lays out the two-sided spectrum of `a + j b` for every pair of signals,
    /// mirrored, because the transform turns backwards.
    fn gather_components(&self, components: &[f64], to: &mut [Lanes]) {
        for (signal, components) in components.chunks_exact(self.components()).enumerate() {
            let lane = signal / 2;
            // The second signal of a pair is multiplied by `j`.
            let mut add = |place: usize, re: f64, im: f64| {
                let (re, im) = if signal % 2 == 0 { (re, im) } else { (-im, re) };
                to[place].re[lane] += re;
                to[place].im[lane] += im;
            };
            add(self.places[0][0], components[0], 0.0);
            let amplitudes = components[1..].as_chunks::<2>().0;
            for (&[plus, minus], &[re, im]) in self.places[1..].iter().zip(amplitudes) {
                add(plus, 0.5 * re, -0.5 * im);
                add(minus, 0.5 * re, 0.5 * im);
            }
        }
    }

    /// Turns the values of signals into their components.
    pub(super) fn analyse(&self, values: &[f64], components: &mut [f64]) {
        let sizes = (TOGETHER * self.times(), TOGETHER * self.components());
        let work = |(values, components): (&[f64], &mut [f64])| {
            let mut buffer = Buffer::new(self);
            self.gather_values(values, &mut buffer.from);
            buffer.transform(self);
            let signals = components.chunks_exact_mut(self.components());
            for (signal, components) in signals.enumerate() {
                components[0] = buffer.coefficient(signal, self.places[0]).re;
                let amplitudes = components[1..].as_chunks_mut::<2>().0;
                for (&places, amplitude) in self.places[1..].iter().zip(amplitudes) {
                    let value = 2.0 * buffer.coefficient(signal, places);
                    *amplitude = [value.re, value.im];
                }
            }
        };
        if values.len() < WORTH_SHARING {
            values.chunks(sizes.0).zip(components.chunks_mut(sizes.1)).for_each(work);
        } else {
            values.par_chunks(sizes.0).zip(components.par_chunks_mut(sizes.1)).for_each(work);
        }
    }

    /// The coefficients of the two-sided series of every signal, for as many
    /// products as there are times. [`Self::place`] finds them.
    pub(super) fn coefficients(&self, values: &[f64]) -> Vec<Complex64> {
        let mut coefficients = vec![Complex64::ZERO; values.len()];
        let work = |(values, coefficients): (&[f64], &mut [Complex64])| {
            let mut buffer = Buffer::new(self);
            self.gather_values(values, &mut buffer.from);
            buffer.transform(self);
            for (signal, row) in coefficients.chunks_exact_mut(self.times()).enumerate() {
                for (place, value) in row.iter_mut().enumerate() {
                    *value = buffer.coefficient(signal, [place, self.opposite(place)]);
                }
            }
        };
        let size = TOGETHER * self.times();
        values.par_chunks(size).zip(coefficients.par_chunks_mut(size)).for_each(work);
        coefficients
    }

    /// The place of the negative of the product at `place`.
    const fn opposite(&self, place: usize) -> usize {
        let [first, second] = self.counts;
        let (a, b) = (place % first, place / first);
        (first - a) % first + first * ((second - b) % second)
    }

    fn gather_values(&self, values: &[f64], to: &mut [Lanes]) {
        let scale = 1.0 / self.times() as f64;
        for (signal, values) in values.chunks_exact(self.times()).enumerate() {
            let lane = signal / 2;
            let pairs = to.iter_mut().zip(values);
            if signal % 2 == 0 {
                pairs.for_each(|(lanes, value)| lanes.re[lane] = scale * value);
            } else {
                pairs.for_each(|(lanes, value)| lanes.im[lane] = scale * value);
            }
        }
    }
}

/// Storage for one transform.
struct Buffer {
    from: Vec<Lanes>,
    to: Vec<Lanes>,
}

impl Buffer {
    fn new(transform: &Transform) -> Self {
        let empty = vec![Lanes::ZERO; transform.times()];
        Self { from: empty.clone(), to: empty }
    }

    /// Transforms over both tones.
    fn transform(&mut self, transform: &Transform) {
        let [first, second] = transform.counts;
        let [along, across] = &transform.plans;
        for (from, to) in self.from.chunks_exact(first).zip(self.to.chunks_exact_mut(first)) {
            along.forward(from, to);
        }
        if second == 1 {
            return;
        }
        let mut line = vec![Lanes::ZERO; second];
        let mut turned = line.clone();
        for column in 0..first {
            for (row, value) in line.iter_mut().enumerate() {
                *value = self.to[row * first + column];
            }
            across.forward(&line, &mut turned);
            for (row, value) in turned.iter().enumerate() {
                self.to[row * first + column] = *value;
            }
        }
    }

    /// The coefficient of one real signal, separated from the other of its pair.
    fn coefficient(&self, signal: usize, [plus, minus]: [usize; 2]) -> Complex64 {
        let lane = signal / 2;
        let value = |place: usize| {
            let lanes = &self.to[place];
            Complex64::new(lanes.re[lane], lanes.im[lane])
        };
        let (plus, minus) = (value(plus), value(minus).conj());
        if signal.is_multiple_of(2) {
            0.5 * (plus + minus)
        } else {
            let twice = plus - minus;
            Complex64::new(0.5 * twice.im, -0.5 * twice.re)
        }
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::Tone;

    use super::*;

    fn tone(frequency: f64, harmonics: u32) -> Tone {
        Tone { frequency, harmonics }
    }

    /// Both ways agree with the plain sums of [`Grid`], for one tone and two and
    /// for numbers of signals that do not fill the last transform.
    #[test]
    fn transforms_agree_with_the_grid() {
        let tones = [tone(1e6, 5), tone(1.37e6, 2)];
        for (tones, points, signals) in [(&tones[..1], None, 1), (&tones[..1], Some(13), 11)]
            .into_iter()
            .chain([(&tones[..], None, 8), (&tones[..], Some(15), 19)])
        {
            let grid = Grid::new(tones, 5, points, 0.0).unwrap();
            let transform = Transform::new(&grid);
            let size = transform.components();
            let components: Vec<f64> =
                (0..signals * size).map(|k| ((k * k) as f64).sin()).collect();
            let mut values = vec![0.0; signals * grid.len()];
            transform.synthesise(&components, &mut values);
            let coefficients = transform.coefficients(&values);
            let mut back = vec![0.0; components.len()];
            transform.analyse(&values, &mut back);
            for signal in 0..signals {
                let range = signal * size..(signal + 1) * size;
                let own = &components[range.clone()];
                let mut amplitudes = vec![Complex64::new(own[0], 0.0)];
                let pairs = own[1..].as_chunks::<2>().0;
                amplitudes.extend(pairs.iter().map(|&[re, im]| Complex64::new(re, im)));
                let expected = grid.synthesise(&amplitudes);
                let found = &values[signal * grid.len()..][..grid.len()];
                let near =
                    |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12);
                assert!(near(found, &expected), "{found:?} {expected:?}");
                assert!(near(&back[range], own));
                let row = &coefficients[signal * grid.len()..][..grid.len()];
                for product in [[0, 0], [1, 0], [-3, 0], [7, 0], [2, 1], [-2, 2], [1, -5]] {
                    let expected = grid.coefficient(product, |at| found[at]);
                    let error = (row[transform.place(product)] - expected).norm();
                    assert!(error < 1e-12, "{product:?}: {error:e}");
                }
            }
        }
    }
}
