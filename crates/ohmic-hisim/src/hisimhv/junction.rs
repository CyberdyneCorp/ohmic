//! The junctions of source and drain with the substrate.
//!
//! Derived from `hsmhv2eval_dio.c` and `hsmhv2temp_eval_dio.h` of HiSIM_HV 2.2.0
//! of Hiroshima University and STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::{Depletion, Dual};

use super::card::{Card, JunctionCard};
use super::parameters::Sized;
use super::thermal::{Heat, nominal_gap};
use crate::common::InverseSize;
use crate::common::SMALL;
use crate::common::constants::{BOLTZMANN, CHARGE};

/// Exponent above which an exponential goes on as a line. No card gets near it.
const LARGEST: f64 = 230.0;

/// What does not depend on the temperature.
#[derive(Clone, Debug)]
pub(super) struct Junction {
    /// `js0` with the area, and `js0sw` with the perimeter.
    saturation: [f64; 2],
    /// `nj` and `njsw`.
    emission: [f64; 2],
    /// `xti` and `xti2`.
    powers: [f64; 2],
    /// `cisb`, `ctemp`, `cisbk`, `cvb` and `divx`.
    reverse: f64,
    growth: f64,
    leak: f64,
    slope: f64,
    shunt: f64,
    knee: f64,
    /// Band gap by the thermal voltage at the temperature of the parameters.
    gap: f64,
    /// Capacitances with their temperature coefficients.
    layers: [(Depletion, f64); 3],
}

/// The junction at one temperature, with the slopes by it.
#[derive(Clone, Debug)]
pub(super) struct Warm {
    forward: Dual<1>,
    reverse: Dual<1>,
    leak: f64,
    shunt: Dual<1>,
    /// Inverse of the thermal voltage times the emission coefficient, alone and
    /// times `cvb`.
    slopes: [Dual<1>; 2],
    /// Voltage from which the current grows by a line.
    knee: Dual<1>,
    layers: [(Depletion, Dual<1>); 3],
}

fn exponential(x: Dual<2>) -> Dual<2> {
    if x.value > LARGEST {
        let top = LARGEST.exp();
        return x.chain(top * (1.0 + x.value - LARGEST), top);
    }
    x.exp()
}

impl Junction {
    /// The junction of `end`, 0 for the source, with this area and perimeter, of
    /// which the gate has `width`.
    pub(super) fn new(
        card: &Card,
        p: &Sized,
        inverse: InverseSize,
        end: usize,
        [area, perimeter]: [f64; 2],
        width: f64,
    ) -> Self {
        let JunctionCard { scaled, plain } = &card.junctions[end];
        let [js0, js0sw, nj, cisbk, vdiffj] = scaled.each_ref().map(|value| value.at(inverse));
        let [njsw, xti, cj, cjsw, cjswg, mj, mjsw, mjswg, pb, pbsw, pbswg, ..] = *plain;
        let [.., xti2, cisb, cvb, ctemp, divx] = *plain;
        let growth = if end == 1 {
            [card.plain.tcjbd, card.plain.tcjbdsw, card.plain.tcjbdswg]
        } else {
            [card.plain.tcjbs, card.plain.tcjbssw, card.plain.tcjbsswg]
        };
        let layer = |farads: f64, potential: f64, grading: f64| {
            Depletion::new(farads.max(0.0), potential, grading, 0.0)
        };
        let at_gate = perimeter.min(width);
        Self {
            saturation: [area * js0, perimeter * js0sw],
            emission: [nj, njsw],
            powers: [xti, xti2],
            reverse: cisb,
            growth: ctemp,
            leak: cisbk,
            slope: cvb,
            shunt: divx,
            knee: vdiffj,
            gap: nominal_gap(p, card.nominal) * CHARGE / (BOLTZMANN * card.nominal),
            layers: [
                (layer(cj * area, pb, mj), growth[0]),
                (layer(cjsw * (perimeter - at_gate), pbsw, mjsw), growth[1]),
                (layer(cjswg * at_gate, pbswg, mjswg), growth[2]),
            ],
        }
    }

    /// The junction at the temperature of `heat`.
    pub(super) fn at(&self, heat: &Heat<1>) -> Warm {
        let [emission, side] = self.emission;
        let [forward, second] = self.powers.map(|power| {
            let grown = self.gap - heat.gap * heat.beta + power * heat.ratio.ln();
            self.saturation[0] * (grown / emission).exp()
                + self.saturation[1] * (grown / side).exp()
        });
        let slope = heat.beta / emission;
        let level = self.knee * heat.ratio.square() / (forward + SMALL) + 1.0;
        Warm {
            forward,
            reverse: second * self.reverse * ((heat.ratio - 1.0) * self.growth).exp(),
            leak: self.leak,
            shunt: self.shunt * second,
            slopes: [slope, slope * self.slope],
            knee: level.ln() / slope,
            layers: self.layers.each_ref().map(|(layer, growth)| {
                let factor = 1.0 + *growth * heat.rise;
                (layer.clone(), if factor.value < 0.0 { Dual::constant(0.0) } else { factor })
            }),
        }
    }
}

impl Warm {
    /// The current from the bulk by the voltage and the temperature, without
    /// `gmin`.
    pub(super) fn current(&self, volts: f64) -> Dual<2> {
        let [v, _] = Dual::variables([volts, 0.0]);
        let wide = |x: Dual<1>| x.lift::<2>([1]);
        let [slope, second] = self.slopes.map(wide);
        let (saturation, knee) = (wide(self.forward), wide(self.knee));
        let forward = if volts < knee.value {
            saturation * ((v * slope).exp() - 1.0)
        } else {
            let top = (knee * slope).exp();
            saturation * (top - 1.0 + slope * top * (v - knee))
        };
        let broken = exponential(-v * second) - 1.0;
        forward + (wide(self.reverse) + self.leak) * broken + wide(self.shunt) * v
    }

    /// The charge on the side of the bulk, by the same.
    pub(super) fn charge(&self, volts: f64) -> Dual<2> {
        let [v, _] = Dual::variables([volts, 0.0]);
        self.layers.iter().fold(Dual::constant(0.0), |sum, (layer, factor)| {
            sum + layer.charge(v) * factor.lift::<2>([1])
        })
    }

    /// Emission coefficient times the thermal voltage, and the critical voltage
    /// for the steps of the solver.
    pub(super) fn step(&self) -> [f64; 2] {
        let scale = 1.0 / self.slopes[0].value;
        let least = self.forward.value.max(1e-30);
        [scale, scale * (scale / (std::f64::consts::SQRT_2 * least)).ln()]
    }
}
