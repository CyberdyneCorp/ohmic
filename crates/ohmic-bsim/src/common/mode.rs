//! Drain and source trade places when the voltage between them changes sign.

use ohmic_models::kit::Dual;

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
