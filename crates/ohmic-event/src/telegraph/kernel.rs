//! What a line answers to a pulse, and integrals over these answers.
//!
//! The wave that leaves an end is `v + Z0 i`, and it arrives at the other end
//! as `v - Z0 i`, changed by `P`. Over time these products are convolutions:
//!
//! `v1 = own * i1 + wave * v2 + drop * i2`
//!
//! where `own`, `wave` and `drop` belong to `Z0`, `P` and `Z0 P`. With
//! `a = R / L`, `b = G / C`, `alpha = (a + b) / 2`, `beta = (a - b) / 2` and the
//! delay `T`, tables of Laplace transforms give, besides sharp pulses of 1 and
//! `exp(-alpha T)`:
//!
//! - `own = beta exp(-alpha t) (I0(beta t) + I1(beta t))`
//! - `wave = beta T exp(-alpha t) I1(beta r) / r`
//! - `drop = beta exp(-alpha t) (I0(beta r) + t I1(beta r) / r)`
//!
//! with `r = sqrt(t^2 - T^2)` and `t > T` in the last two. A line without
//! inductance has no delay and no sharp pulses. With `q = sqrt(R C)`:
//!
//! - `own = exp(-b t) / (q sqrt(pi t))`
//! - `wave = q exp(-b t - q^2 / 4 t) / (2 sqrt(pi) t^1.5)`
//! - `drop = exp(-b t - q^2 / 4 t) / (q sqrt(pi t))`
//!
//! Currents count in volts across [`Kernel::unit`]. Lines with losses that grow
//! with the frequency have a [`Table`] of these answers.

use std::f64::consts::PI;
use std::sync::Arc;

use super::bessel;
use super::inversion::Waves;
use super::law::Telegraph;
use super::table::Table;

/// The share of `q^2` before which nothing has arrived: `erfc(4)` is 1.5e-8.
const SILENT: f64 = 1.0 / 64.0;
/// Places and weights of the integration rule of Gauss with four points.
const GAUSS: [(f64, f64); 4] = [
    (-0.861_136_311_594_052_6, 0.347_854_845_137_453_85),
    (-0.339_981_043_584_856_26, 0.652_145_154_862_546_1),
    (0.339_981_043_584_856_26, 0.652_145_154_862_546_1),
    (0.861_136_311_594_052_6, 0.347_854_845_137_453_85),
];

/// The responses of a line.
#[derive(Clone, Debug)]
pub(super) struct Kernel {
    /// The resistance that turns currents into voltages.
    pub(super) unit: f64,
    /// The delay in seconds.
    pub(super) delay: f64,
    /// The sharp pulse of `own`.
    pub(super) direct: f64,
    /// The sharp pulse of `wave` and `drop`, after the delay.
    pub(super) front: f64,
    /// How much of a wave arrives soon after the delay. A corner of a waveform
    /// matters there if this is not zero.
    pub(super) reach: f64,
    /// The time after its beginning in which `own` stays much the same.
    own_scale: f64,
    /// The same for the other two.
    far_scale: f64,
    shape: Shape,
}

#[derive(Clone, Debug)]
enum Shape {
    /// With inductance: `alpha - |beta|`, `beta`.
    Waves { decay: f64, beta: f64 },
    /// Without: `q`, `b`.
    Diffusion { root: f64, decay: f64 },
    /// With losses that grow with the frequency.
    Table(Arc<Table>),
}

impl Kernel {
    /// The responses of a line with a capacitance.
    pub(super) fn new(line: &Telegraph) -> Self {
        if !line.growth.is_none() {
            return Self::with_growth(line);
        }
        let Telegraph { resistance, inductance, conductance, capacitance, .. } = *line;
        let leak = conductance / capacitance;
        if inductance == 0.0 {
            let root = (resistance * capacitance).sqrt();
            return Self {
                unit: resistance,
                delay: 0.0,
                direct: 0.0,
                front: 0.0,
                reach: 0.0,
                own_scale: 1.0 / leak,
                far_scale: SILENT * root * root,
                shape: Shape::Diffusion { root, decay: leak },
            };
        }
        let loss = resistance / inductance;
        let (alpha, beta) = (f64::midpoint(loss, leak), (loss - leak) / 2.0);
        let delay = (inductance * capacitance).sqrt();
        let front = (-alpha * delay).exp();
        Self {
            unit: (inductance / capacitance).sqrt(),
            delay,
            direct: 1.0,
            front,
            reach: front,
            own_scale: 1.0 / alpha,
            far_scale: 1.0 / (2.0 * beta * beta).mul_add(delay, alpha),
            shape: Shape::Waves { decay: loss.min(leak), beta },
        }
    }

