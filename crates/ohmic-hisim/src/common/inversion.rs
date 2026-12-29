//! Charges, drift and mobility along an inverted channel.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::{CHARGE, SILICON};
use super::maths::{SMALL, saturated};
use super::potential::{Layer, STRONG, WEAK};

/// The potentials at the ends of the channel, and what surrounds them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Path<const N: usize> {
    pub(crate) beta: Dual<N>,
    /// Charge of the doping per root of a thermal voltage: `cnst0`.
    pub(crate) constant: Dual<N>,
    /// Farads per square metre.
    pub(crate) oxide: Dual<N>,
    /// Gate voltage less that of the flat bands: `Vgp`.
    pub(crate) gate: Dual<N>,
    /// At the source, and at the drain more than there: `Ps0`, `Pds`.
    pub(crate) source: Dual<N>,
    pub(crate) rise: Dual<N>,
    pub(crate) layers: [Layer<N>; 2],
}

/// The parts that integrals along the channel have in common.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Integrals<const N: usize> {
    /// `F10`, how much it is above the root of the charge at the source, `F11`
    /// and `Fdd`.
    first: Dual<N>,
    gained: Dual<N>,
    second: Dual<N>,
    current: Dual<N>,
}

impl<const N: usize> Path<N> {
    /// `F10`, `F11` and `Fdd`: the integrals over the potential, by its rise.
    pub(crate) fn integrals(&self) -> Integrals<N> {
        let [source, drain] = &self.layers;
        let eta = self.beta * self.rise / source.square;
        let root = (eta + 1.0).sqrt();
        let cube = root * (eta + 1.0);
        let ending = eta * (3.0 + eta);
        let fifth = cube * (eta + 1.0);
        let zeroth = (root + 1.0).recip() / source.bulk;
        let first = 2.0 / 3.0 * source.bulk * (3.0 + ending) / (cube + 1.0);
        // The same without a loss of digits, which counts in weak inversion.
        let less = 2.0 + 2.0 / 3.0 * eta - (3.0 + ending) / (cube + 1.0);
        let gained = source.bulk * eta * less / (cube + 1.0);
        let third = 4.0 / (15.0 * self.beta)
            * source.cube
            * (5.0 + eta * (10.0 + eta * (10.0 + eta * (5.0 + eta))))
            / (fifth + 1.0);
        let second = self.source * first + 2.0 / 3.0 / self.beta * drain.cube - third;
        let above = self.gate + self.beta.recip() - 0.5 * (2.0 * self.source + self.rise);
        let current = self.beta * self.oxide * above + self.beta * self.constant * (zeroth - first);
        Integrals { first, gained, second, current }
    }

    /// `Idd`, before mobility and size.
    pub(crate) fn drift(&self, integrals: &Integrals<N>) -> Dual<N> {
        self.rise * integrals.current
    }

    /// `Qbu` in strong inversion.
    pub(crate) fn bulk_charge(&self, integrals: &Integrals<N>) -> Dual<N> {
        let (beta, charge) = (self.beta, self.constant);
        let by_gate = (self.gate + beta.recip()) * integrals.first - integrals.second;
        let own = 1.5 - (self.layers[0].square + 1.0) - 0.5 * beta * self.rise;
        beta * charge * (charge * own + self.oxide * by_gate) / integrals.current
    }

    /// How the charge falls along the channel, for the volts that the charge at
    /// the source makes across the oxide: `Alpha`.
    pub(crate) fn pinch(&self, integrals: &Integrals<N>, overdrive: Dual<N>) -> Dual<N> {
        let delta = 2.0 * (self.constant / self.oxide) * integrals.gained;
        1.0 - saturated((self.rise + delta) / overdrive, 1.0, 8)
    }
}

/// The charge of the channel, and the part of the drain, for a charge that
/// falls from `at_source` to the share `pinch` of it.
pub(crate) fn mobile_charge<const N: usize>(at_source: Dual<N>, pinch: Dual<N>) -> [Dual<N>; 2] {
    let square = 1.0 + pinch * (1.0 + pinch);
    let sum = 1.0 + pinch;
    let share = 0.6 - 0.4 * (0.5 + pinch) / (sum * square);
    [
        2.0 / 3.0 * at_source * square / sum,
        if share.value > 0.5 { Dual::constant(0.5) } else { share },
    ]
}

/// What the length that is pinched off depends on, besides the bias.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PinchOff {
    /// `clm2` and `clm3`.
    pub(crate) parameters: [f64; 2],
    pub(crate) doping: f64,
    /// Width of depletion per root of a volt.
    pub(crate) depletion: f64,
    pub(crate) length: f64,
    /// Square of the field where the velocity saturates: `E0`.
    pub(crate) field: f64,
}

