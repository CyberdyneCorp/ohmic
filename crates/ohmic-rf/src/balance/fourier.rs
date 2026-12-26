//! The discrete Fourier transform of many signals at once.
//!
//! The recursion of Cooley and Tukey (Math. Comp. 19, 1965) splits a length into
//! its prime factors, so any length works and those with small factors are fast.

use std::f64::consts::TAU;

/// Complex signals that are transformed side by side.
pub(super) const LANES: usize = 4;

/// One value of each signal.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lanes {
    pub(super) re: [f64; LANES],
    pub(super) im: [f64; LANES],
}

impl Lanes {
    pub(super) const ZERO: Self = Self { re: [0.0; LANES], im: [0.0; LANES] };

    fn plus(&self, other: &Self) -> Self {
        let mut sum = *self;
        for lane in 0..LANES {
            sum.re[lane] += other.re[lane];
            sum.im[lane] += other.im[lane];
        }
        sum
    }

    fn minus(&self, other: &Self) -> Self {
        let mut difference = *self;
        for lane in 0..LANES {
            difference.re[lane] -= other.re[lane];
            difference.im[lane] -= other.im[lane];
        }
        difference
    }

    fn times(&self, (cos, sin): (f64, f64)) -> Self {
        let mut product = Self::ZERO;
        for lane in 0..LANES {
            product.re[lane] = self.re[lane] * cos - self.im[lane] * sin;
            product.im[lane] = self.re[lane] * sin + self.im[lane] * cos;
        }
        product
    }

    /// The product with `-j`.
    fn turned_back(&self) -> Self {
        let mut turned = Self { re: self.im, im: self.re };
        turned.im.iter_mut().for_each(|value| *value = -*value);
        turned
    }
}

/// `sum of x(i) e^(-j 2 pi i k / size)` for one length.
#[derive(Clone, Debug)]
pub(super) struct Fourier {
    factors: Vec<usize>,
    /// Real and imaginary part of `e^(-j 2 pi i / size)`.
    turns: Vec<(f64, f64)>,
}

impl Fourier {
    pub(super) fn new(size: usize) -> Self {
        let turn = |k: usize| {
            let (sin, cos) = (-TAU * k as f64 / size as f64).sin_cos();
            (cos, sin)
        };
        Self { factors: factors(size), turns: (0..size).map(turn).collect() }
    }

    /// Transforms `input` into `output`, both as long as the size.
    pub(super) fn forward(&self, input: &[Lanes], output: &mut [Lanes]) {
        self.split(input, 1, &self.factors, output);
    }

    /// Transforms every `stride`-th value of the input.
    fn split(&self, input: &[Lanes], stride: usize, factors: &[usize], output: &mut [Lanes]) {
        let Some((&radix, rest)) = factors.split_first() else {
            output[0] = input[0];
            return;
        };
        let part = output.len() / radix;
        for (k, output) in output.chunks_exact_mut(part).enumerate() {
            self.split(&input[k * stride..], stride * radix, rest, output);
        }
        match radix {
            2 => self.join_two(stride, output),
            4 => self.join_four(stride, output),
            _ => self.join(radix, stride, output),
        }
    }

    fn turn(&self, step: usize) -> (f64, f64) {
        self.turns[step % self.turns.len()]
    }

    fn join_two(&self, stride: usize, output: &mut [Lanes]) {
        let (even, odd) = output.split_at_mut(output.len() / 2);
        for (k, (even, odd)) in even.iter_mut().zip(odd).enumerate() {
            let (a, b) = (*even, odd.times(self.turn(k * stride)));
            *even = a.plus(&b);
            *odd = a.minus(&b);
        }
    }

    fn join_four(&self, stride: usize, output: &mut [Lanes]) {
        let part = output.len() / 4;
        for k in 0..part {
            let value =
                |quarter: usize| output[quarter * part + k].times(self.turn(quarter * k * stride));
            let [a, b, c, d] = [output[k], value(1), value(2), value(3)];
            let (sum, difference) = (a.plus(&c), a.minus(&c));
            let (other, turned) = (b.plus(&d), b.minus(&d).turned_back());
            output[k] = sum.plus(&other);
            output[part + k] = difference.plus(&turned);
            output[2 * part + k] = sum.minus(&other);
            output[3 * part + k] = difference.minus(&turned);
        }
    }

    fn join(&self, radix: usize, stride: usize, output: &mut [Lanes]) {
        let part = output.len() / radix;
        let mut values = vec![Lanes::ZERO; radix];
        for k in 0..part {
            for (r, value) in values.iter_mut().enumerate() {
                *value = output[r * part + k];
            }
            for to in 0..radix {
                let step = (k + to * part) * stride;
                let terms = values.iter().enumerate();
                output[to * part + k] = terms.fold(Lanes::ZERO, |sum, (r, value)| {
                    sum.plus(&value.times(self.turn(r * step)))
                });
            }
        }
    }
}

/// The factors of a length, fours before other primes.
fn factors(mut size: usize) -> Vec<usize> {
    let mut factors = Vec::new();
    while size.is_multiple_of(4) {
        factors.push(4);
        size /= 4;
    }
    let mut factor = 2;
    while size > 1 {
        if factor * factor > size {
            factor = size;
        }
        while size.is_multiple_of(factor) {
            factors.push(factor);
            size /= factor;
        }
        factor += 1;
    }
    factors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_length_agrees_with_the_definition() {
        for size in [1, 2, 3, 4, 5, 6, 7, 8, 12, 15, 16, 32, 49, 60, 64, 97, 128] {
            let value = |i: usize, lane: usize| {
                let angle = (i * i * (lane + 1)) as f64;
                (angle.sin(), (0.3 * angle).cos())
            };
            let input: Vec<Lanes> = (0..size)
                .map(|i| Lanes {
                    re: std::array::from_fn(|lane| value(i, lane).0),
                    im: std::array::from_fn(|lane| value(i, lane).1),
                })
                .collect();
            let mut output = vec![Lanes::ZERO; size];
            Fourier::new(size).forward(&input, &mut output);
            for (k, found) in output.iter().enumerate() {
                for lane in 0..LANES {
                    let (mut re, mut im) = (0.0, 0.0);
                    for i in 0..size {
                        let (sin, cos) = (-TAU * (i * k % size) as f64 / size as f64).sin_cos();
                        let (a, b) = value(i, lane);
                        re += a * cos - b * sin;
                        im += a * sin + b * cos;
                    }
                    let error = (found.re[lane] - re).abs().max((found.im[lane] - im).abs());
                    assert!(error < 1e-12 * size as f64, "{size}, {k}: {error:e}");
                }
            }
        }
    }
}