    /// The delay of a line whose front is not sharp ends when the wave begins to
    /// be seen.
    fn with_growth(line: &Telegraph) -> Self {
        let waves = Waves::new(line);
        let arrival = waves.arrival();
        let delay = (line.inductance * line.capacitance).sqrt() + arrival.shift;
        let table = Table::new(waves, arrival, delay);
        Self {
            unit: (line.inductance / line.capacitance).sqrt(),
            delay,
            direct: 1.0,
            front: arrival.front,
            // What is left of a signal that lasts.
            reach: (-(line.resistance * line.conductance).sqrt()).exp(),
            own_scale: 0.0,
            far_scale: 0.0,
            shape: Shape::Table(Arc::new(table)),
        }
    }

    /// Whether most of a wave can arrive in a time much shorter than a step,
    /// without being a sharp pulse.
    pub(super) const fn takes_parabolas(&self) -> bool {
        matches!(self.shape, Shape::Table(_))
    }

    /// Whether there are only sharp pulses.
    pub(super) const fn is_sharp(&self) -> bool {
        matches!(self.shape, Shape::Waves { beta: 0.0, .. })
    }

    /// The length of a span in which all responses are nearly parabolas, as a
    /// multiple of the result. The span ends `after` the delay.
    pub(super) fn age(&self, after: f64) -> f64 {
        match &self.shape {
            Shape::Waves { .. } => after + self.far_scale.min(self.delay + self.own_scale),
            Shape::Diffusion { .. } => after,
            Shape::Table(table) => table.age(self.delay + after, after),
        }
    }

    /// The end of a span from `t` in which `own` stays much the same.
    pub(super) fn own_end(&self, t: f64) -> f64 {
        match &self.shape {
            Shape::Table(table) => table.own_end(t),
            _ => 2.0 * t + self.own_scale,
        }
    }

    /// The same for `wave` and `drop`, from the time `after` the delay.
    pub(super) fn far_end(&self, after: f64) -> f64 {
        match &self.shape {
            Shape::Table(table) => table.far_end(after),
            _ => 2.0 * after + self.far_scale,
        }
    }

    /// `own` at the time `t` after the cause.
    pub(super) fn own(&self, t: f64) -> f64 {
        match self.shape {
            Shape::Table(ref table) => table.own(t),
            Shape::Waves { decay, beta } => {
                let [zero, one] = bessel::scaled(beta.abs() * t);
                beta * (-decay * t).exp() * (zero + beta * t * one)
            }
            Shape::Diffusion { root, decay } => (-decay * t).exp() / (root * (PI * t).sqrt()),
        }
    }

    /// `wave` and `drop` at the time `after` the delay.
    pub(super) fn far(&self, after: f64) -> [f64; 2] {
        let t = self.delay + after;
        match self.shape {
            Shape::Table(ref table) => table.far(after),
            Shape::Waves { decay, beta } => {
                let r = (after * (t + self.delay)).sqrt();
                let [zero, one] = bessel::scaled(beta.abs() * r);
                // `t - r` in a form that keeps its digits.
                let lag = self.delay * (self.delay / (t + r));
                let size = beta * (-decay * t - beta.abs() * lag).exp();
                [size * beta * self.delay * one, size * (zero + beta * t * one)]
            }
            Shape::Diffusion { root, decay } => {
                let size = (-decay * t - root * root / (4.0 * t)).exp() / (PI * t).sqrt();
                [size * root / (2.0 * t), size / root]
            }
        }
    }
}

/// Calls `use_node` with places between `from` and `to` and their weights in an
/// integral of a kernel that begins at zero, where it may grow like
/// `1 / sqrt(t)`, times a straight line. `end` gives the end of a span in which
/// the kernel stays much the same, from its beginning.
pub(super) fn nodes(
    from: f64,
    to: f64,
    end: impl Fn(f64) -> f64,
    mut use_node: impl FnMut(f64, f64),
) {
    let mut low = from;
    while low < to {
        let high = to.min(end(low));
        // In the square root of time the kernel is smooth from the beginning.
        let (start, stop) = (low.sqrt(), high.sqrt());
        let (middle, half) = (f64::midpoint(start, stop), (high - low) / (2.0 * (start + stop)));
        for (place, weight) in GAUSS {
            let root = middle + half * place;
            use_node(root * root, 2.0 * root * half * weight);
        }
        low = high;
    }
}

