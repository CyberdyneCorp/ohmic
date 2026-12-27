//! A line with several conductors at one frequency, as what it does to waves.
//!
//! A wave `a = (u + b) / 2` that enters an end leaves as `(u - b) / 2` there and
//! at the other end, for the voltages `u` and currents `b` of the
//! [modes](super::modes) and a reference resistance. For equal waves at both ends,
//! and for opposite ones, a line acts like one end of half a line that is open
//! or shorted. These two matrices stay below 1 at every frequency. Those of a
//! line follow from those of its half, so that doubling a very short piece gives
//! the exact solution with nothing but products and quotients.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult};

use super::growth::{self, Relaxation};
use super::matrix::{Matrix, larger};
use super::modes::{Modes, Relaxations, Totals};

type Complex = Matrix<Complex64>;

/// `tanh(x) / x` as a series in `x^2`.
const TANH: [f64; 6] =
    [1.0, -1.0 / 3.0, 2.0 / 15.0, -17.0 / 315.0, 62.0 / 2835.0, -1382.0 / 155_925.0];
/// The largest `x^2` in this series.
const SHORT: f64 = 1e-3;
/// Frequencies for [`errors`]: this many in every decade, from this multiple of
/// the reciprocal of the duration.
const PER_DECADE: f64 = 13.0;
const LOWEST: f64 = 1e-2;
const COUNT: u32 = 80;
/// The same below these, for lines that losses make slow.
const PER_DECADE_SLOW: f64 = 4.0;
const COUNT_SLOW: u32 = 60;

/// Reflections of opposite waves and of equal ones.
#[derive(Clone, Debug)]
pub(super) struct Scattering {
    pub(super) odd: Complex,
    pub(super) even: Complex,
}

/// `(z a + b)^-1 (b - z a)` for an end with `a u = b i` and the reference `z`.
fn reflection(a: &Complex, b: &Complex, reference: f64) -> Complex {
    let a = a.scaled(reference);
    a.plus(1.0, b).solve(&b.plus(-1.0, &a))
}

/// The impedance and the admittance of all losses that grow with the frequency, where
/// they are not zero.
fn growing(
    [skin, leak]: [&Matrix<f64>; 2],
    cutoff: f64,
    relaxations: &Relaxations,
    omega: f64,
) -> [Option<Complex>; 2] {
    let s = Complex64::new(0.0, omega);
    let times = |matrix: &Matrix<f64>, factor: fn(Complex64, f64) -> Complex64| {
        (omega != 0.0 && !matrix.is_zero()).then(|| {
            let factor = factor(s, cutoff);
            Complex::new(matrix.size(), |i, j| factor * matrix.at(i, j))
        })
    };
    let [skin, leak] = [times(skin, |s, _| growth::skin(s)), times(leak, growth::polarization)];
    let with = |first: Option<Complex>, terms: &[Relaxation<Matrix<f64>>]| {
        let terms = if omega == 0.0 { &[] } else { terms };
        terms.iter().fold(first, |sum, term| {
            let share = s / (s + term.rate);
            Some(Complex::new(term.size.size(), |i, j| {
                let others = sum.as_ref().map_or(Complex64::ZERO, |sum| sum.at(i, j));
                others + share * term.size.at(i, j)
            }))
        })
    };
    [with(skin, &relaxations[0]), with(leak, &relaxations[1])]
}

impl Scattering {
    /// Two of these in a row.
    fn doubled(&self) -> Self {
        let one = Complex::identity(self.odd.size());
        let back = self.even.plus(1.0, &self.odd).scaled(0.5);
        let through = self.even.plus(-1.0, &self.odd).scaled(0.5);
        let bounces = one.plus(-1.0, &back.times(&back)).solve(&through);
        let passed = through.times(&bounces);
        let returned = back.plus(1.0, &through.times(&back.times(&bounces)));
        Self { odd: returned.plus(-1.0, &passed), even: returned.plus(1.0, &passed) }
    }

