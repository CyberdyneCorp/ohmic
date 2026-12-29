//! The charge where the gate lies over source or drain.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::ROUNDING;
use super::maths::{SMALL, upper};
use super::potential::{Balance, WEAK, accumulated};

/// How the potential below an overlap is found: `coqovsm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlapSolution {
    /// By a formula without an inversion layer.
    WithoutInversion,
    /// By iterations.
    Exact,
    /// By a formula.
    Formula,
}

/// The part of a diffusion that the gate covers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Covered<const N: usize> {
    pub(crate) beta: Dual<N>,
    /// Farads per square metre.
    pub(crate) oxide: f64,
    /// Charge of the doping per root of a thermal voltage: `cnst0over`.
    pub(crate) constant: Dual<N>,
    /// Square of the minority carriers by the doping.
    pub(crate) minority: Dual<N>,
    /// Band gap in volts.
    pub(crate) gap: Dual<N>,
}

impl<const N: usize> Covered<N> {
    /// Charges per area: the whole below the gate, and that of the depleted
    /// doping. `gate` is the voltage of the diffusion above the gate with that of
    /// the flat bands, and `base` that above the bulk with the sign turned. The
    /// potential below the gate comes with them.
    pub(crate) fn charges(
        &self,
        gate: Dual<N>,
        base: Dual<N>,
        solution: OverlapSolution,
    ) -> ([Dual<N>; 2], Dual<N>) {
        let (beta, oxide) = (self.beta, self.oxide);
        let above = gate - base;
        if above.value < 0.0 {
            let least = self.gap + self.minority.ln() / beta;
            let surface = accumulated(beta, above, oxide / (beta * self.constant), least);
            let charge = oxide * (above - surface);
            return ([charge, charge], surface);
        }
        if solution == OverlapSolution::Exact {
            let balance = Balance {
                beta,
                gate,
                bulk: base,
                end: Dual::constant(0.0),
                body: self.constant / oxide,
                minority: self.minority,
            };
            let surface = balance.solve(balance.guess());
            let layer = balance.layer(surface);
            let depleted = self.constant * layer.bulk;
            return ([depleted + self.constant * layer.channel(), depleted], surface - base);
        }
        let chi = self.potential(above, base, solution);
        let square = chi - 1.0 + (-chi).exp();
        let square = if square.value < ROUNDING { Dual::constant(ROUNDING) } else { square };
        let surface = chi / beta;
        ([oxide * (above - surface), self.constant * square.sqrt()], surface)
    }

    /// The potential below the overlap in thermal voltages, by formulas.
    fn potential(&self, above: Dual<N>, base: Dual<N>, solution: OverlapSolution) -> Dual<N> {
        let beta = self.beta;
        let body = self.constant / self.oxide;
        let scale = (body * beta).square();
        let x = beta * above;
        let mut chi = Dual::constant(WEAK);
        for _ in 0..2 {
            let inner = 1.0 + 4.0 * (x - 1.0 + (-chi).exp()) / scale;
            let inner = if inner.value < ROUNDING { Dual::constant(ROUNDING) } else { inner };
            chi = x + 0.5 * scale * (1.0 - inner.sqrt());
        }
        if chi.value < WEAK {
            chi = weak_potential(above / body, (beta * body).recip());
        }
        if solution == OverlapSolution::WithoutInversion {
            return chi;
        }
        let minority = self.minority;
        let carriers = minority * ((beta * base).exp() + SMALL) * scale;
        let inverted =
            |psi: Dual<N>| (carriers + psi.square()).ln() - (minority * scale).ln() - beta * base;
        let psi = beta * (above + 0.1);
        let first = upper(inverted(psi), psi, 1.0);
        upper(chi, inverted(psi - first + beta * 0.1), 0.06)
    }
}

/// The potential where the overlap is only a little depleted, by the solution of
/// an equation of third degree. `drive` and `thermal` are voltages by the
/// constant of the doping.
fn weak_potential<const N: usize>(drive: Dual<N>, thermal: Dual<N>) -> Dual<N> {
    let edge = (-WEAK).exp();
    let root = std::f64::consts::SQRT_2;
    let third = 1.0 / (9.0 * root) - (5.0 + 7.0 * edge) / (54.0 * (2.0 + edge).sqrt());
    let second = (1.0 + edge) / (2.0 * (2.0 + edge).sqrt()) - root / 3.0;
    let first = 1.0 / root + thermal;
    let half = second.powi(3) / (27.0 * third.powi(3))
        - second * first / (6.0 * third * third)
        - drive / (2.0 * third);
    let depth = (3.0 * third * first - second * second) / (9.0 * third * third);
    let discriminant = (half.square() + depth.square() * depth).sqrt();
    let part = |x: Dual<N>| {
        let size = x.value.abs().cbrt();
        x.chain(size.copysign(x.value), 1.0 / (3.0 * size * size))
    };
    part(discriminant - half) - part(discriminant + half) - second / (3.0 * third)
}