#[cfg(test)]
mod tests {
    use num_complex::Complex64;

    use super::super::growth::{self, Growth};
    use super::*;

    const LINES: [Telegraph; 11] = [
        growing(0.0, 0.0, 0.5, 0.0, 1e13),
        growing(0.0, 0.0, 0.004, 0.0, 1e13),
        growing(0.4, 0.2, 5.0, 0.0, 1e13),
        growing(0.0, 0.0, 0.0, 0.05, 40.0),
        growing(0.3, 0.0, 0.0, 0.05, 1e13),
        growing(0.3, 0.1, 0.4, 0.05, 2.0),
        Telegraph {
            resistance: 0.3,
            inductance: 2.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 40.0,
            inductance: 2.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 3.0,
            inductance: 2.0,
            conductance: 5.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 3.0,
            inductance: 0.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 3.0,
            inductance: 0.0,
            conductance: 0.7,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
    ];

    const fn growing(
        resistance: f64,
        conductance: f64,
        skin: f64,
        leak: f64,
        cutoff: f64,
    ) -> Telegraph {
        let growth = Growth::new(skin, leak, cutoff);
        Telegraph { resistance, inductance: 2.0, conductance, capacitance: 0.5, growth }
    }

    /// The Laplace transforms at real `s` are the products they came from.
    #[test]
    fn transforms_are_those_of_the_line() {
        for line in LINES {
            let kernel = Kernel::new(&line);
            for s in [0.2, 1.0, 5.0] {
                let Growth { skin, leak, cutoff, .. } = line.growth;
                let series =
                    line.resistance + s * line.inductance + skin * growth::skin(s.into()).re;
                let shunt = line.conductance
                    + s * line.capacitance
                    + leak * growth::polarization(s.into(), cutoff).re;
                let impedance = (series / shunt).sqrt() / kernel.unit;
                let travel = (-(series * shunt).sqrt()).exp();
                let end = 40.0 / s;
                let mut own = kernel.direct;
                let near = |t: f64| kernel.own_end(t).min(2.0 * t + 0.5 / s);
                nodes(0.0, end, near, |t, weight| {
                    own += weight * kernel.own(t) * (-s * t).exp();
                });
                let mut far = [kernel.front * (-s * kernel.delay).exp(); 2];
                let near = |t: f64| kernel.far_end(t).min(2.0 * t + 0.5 / s);
                nodes(0.0, end, near, |after, weight| {
                    let damping = weight * (-s * (after + kernel.delay)).exp();
                    let values = kernel.far(after);
                    far.iter_mut().zip(values).for_each(|(sum, value)| *sum += damping * value);
                });
                let near = |found: f64, expected: f64| {
                    assert!(
                        (found - expected).abs() < 2e-5 * expected.max(0.01),
                        "{found} {expected} {line:?}"
                    );
                };
                near(own, impedance);
                near(far[0], travel);
                near(far[1], travel * impedance);
            }
        }
    }

    #[test]
    fn lines_without_distortion_have_sharp_pulses_only() {
        let line = Telegraph {
            resistance: 4.0,
            inductance: 2.0,
            conductance: 1.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        };
        let kernel = Kernel::new(&line);
        assert!(kernel.is_sharp() && Kernel::new(&Telegraph::lossless(50.0, 1e-9)).is_sharp());
        let rows = line.rows(3.0);
        // The same attenuation at any frequency.
        assert!((rows[0][0] - 1.0 - Complex64::cis(-3.0) * kernel.front).norm() < 1e-12);
    }

    /// A singular kernel times a straight line is integrated exactly.
    #[test]
    fn square_roots_are_exact() {
        let mut sum = 0.0;
        nodes(0.0, 4.0, |_| f64::INFINITY, |t, weight| sum += weight * (1.0 + 2.0 * t) / t.sqrt());
        assert!((sum - (4.0 + 32.0 / 3.0)).abs() < 1e-12, "{sum}");
    }
}
