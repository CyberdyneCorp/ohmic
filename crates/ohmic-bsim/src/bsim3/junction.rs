//! The junctions from bulk to drain and source.
//!
//! Derived from `b3temp.c` and `b3ld.c` of BSIM3 3.3.0 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::{Depletion, Dual, Heating};

use super::card::{JunctionCard, JunctionPart};
use super::diffusion::Region;
use super::size::saturation_growth;
use crate::common::{Notes, constants::BOLTZMANN_VOLTAGE};

/// Exponent above which a junction without `ijth` continues along the tangent,
/// so that no bias overflows.
const LARGEST: f64 = 150.0;

/// `kT/q` at 27 °C in volts, which the junctions of 3.0 have at every temperature.
const ROOM: f64 = 0.025_864_906;

/// Exponent below which `exp(x) - 1` is -1 to the last bit.
const BLOCKED: f64 = -40.0;

/// `exp(x) - 1`, at once for the junction without voltage and the blocked one,
/// where most junctions of a logic circuit are.
fn growth(x: f64) -> f64 {
    if x < BLOCKED {
        -1.0
    } else if x == 0.0 {
        0.0
    } else {
        x.exp_m1()
    }
}

/// One junction at its temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct Junction {
    saturation: f64,
    /// Emission coefficient times `kT/q`.
    scale: f64,
    /// Voltage above which the current grows along a line.
    knee: f64,
    /// Bottom, edge, and edge at the gate.
    layers: [Depletion; 3],
}

impl JunctionCard {
    /// Tells which values of the card are replaced.
    pub(super) fn limited(&self, notes: &mut Notes) {
        let parts = [("pb", self.bottom), ("pbsw", self.edge), ("pbswg", self.gate_edge)];
        for (name, part) in parts {
            notes.compare(name, part.potential, part.potential.max(0.1));
        }
        for (name, density) in [("js", self.saturation), ("jsw", self.edge_saturation)] {
            notes.compare(name, density, density.max(0.0));
        }
    }
}

impl JunctionPart {
    fn layer(&self, size: f64, rise: f64) -> Depletion {
        let growth = (1.0 + self.capacitance_slope * rise).max(0.0);
        // The potential counts as at least 0.1 V, and hot as at least 0.01 V.
        let potential = (self.potential.max(0.1) - self.potential_slope * rise).max(0.01);
        Depletion::new(self.capacitance * growth * size, potential, self.grading, 0.0)
    }
}

impl Junction {
    /// The junction of `region`, whose size follows from `method` (`acm`).
    pub(super) fn new(card: &JunctionCard, method: i32, region: &Region, heating: Heating) -> Self {
        let growth = if card.follows_temperature {
            saturation_growth(heating, card.emission, card.exponent)
        } else {
            1.0
        };
        let density = |amperes: f64| (amperes * growth).max(0.0);
        let densities = [card.saturation, card.edge_saturation].map(density);
        let saturation = region.saturation(method, densities);
        let scale = if card.follows_temperature {
            BOLTZMANN_VOLTAGE * heating.actual * card.emission
        } else {
            ROOM
        };
        let largest =
            if card.largest > 0.0 { (card.largest / saturation).ln_1p() } else { LARGEST };
        let rise = heating.rise();
        Self {
            saturation,
            scale,
            knee: card.tangent.unwrap_or(scale * largest),
            layers: [
                card.bottom.layer(region.area, rise),
                card.edge.layer(region.edge, rise),
                card.gate_edge.layer(region.gate_edge, rise),
            ],
        }
    }

    /// The current at `v` from bulk to the end.
    pub(super) fn current(&self, v: f64, gmin: f64) -> Dual<1> {
        let [v] = Dual::variables([v]);
        let leak = v * gmin;
        if self.saturation <= 0.0 {
            return leak;
        }
        let growth = growth(v.value.min(self.knee) / self.scale);
        let slope = self.saturation * (growth + 1.0) / self.scale;
        let past = (v.value - self.knee).max(0.0);
        leak + v.chain(self.saturation * growth + slope * past, slope)
    }

    /// The charge at `v`.
    pub(super) fn charge(&self, v: f64) -> Dual<1> {
        let [v] = Dual::variables([v]);
        let [bottom, edge, gate_edge] = &self.layers;
        bottom.charge(v) + edge.charge(v) + gate_edge.charge(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_ways_give_the_same_bits() {
        for x in [-1e300, -1e3, -40.1, -40.0, -39.9, -1.0, 0.0, 1.0, 40.0] {
            assert_eq!(growth(x).to_bits(), x.exp_m1().to_bits(), "{x}");
        }
    }
}
