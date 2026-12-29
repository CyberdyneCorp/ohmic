//! Shapes of currents through a barrier.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::{CHARGE, LAST_EXPONENT};
use super::maths::{SMALL, above_zero};

/// `x² exp(-barrier / x^power)`, and zero where that is far too small.
pub(crate) fn tunnelled<const N: usize>(x: Dual<N>, barrier: Dual<N>, power: f64) -> Dual<N> {
    let raised = if power == 1.0 { x } else { x.powf(power) };
    let exponent = -barrier / raised;
    if exponent.value < -LAST_EXPONENT {
        return Dual::constant(0.0);
    }
    x.square() * exponent.exp()
}

/// `v³ / (v³ + 1/2)` above zero.
pub(crate) fn cubic_onset<const N: usize>(v: Dual<N>) -> Dual<N> {
    if v.value <= 0.0 {
        return Dual::constant(0.0);
    }
    let cube = v.square() * v;
    cube / (cube + 0.5)
}

/// From the gate to source or drain through an oxide of `tox` metres, in amperes
/// per metre of width, for the parameters `glksd1` to `glksd3`.
pub(crate) fn to_diffusion<const N: usize>(
    volts: Dual<N>,
    tox: f64,
    [factor, slope, offset]: [f64; 3],
) -> Dual<N> {
    let growth = (tox * (offset - slope * volts)).exp();
    let current = factor / 1e6 * growth * (volts / tox).square();
    if volts.value >= 0.0 { current } else { -current }
}

/// Current from the gate to the channel, per width and length: what
/// [`Through::current`] needs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Through<const N: usize> {
    /// The field in the oxide before its onset, and the voltage of the gate, from
    /// which `vzadd0` counts as none.
    pub(crate) field: Dual<N>,
    pub(crate) gate: Dual<N>,
    pub(crate) added: f64,
    /// Charge of the channel by the constant of the charge in the bulk.
    pub(crate) charge: Dual<N>,
    /// Band gap to the powers 1/2 and 3/2 of an electronvolt.
    pub(crate) root: Dual<N>,
    pub(crate) cube: Dual<N>,
    /// `gleak1` and `gleak2`.
    pub(crate) factor: f64,
    pub(crate) barrier: f64,
}

impl<const N: usize> Through<N> {
    /// Amperes per square metre.
    pub(crate) fn current(&self) -> Dual<N> {
        // The layer of a doped channel can have less electrons than donors.
        if self.charge.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let onset = (above_zero(self.gate, 1e-3) - self.added) / 0.1;
        let onset = 1.0 - (1.0 + onset.square()).recip();
        let field = above_zero(self.field, 1e-2) * onset + SMALL;
        self.factor / self.root
            * CHARGE
            * self.charge.sqrt()
            * tunnelled(field, self.barrier * self.cube, 1.0)
    }
}
