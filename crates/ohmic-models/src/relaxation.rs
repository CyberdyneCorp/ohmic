//! A quantity that follows another one with a delay of first order.

use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{Layout, Stamps};

use crate::dual::Dual;

/// Siemens between the volts of the unknown and its equation. It makes `vntol`
/// on the unknown mean `abstol` amperes.
const SCALE: f64 = 1e-6;

/// An unknown `x` with `x + τ dx/dt = target`, where the target depends on `N`
/// controls. It is a node of its own, whose voltage has the sign of the controls.
#[derive(Clone, Debug)]
pub(crate) struct Relaxation<const N: usize> {
    unknown: Unknown,
    own: MatrixSlot,
    /// Entries at both nodes of every control.
    input: [[MatrixSlot; 2]; N],
}

impl<const N: usize> Relaxation<N> {
    /// Reserves the equation of `unknown`, which `controls` may contain.
    pub(crate) fn new(
        layout: &mut dyn Layout,
        unknown: Unknown,
        controls: &[[Unknown; 2]; N],
    ) -> Self {
        Self {
            unknown,
            own: layout.entry(unknown, unknown),
            input: controls.map(|pair| pair.map(|column| layout.entry(unknown, column))),
        }
    }

    /// Adds the equation. `value` is that of the unknown and `target` where it is
    /// heading, both with the sign of an n-type device.
    pub(crate) fn stamp(
        &self,
        out: &mut Stamps<'_>,
        polarity: f64,
        value: f64,
        target: Dual<N>,
        delay: f64,
    ) {
        out.add_f(self.unknown, SCALE * polarity * (value - target.value));
        out.add_g(self.own, SCALE);
        for ([plus, minus], slope) in self.input.iter().zip(target.slope) {
            out.add_g(*plus, -SCALE * slope);
            out.add_g(*minus, SCALE * slope);
        }
        out.add_q(self.unknown, SCALE * delay * polarity * value);
        out.add_c(self.own, SCALE * delay);
    }
}
