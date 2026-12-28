//! Shapes of currents through a barrier.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::LAST_EXPONENT;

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
