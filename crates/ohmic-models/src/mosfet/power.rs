//! Level 6: the n-th power law of Sakurai and Newton.
//!
//! T. Sakurai and A. R. Newton, "A Simple MOSFET Model for Circuit Analysis",
//! IEEE Transactions on Electron Devices 38, 1991. The terms of `gamma1` and
//! `sigma` in the threshold, which the paper does not have, follow the
//! behaviour of ngspice.

use super::law::{Bias, Conduction};
use super::square::SquareLaw;
use crate::dual::Dual;

/// Parameters of the law, as the card gives them.
#[derive(Clone, Copy, Debug)]
pub(super) struct PowerCard {
    /// `kv` and `nv`: factor and exponent of the saturation voltage.
    pub(super) voltage: [f64; 2],
    /// `nc`, the exponent of the saturation current.
    pub(super) exponent: f64,
    /// `gamma1`: threshold per volt of the bulk.
    pub(super) linear_body: f64,
    /// `sigma`: threshold per volt of the drain.
    pub(super) feedback: f64,
    /// Slope of the current with the drain voltage, and what a volt between
    /// bulk and source takes from it.
    pub(super) modulation: [f64; 2],
}

/// The channel of one transistor, for `vds` of zero or more.
#[derive(Clone, Copy, Debug)]
pub(super) struct PowerLaw {
    pub(super) card: PowerCard,
    /// Holds the threshold of level 1, and `kc W / L` as its gain.
    pub(super) square: SquareLaw,
}

impl PowerLaw {
    /// Threshold voltage at a drain and a bulk voltage.
    pub(super) fn threshold(&self, drain: Dual<3>, bulk: Dual<3>) -> Dual<3> {
        self.square.threshold(bulk) - bulk * self.card.linear_body - drain * self.card.feedback
    }

    pub(super) fn conduct(&self, bias: Bias) -> Conduction {
        let on = self.threshold(bias.drain, bias.bulk);
        let drive = bias.gate - on;
        if drive.value <= 0.0 {
            return Conduction::cut_off(on);
        }
        let [factor, exponent] = self.card.voltage;
        let saturation = power(drive, exponent) * factor;
        let [at_rest, by_bulk] = self.card.modulation;
        let modulation = bias.bulk * -by_bulk + at_rest;
        let saturated =
            power(drive, self.card.exponent) * self.square.gain * (bias.drain * modulation + 1.0);
        let current = if bias.drain.value >= saturation.value {
            saturated
        } else {
            let share = bias.drain / saturation;
            saturated * share * (-share + 2.0)
        };
        Conduction { current, on, saturation }
    }
}

/// `base^exponent` for a base above zero.
fn power(base: Dual<3>, exponent: f64) -> Dual<3> {
    let value = base.value.powf(exponent);
    base.chain(value, exponent * value / base.value)
}