impl PinchOff {
    /// The length: `Lred`. `beyond` is the voltage across it, `across` that from
    /// the bulk to the drain, `at_source` the charge there, and `gradient` the
    /// field that moves it.
    pub(crate) fn length<const N: usize>(
        &self,
        beyond: Dual<N>,
        across: Dual<N>,
        at_source: Dual<N>,
        gradient: Dual<N>,
    ) -> Dual<N> {
        let doping = CHARGE * self.doping;
        let width = self.depletion * across.sqrt();
        let [by_doping, by_charge] = self.parameters;
        let layer = SILICON / (by_doping * doping + by_charge * at_source / width);
        let curvature = 2.0 * doping / SILICON * beyond;
        let slope = (2.0 * gradient + (curvature + self.field) * layer) / self.length * layer;
        let square = 4.0 * (curvature + self.field) * layer.square();
        let root = (slope.square() + square).sqrt();
        // The difference of root and slope, without a loss of digits.
        0.5 * square / (root + slope)
    }
}

/// The mobility in m²/(V s) at a low field and here, and the field in V/m.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mobility<const N: usize> {
    pub(crate) low: Dual<N>,
    pub(crate) actual: Dual<N>,
    pub(crate) field: Dual<N>,
}

impl<const N: usize> Mobility<N> {
    /// The mobility `low` where the field `along` the channel lowers it. The
    /// carriers move at `velocity` at most.
    pub(crate) fn slowed(low: Dual<N>, along: Dual<N>, velocity: Dual<N>, power: f64) -> Self {
        let least = 0.2 * velocity / low;
        let field = (along.square() + least.square()).sqrt();
        Self { low, actual: low / slowing(low * field / velocity, power), field }
    }

    /// Without a channel.
    pub(crate) fn none() -> Self {
        let none = Dual::constant(0.0);
        Self { low: none, actual: none, field: none }
    }
}

/// `x / (1 + (x / edge)^power)^(1 / power)` for `x` and `edge` above zero.
pub(crate) fn smoothly_below<const N: usize>(x: Dual<N>, edge: Dual<N>, power: f64) -> Dual<N> {
    if x.value <= 0.0 {
        return x;
    }
    let ratio = x.value / edge.value;
    let raised = ratio.powf(power);
    let share = (1.0 + raised).powf(-1.0 / power);
    let by_x = share / (1.0 + raised);
    Dual::of_two(x.value * share, (x, by_x), (edge, by_x * raised * ratio))
}

/// `(1 + x^power)^(1 / power)`.
pub(crate) fn slowing<const N: usize>(x: Dual<N>, power: f64) -> Dual<N> {
    if power == 1.0 {
        1.0 + x
    } else if power == 2.0 {
        (1.0 + x.square()).sqrt()
    } else {
        (1.0 + x.powf(power)).powf(1.0 / power)
    }
}

/// How much strong inversion counts between the ends of weak inversion: `FD2`.
pub(crate) fn weight<const N: usize>(chi: Dual<N>) -> Dual<N> {
    if chi.value >= STRONG {
        return Dual::constant(1.0);
    }
    if chi.value <= WEAK {
        return Dual::constant(0.0);
    }
    let x = (chi - WEAK) / (STRONG - WEAK);
    x.square() * x * (10.0 + x * (x * 6.0 - 15.0))
}

pub(crate) fn not_below_zero<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value < 0.0 { Dual::constant(0.0) } else { x }
}

/// The mean field in V/m and the resistance to the carriers with the charge
/// `mobile`: that of ions with `coulomb`, of phonons and of the surface. The
/// result is the mobility at a low field in m²/(V s).
pub(crate) fn low_mobility<const N: usize>(
    field: Dual<N>,
    mobile: Dual<N>,
    coulomb: [f64; 2],
    phonon: (Dual<N>, f64),
    surface: (f64, f64),
) -> Dual<N> {
    let ions = coulomb[0] + coulomb[1] * mobile / (CHARGE * 1e15);
    let resistance = ions.recip()
        + phonon.0 * super::maths::power(field, phonon.1)
        + super::maths::power(field, surface.1) / surface.0;
    1e-4 / resistance
}

/// Keeps a mobility finite without a channel.
pub(crate) fn field_along<const N: usize>(
    drift: Dual<N>,
    beta: Dual<N>,
    at_source: Dual<N>,
    length: Dual<N>,
) -> Dual<N> {
    drift / (beta * (at_source + SMALL) * length)
}
