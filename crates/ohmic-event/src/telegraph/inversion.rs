//! What a line with losses that grow with the frequency answers to a pulse.
//!
//! No table of Laplace transforms has these, so they are inverted by numbers,
//! once for each line. All singularities of the transforms lie on the negative
//! real axis, because the impedance and the admittance of such a line are sums
//! of relaxations. So the path of integration may be a parabola around that axis,
//! `s = m (1 + j u)^2`, where the trapezoidal rule converges very fast
//! (Weideman and Trefethen, "Parabolic and hyperbolic contours for computing the
//! Bromwich integral", Math. Comp. 76, 2007). It crosses the real axis where the
//! integrand is smallest, so that nothing cancels before a wave arrives.
//!
//! A single strong relaxation at `-p` makes the wave grow without bound beside that
//! place. The path then is the wider parabola `s = m (1 + 2 j k u - u^2)`: with
//! `4 k^2 m > p` the relaxation only ever weakens the integrand.

use std::f64::consts::{PI, TAU};

use num_complex::Complex64;

use super::growth::{Growth, Relaxation, relaxation};
use super::law::Telegraph;

/// A line whose sharp front is weaker than `exp(-FAINT)` has none.
const FAINT: f64 = 34.0;
/// Before a front that is not sharp, less than `exp(-SILENT)` has arrived.
const SILENT: f64 = 30.0;
/// Numbers below the exponential of this are zero.
const NOTHING: f64 = -50.0;
/// The path crosses the axis at least this far from zero, as a multiple of the
/// reciprocal time.
const LEAST: f64 = 3.0;
/// The largest step of `u`, and the step for a bell curve `exp(-u^2)`.
const LONGEST_STEP: f64 = 0.2;
const BELL_STEP: f64 = 0.5;
/// Steps of the logarithm of `s` for derivatives.
const SMALL: f64 = 1e-3;
const MOST_TERMS: u32 = 40_000;
/// An integrand may grow by the exponential of this beside a relaxation.
const GROWTH: f64 = 5.0;

/// The propagation of a line, as rates per second.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Waves {
    /// The delay of the highest frequencies.
    delay: f64,
    /// `R / L`, and the skin effect over `L` in the root of a rate.
    series: [f64; 2],
    /// `G / C`, and the largest conductance of the dielectric over `C`.
    shunt: [f64; 2],
    /// `2 pi fgd`.
    corner: f64,
    /// More terms, over `L` and over `C`.
    relaxations: [Vec<Relaxation<f64>>; 2],
    /// Each `p` of these terms, with the loss in nepers that all terms from `p` on
    /// could take away from a wave near `-p`.
    strong: Vec<[f64; 2]>,
}

/// What the terms add to the impedance over `s L`, or the admittance over `s C`.
fn relaxed(terms: &[Relaxation<f64>], s: Complex64) -> Complex64 {
    terms.iter().map(|term| term.size / (s + term.rate)).sum()
}

/// How a wave arrives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Arrival {
    /// How much later than the highest frequencies it can be seen.
    pub(super) shift: f64,
    /// What is left of a sharp pulse.
    pub(super) front: f64,
    /// The time in which the answer changes at first.
    pub(super) scale: f64,
}

impl Waves {
    pub(super) fn new(line: &Telegraph) -> Self {
        let Telegraph { resistance, inductance, conductance, capacitance, .. } = *line;
        let Growth { skin, leak, cutoff, .. } = line.growth;
        let [series, shunt] = line.growth.scaled(1.0 / inductance).relaxations;
        let shunt = shunt.into_iter().map(|term| {
            let size = term.size * inductance / capacitance;
            Relaxation { size, ..term }
        });
        let delay = (inductance * capacitance).sqrt();
        let relaxations: [Vec<_>; 2] = [series, shunt.collect()];
        let all = || relaxations.iter().flatten();
        let beyond = |rate: f64| {
            let later = all().filter(|term| term.rate >= rate);
            rate * later.map(|term| delay / 2.0 * term.size / term.rate).sum::<f64>()
        };
        let strong = all().map(|term| [term.rate, beyond(term.rate)]).collect();
        Self {
            delay,
            series: [resistance / inductance, skin / (PI.sqrt() * inductance)],
            shunt: [conductance / capacitance, leak * cutoff / capacitance],
            corner: TAU * cutoff,
            relaxations,
            strong,
        }
    }

