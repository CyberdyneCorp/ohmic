//! The junctions of source and drain with the substrate.
//!
//! Derived from `hsm2eval.c` and `hsm2temp.c` of HiSIM2 2.8.0 of Hiroshima
//! University and STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::{Depletion, Dual};

use super::card::Card;
use super::parameters::Sized;
use super::thermal::Thermal;
use crate::common::SMALL;

/// Exponent above which an exponential goes on as a line. No card gets near it.
const LARGEST: f64 = 230.0;

/// One junction.
#[derive(Clone, Debug)]
pub(super) struct Junction {
    /// Saturation currents by `xti` and by `xti2`, and `cisbk`.
    forward: f64,
    reverse: f64,
    leak: f64,
    /// Inverse of the thermal voltage times the emission coefficient, alone,
    /// times `cvb`, and times `cvbk`.
    slopes: [f64; 3],
    /// `divx`.
    shunt: f64,
    /// Voltage from which the current grows by a line.
    knee: f64,
    layers: [Depletion; 3],
}

fn exponential(x: Dual<1>) -> Dual<1> {
    if x.value > LARGEST {
        let top = LARGEST.exp();
        return x.chain(top * (1.0 + x.value - LARGEST), top);
    }
    x.exp()
}

impl Junction {
    /// The junction with this area and perimeter, of which the gate has `width`.
    pub(super) fn new(
        card: &Card,
        p: &Sized,
        heat: &Thermal,
        [area, perimeter]: [f64; 2],
        width: f64,
        is_drain: bool,
    ) -> Self {
        let plain = &card.plain;
        let saturation = |xti: f64| {
            let grown = heat.saturation(p, card.nominal, xti);
            area * p.js0 * (grown / p.nj).exp() + perimeter * p.js0sw * (grown / plain.njsw).exp()
        };
        let (forward, second) = (saturation(plain.xti), saturation(plain.xti2));
        let slope = heat.beta / p.nj;
        let level = p.vdiffj * heat.ratio * heat.ratio / (forward + SMALL) + 1.0;
        let growth = if is_drain {
            [plain.tcjbd, plain.tcjbdsw, plain.tcjbdswg]
        } else {
            [plain.tcjbs, plain.tcjbssw, plain.tcjbsswg]
        };
        let [bottom, side, gate] = growth.map(|by| 1.0 + by * heat.rise);
        let layer = |farads: f64, potential: f64, grading: f64| {
            Depletion::new(farads.max(0.0), potential, grading, 0.0)
        };
        let at_gate = perimeter.min(width);
        Self {
            forward,
            reverse: second * plain.cisb * ((heat.ratio - 1.0) * plain.ctemp).exp(),
            leak: p.cisbk,
            slopes: [slope, slope * plain.cvb, slope * plain.cvbk],
            shunt: plain.divx * second,
            knee: level.ln() / slope,
            layers: [
                layer(plain.cj * area * bottom, plain.pb, plain.mj),
                layer(plain.cjsw * (perimeter - at_gate) * side, plain.pbsw, plain.mjsw),
                layer(plain.cjswg * at_gate * gate, plain.pbswg, plain.mjswg),
            ],
        }
    }

    /// The current from the bulk, without `gmin`.
    pub(super) fn current(&self, volts: f64) -> Dual<1> {
        let [v] = Dual::variables([volts]);
        let [slope, second, third] = self.slopes;
        let forward = if volts < self.knee {
            self.forward * ((v * slope).exp() - 1.0)
        } else {
            let top = (self.knee * slope).exp();
            self.forward * (top - 1.0 + slope * top * (v - self.knee))
        };
        forward
            + self.reverse * (exponential(-v * second) - 1.0)
            + self.leak * (exponential(-v * third) - 1.0)
            + self.shunt * v
    }

    /// The charge on the side of the bulk.
    pub(super) fn charge(&self, volts: f64) -> Dual<1> {
        let [v] = Dual::variables([volts]);
        self.layers.iter().fold(Dual::constant(0.0), |sum, layer| sum + layer.charge(v))
    }

    /// Emission coefficient times the thermal voltage, and the critical voltage
    /// for the steps of the solver.
    pub(super) fn step(&self) -> [f64; 2] {
        let scale = 1.0 / self.slopes[0];
        let critical = scale * (scale / (std::f64::consts::SQRT_2 * self.forward.max(1e-30))).ln();
        [scale, critical]
    }
}