    /// `Z` and `Y` of the whole line.
    fn telegraph(seen: &Totals, omega: f64) -> [Complex; 2] {
        let series = Complex::joined(&seen.resistance, omega, &seen.inductance);
        let shunt = Complex::joined(&seen.conductance, omega, &seen.capacitance);
        let [skin, leak] = growing([&seen.skin, &seen.leak], seen.cutoff, &seen.relaxations, omega);
        [(series, skin), (shunt, leak)].map(|(constant, growing)| match growing {
            Some(growing) => constant.plus(1.0, &growing),
            None => constant,
        })
    }

    /// The whole line. `seen` has its totals for the modes, and `reference` is in
    /// ohms.
    pub(super) fn of_line(seen: &Totals, omega: f64, reference: f64) -> Self {
        let [series, shunt] = Self::telegraph(seen, omega);
        let square = series.times(&shunt);
        let zero = Complex::new(square.size(), |_, _| Complex64::ZERO);
        let largest = square.distance(&zero) * square.size() as f64;
        // Half of the short piece has this share of the length.
        let (mut length, mut doublings) = (0.5, 0);
        while largest.is_finite() && largest * length * length > SHORT {
            length /= 2.0;
            doublings += 1;
        }
        let square = square.scaled(length * length);
        let one = Complex::identity(square.size());
        let tanh = TANH
            .iter()
            .rev()
            .fold(zero, |sum, &factor| one.scaled(factor).plus(1.0, &square.times(&sum)));
        let shorted = tanh.times(&series).scaled(length);
        let open = shunt.times(&tanh).scaled(length);
        let piece = Self {
            odd: reflection(&one, &shorted, reference),
            even: reflection(&open, &one, reference),
        };
        (0..doublings).fold(piece, |piece, _| piece.doubled())
    }

    /// One of `sections` equal sections with lumps at both ends.
    fn of_section(modes: &Modes, sections: f64, omega: f64, reference: f64) -> Self {
        let rows = modes.laws.iter().map(|law| law.shortened(sections).rows(omega));
        let (odd, even): (Vec<_>, Vec<_>) = rows.map(|[odd, even]| (odd, even)).unzip();
        let share = 0.5 / sections;
        let half = |matrix: &Matrix<f64>, growing: Option<Complex>| {
            let half = Complex::new(matrix.size(), |i, j| (share * matrix.at(i, j)).into());
            growing.map_or_else(|| half.clone(), |growing| half.plus(share, &growing))
        };
        let [skin, leak] =
            growing([&modes.skin, &modes.leak], modes.cutoff, &modes.relaxations, omega);
        let (series, shunt) = (half(&modes.series, skin), half(&modes.shunt, leak));
        // `rows` hold `a u + b i = 0` with the factors of the first end.
        let end = |rows: &[[Complex64; 4]]| {
            let a = Complex::diagonal(&rows.iter().map(|row| row[0]).collect::<Vec<_>>());
            let b = Complex::diagonal(&rows.iter().map(|row| -row[2]).collect::<Vec<_>>());
            let b = b.plus(1.0, &a.times(&series));
            let a = a.plus(1.0, &b.times(&shunt));
            reflection(&a, &b, reference)
        };
        Self { odd: end(&odd), even: end(&even) }
    }

    fn distance(&self, other: &Self) -> f64 {
        larger(self.odd.distance(&other.odd), self.even.distance(&other.even))
    }
}

/// Where [`errors`] looks: angular frequencies from zero on.
pub(super) fn frequencies(line: &Totals) -> Vec<f64> {
    let turn = |index: u32, per_decade: f64| 10.0_f64.powf(f64::from(index) / per_decade);
    let first = LOWEST / line.duration();
    // Strong losses make a line slow, and what it does at rest counts as well.
    let slow = (0..COUNT_SLOW).map(|index| LOWEST / line.slowest() * turn(index, PER_DECADE_SLOW));
    let slow = slow.take_while(|&omega| omega < first);
    let usual = (0..COUNT).map(|index| first * turn(index, PER_DECADE));
    std::iter::once(0.0).chain(slow).chain(usual).collect()
}