    /// `theta - s T`, and `Z0` over its value at the highest frequencies, minus 1.
    fn at(&self, s: Complex64) -> [Complex64; 2] {
        // `sqrt(1 + x) - 1` with all digits.
        let root = |x: Complex64| x / ((1.0 + x).sqrt() + 1.0);
        let [resistance, skin] = self.series;
        let [conductance, leak] = self.shunt;
        let [more_series, more_shunt] = &self.relaxations;
        let series = root(resistance / s + skin / s.sqrt() + relaxed(more_series, s));
        let dielectric = relaxation(s / self.corner) * (leak / self.corner);
        let shunt = root(conductance / s + dielectric + relaxed(more_shunt, s));
        [self.delay * s * (series + shunt + series * shunt), (series - shunt) / (1.0 + shunt)]
    }

    /// `theta - s T` at `exp(x)`.
    fn loss(&self, x: f64) -> f64 {
        self.at(x.exp().into())[0].re
    }

    /// How a pulse arrives at the other end.
    pub(super) fn arrival(&self) -> Arrival {
        let losses = self.largest_losses();
        let limit = self.delay / 2.0 * losses;
        if self.series[1] == 0.0 && limit < FAINT {
            let scale = 0.01 / (self.corner_rate() + losses);
            return Arrival { shift: 0.0, front: (-limit).exp(), scale };
        }
        // By Chernoff's bound less than `exp(s t - loss)` arrives before `t`, for
        // any `s`. The best one makes `t` the slope of the loss.
        let slope = |x: f64| (self.loss(x + SMALL) - self.loss(x - SMALL)) / (2.0 * SMALL);
        let x = rising_root(-self.delay.ln(), |x| self.loss(x) - slope(x) - SILENT);
        Arrival { shift: slope(x) / x.exp(), front: 0.0, scale: (-x).exp() }
    }

    /// In this time after a cause, `own` changes like a root alone.
    pub(super) fn own_scale(&self) -> f64 {
        let skin = self.series[1];
        0.01 / (skin * skin + self.largest_losses() + self.corner_rate())
    }

    /// `R / L + G / C` at the highest frequencies, without the skin effect.
    fn largest_losses(&self) -> f64 {
        let more: f64 = self.relaxations.iter().flatten().map(|term| term.size).sum();
        self.series[0] + self.shunt.iter().sum::<f64>() + more
    }

    /// The losses that change with the frequency react this fast, if there are any.
    fn corner_rate(&self) -> f64 {
        let corner = if self.shunt[1] > 0.0 { self.corner } else { 0.0 };
        self.relaxations.iter().flatten().fold(corner, |rate, term| rate.max(term.rate))
    }

    /// `own` of the [kernel](super::kernel) at the time `t`.
    pub(super) fn own(&self, t: f64) -> f64 {
        let [value] = invert(t, |s| s * t, |_| 1.0, |s| [self.at(s)[1] * (s * t).exp()]);
        value
    }

    /// How much wider than usual the path must be that crosses the axis at `middle`.
    fn width(&self, middle: f64, time: f64) -> f64 {
        let needed = |[rate, loss]: &[f64; 2]| {
            let share = loss / rate.mul_add(time, GROWTH);
            (rate / (4.0 * middle)).sqrt() * share.min(1.0)
        };
        self.strong.iter().map(needed).fold(1.0, f64::max)
    }

    /// `wave` and `drop` at the time `after` the arrival.
    pub(super) fn far(&self, arrival: &Arrival, after: f64) -> [f64; 2] {
        let time = after + arrival.shift;
        invert(
            time,
            |s| s * time - self.at(s.into())[0].re,
            |middle| self.width(middle, time),
            |s| {
                let [loss, impedance] = self.at(s);
                let exponential = (s * time - loss).exp();
                let sharp = if arrival.front > 0.0 {
                    arrival.front * (s * after).exp()
                } else {
                    Complex64::ZERO
                };
                [exponential - sharp, (1.0 + impedance) * exponential - sharp]
            },
        )
    }
}

