//! Drain and source trade places when the voltage between them changes sign.

use ohmic_models::kit::Dual;

/// Positions of the voltages `vgs`, `vds` and `vbs` among the controls.
pub(crate) const GATE: usize = 0;
pub(crate) const DRAIN: usize = 1;
pub(crate) const BULK: usize = 2;

/// Which end of the channel acts as the source.
///
/// The equations hold for `vds >= 0`. In the other case they are evaluated as
/// seen from the drain, and [`Self::by_source`] puts their derivatives back.
/// Currents and charges of drain and source also have to trade places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `vds >= 0`.
    Forward,
    /// `vds < 0`.
    Reversed,
}

impl Mode {
    /// The mode at `vgs`, `vds` and `vbs`, and these voltages as seen from the
    /// end that acts as the source.
    pub(crate) fn of([vgs, vds, vbs]: [f64; 3]) -> (Self, [f64; 3]) {
        if vds >= 0.0 {
            (Self::Forward, [vgs, vds, vbs])
        } else {
            (Self::Reversed, [vgs - vds, -vds, vbs - vds])
        }
    }

    /// A quantity with its derivatives by the voltages seen from the acting
    /// source, as one by `vgs`, `vds` and `vbs`.
    #[inline]
    pub(crate) fn by_source(self, quantity: Dual<3>) -> Dual<3> {
        let [by_gate, by_drain, by_bulk] = quantity.slope;
        match self {
            Self::Forward => quantity,
            Self::Reversed => Dual {
                value: quantity.value,
                slope: [by_gate, -by_gate - by_drain - by_bulk, by_bulk],
            },
        }
    }
}

/// A quantity of the bulk voltage among all three voltages.
#[inline]
pub(crate) fn lift(quantity: Dual<1>) -> Dual<3> {
    quantity.lift([BULK])
}

/// A quantity of the voltage from `point` to the drain, by those to the source.
#[inline]
pub(crate) fn from_drain(quantity: Dual<1>, point: usize) -> Dual<3> {
    let mut slope = [0.0; 3];
    slope[point] = quantity.slope[0];
    slope[DRAIN] = -quantity.slope[0];
    Dual { value: quantity.value, slope }
}

/// The voltages from the bulk to source and drain.
pub(crate) fn bulk_voltages([_, vds, vbs]: [f64; 3]) -> [f64; 2] {
    [vbs, vbs - vds]
}

/// The current or charge of the junctions at source and drain.
#[inline]
pub(crate) fn from_bulk([source, drain]: [Dual<1>; 2]) -> [Dual<3>; 2] {
    [lift(source), from_drain(drain, BULK)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derivatives_follow_when_the_ends_trade_places() {
        let quantity = |at: [f64; 3]| {
            let (mode, seen) = Mode::of(at);
            let [vgs, vds, vbs] = Dual::variables(seen);
            mode.by_source(vgs * vds + vbs * vbs * 3.0 + vds)
        };
        for at in [[1.0, 0.7, -0.4], [1.0, -0.7, -0.4]] {
            for control in 0..3 {
                let moved = |step: f64| {
                    let mut at = at;
                    at[control] += step;
                    quantity(at).value
                };
                let difference = (moved(1e-5) - moved(-1e-5)) / 2e-5;
                assert!((quantity(at).slope[control] - difference).abs() < 1e-9, "{at:?}");
            }
        }
    }
}