/// The size of the characteristic impedance of the modes. Waves say little about
/// a line whose impedance is far from their reference.
fn impedance(line: &Totals, omega: f64) -> f64 {
    let size = |loss: f64, storage: &Matrix<f64>| loss.hypot(omega * storage.trace());
    let frequency = omega / TAU;
    let [more_resistance, more_conductance] = line.relaxations.each_ref().map(|terms| {
        let real = |rate: f64| 1.0 / (1.0 + (rate / omega).powi(2));
        terms.iter().map(|term| real(term.rate) * term.size.trace()).sum::<f64>()
    });
    let resistance =
        line.resistance.trace() + frequency.sqrt() * line.skin.trace() + more_resistance;
    let conductance = line.conductance.trace() + frequency * line.leak.trace() + more_conductance;
    let series = size(resistance, &line.inductance);
    let impedance = (series / size(conductance, &line.capacitance)).sqrt();
    // At rest a line may have losses of one kind only, or none.
    if impedance.is_normal() { impedance } else { 1.0 }
}

/// How much the waves of two lines differ at one frequency, as a share of a step.
pub(super) fn difference(line: &Totals, other: &Totals, omega: f64) -> f64 {
    let reference = impedance(other, omega);
    let waves = [line, other].map(|line| Scattering::of_line(line, omega, reference));
    waves[0].distance(&waves[1]) / (omega * other.duration()).max(1.0)
}

/// The errors of 1, 2, 4 and so on sections. They are the largest difference of
/// a wave at any frequency, divided by the frequency beyond the reciprocal of the
/// duration of the line, as in the spectrum of a step. An error that cannot be
/// computed is infinite.
pub(super) fn errors(
    totals: &Totals,
    modes: &Modes,
    doublings: u32,
    cancel: &CancelToken,
) -> SimResult<Vec<f64>> {
    let seen = totals.seen_by(modes);
    let duration = seen.duration();
    let mut errors = vec![0.0_f64; doublings as usize + 1];
    for omega in frequencies(&seen) {
        cancel.check()?;
        let reference = impedance(&seen, omega);
        let exact = Scattering::of_line(&seen, omega, reference);
        for (power, error) in (0..).zip(errors.iter_mut()) {
            let section = Scattering::of_section(modes, f64::from(1 << power), omega, reference);
            let whole = (0..power).fold(section, |section, _| section.doubled());
            let found = whole.distance(&exact) / (omega * duration).max(1.0);
            *error = if found.is_finite() { error.max(found) } else { f64::INFINITY };
        }
    }
    Ok(errors)
}

#[cfg(test)]
mod tests {
    use super::super::growth::Growth;
    use super::super::law::Telegraph;
    use super::*;

    fn symmetric(first: f64, beside: f64) -> Matrix<f64> {
        Matrix::new(2, |i, j| if i == j { first } else { beside })
    }

    /// Two equal conductors are an even and an odd line, whose reflections are
    /// those of [`Telegraph`].
    #[test]
    fn equal_conductors_have_two_modes() {
        let pair = |r: [f64; 2], l: [f64; 2], g: [f64; 2], c: [f64; 2]| Totals {
            resistance: symmetric(r[0], r[1]),
            inductance: symmetric(l[0], l[1]),
            conductance: symmetric(g[0], g[1]),
            capacitance: symmetric(c[0], c[1]),
            skin: symmetric(0.3, 0.1),
            leak: symmetric(0.2, -0.05),
            cutoff: 0.7,
            relaxations: Relaxations::default(),
        };
        let totals = pair([0.6, 0.1], [2.0, 0.7], [0.1, -0.02], [0.9, -0.2]);
        for omega in [1e-3, 0.4, 3.0, 57.0] {
            let Scattering { odd, even } = Scattering::of_line(&totals, omega, 1.0);
            for sign in [1.0, -1.0] {
                // The sum and the difference of two rows.
                let mode = Telegraph {
                    resistance: 0.6 + sign * 0.1,
                    inductance: 2.0 + sign * 0.7,
                    conductance: 0.1 - sign * 0.02,
                    capacitance: 0.9 - sign * 0.2,
                    growth: Growth::new(0.3 + sign * 0.1, 0.2 - sign * 0.05, 0.7),
                };
                for (matrix, row) in [&odd, &even].into_iter().zip(mode.rows(omega)) {
                    let found = matrix.at(0, 0) + sign * matrix.at(0, 1);
                    let (a, b) = (row[0], -row[2]);
                    assert!((found - (b - a) / (a + b)).norm() < 1e-11, "{found} at {omega}");
                }
            }
        }
    }
}