/// Where a function that rises from below zero is zero. The search begins at
/// `start`.
fn rising_root(start: f64, function: impl Fn(f64) -> f64) -> f64 {
    let (mut low, mut high) = (start, start);
    for _ in 0..200 {
        if function(low) <= 0.0 {
            break;
        }
        low -= 1.0;
    }
    for _ in 0..200 {
        if function(high) >= 0.0 {
            break;
        }
        high += 1.0;
    }
    for _ in 0..40 {
        let middle = f64::midpoint(low, high);
        *(if function(middle) < 0.0 { &mut low } else { &mut high }) = middle;
    }
    f64::midpoint(low, high)
}

/// The inverse Laplace transform at the time `t`. `exponent` is the logarithm
/// of what changes fast in `values`, on the positive axis, where it is convex.
/// `width` is that of the path for a place where it crosses the axis.
fn invert<const N: usize>(
    t: f64,
    exponent: impl Fn(f64) -> f64,
    width: impl Fn(f64) -> f64,
    values: impl Fn(Complex64) -> [Complex64; N],
) -> [f64; N] {
    let real = |x: f64| exponent(x.exp());
    let slope = |x: f64| (real(x + SMALL) - real(x - SMALL)) / (2.0 * SMALL);
    let least = (LEAST / t).ln();
    let x = if slope(least) < 0.0 { rising_root(least, slope) } else { least };
    if real(x) < NOTHING {
        return [0.0; N];
    }
    // The size of the integrand falls like `exp(-bend u^2)` at first.
    let second = (real(x + SMALL) - 2.0 * real(x) + real(x - SMALL)) / (SMALL * SMALL);
    let middle = x.exp();
    let width = width(middle);
    let bend = (2.0 * width * width * (second - slope(x)) + slope(x)).max(1.0);
    let step = (LONGEST_STEP / width).min(BELL_STEP / bend.sqrt());
    let mut sums = [0.0; N];
    let (mut largest, mut quiet) = (0.0_f64, 0);
    for k in 0..MOST_TERMS {
        let u = step * f64::from(k);
        let turn = Complex64::new(width, u);
        let s = middle * Complex64::new(1.0 - u * u, 2.0 * width * u);
        let weight = if k == 0 { 0.5 } else { 1.0 };
        let mut size = 0.0_f64;
        for (sum, value) in sums.iter_mut().zip(values(s)) {
            let term = weight * turn * value;
            *sum += term.re;
            size = size.max(term.norm());
        }
        largest = largest.max(size);
        quiet = if size <= 1e-17 * largest { quiet + 1 } else { 0 };
        if quiet == 3 {
            break;
        }
    }
    sums.map(|sum| 2.0 * middle * step / PI * sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: Telegraph = Telegraph {
        resistance: 0.0,
        inductance: 250e-9,
        conductance: 0.0,
        capacitance: 100e-12,
        growth: Growth::new(1e-5, 0.0, 1e13),
    };

    /// With a weak skin effect, `theta = s T + a sqrt(s)`, whose pulse is the
    /// derivative of `erfc(a / (2 sqrt(t)))`, also where next to nothing has
    /// arrived and long after most of it has.
    #[test]
    fn a_weak_skin_effect_gives_the_known_pulse() {
        let waves = Waves::new(&LINE);
        let arrival = waves.arrival();
        let a = waves.delay * waves.series[1] / 2.0;
        assert!((arrival.shift * 4.0 * SILENT / (a * a) - 1.0).abs() < 1e-3, "{arrival:?}");
        for share in [0.02, 0.1, 0.3, 1.0, 30.0, 1e4] {
            let t = share * a * a;
            let expected = a / (2.0 * PI.sqrt() * t.powf(1.5)) * (-a * a / (4.0 * t)).exp();
            let [found, _] = waves.far(&arrival, t - arrival.shift);
            assert!((found / expected - 1.0).abs() < 2e-3, "{found} {expected} at {share}");
        }
    }

    /// `own` begins as `c / sqrt(pi t)`.
    #[test]
    fn a_skin_effect_begins_like_a_root() {
        let waves = Waves::new(&LINE);
        let t = 1e-4 * waves.own_scale();
        let expected = waves.series[1] / 2.0 / (PI * t).sqrt();
        assert!((waves.own(t) / expected - 1.0).abs() < 1e-2);
    }
}
