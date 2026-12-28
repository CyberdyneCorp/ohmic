//! Depletion of a gate of polysilicon.
//!
//! Derived from `b3ld.c` of BSIM3 3.3.0 and `b4ld.c` (`BSIM4polyDepletion`) of
//! BSIM4 4.8.3 of the UC Berkeley BSIM Research Group, and changed; see
//! `NOTICE.md`.

use ohmic_models::kit::Dual;

/// Band bending in the gate stops near this voltage, the band gap.
const GAP: f64 = 1.12;

/// What the gate needs of its material and of the oxide.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Polysilicon {
    /// Gate voltage above which the gate depletes.
    pub(crate) onset: f64,
    /// Doping in cm⁻³. The gate only depletes for one between 1e18 and 1e25.
    pub(crate) doping: f64,
    /// Elementary charge as rounded in the original, times the permittivity.
    pub(crate) charge: f64,
    /// Capacitance of the oxide in F/m².
    pub(crate) capacitance: f64,
}

impl Polysilicon {
    /// The gate voltage without the part that the depleted gate takes.
    pub(crate) fn effective<const N: usize>(&self, gate: Dual<N>) -> Dual<N> {
        let depletes = self.doping > 1e18 && self.doping < 1e25 && self.charge != 0.0;
        if !depletes || gate.value <= self.onset {
            return gate;
        }
        let scale = 1e6 * self.charge * self.doping / (self.capacitance * self.capacitance);
        let above = gate.value - self.onset;
        let root = (1.0 + 2.0 * above / scale).sqrt();
        let field = 2.0 * above / (root + 1.0);
        let bending = 0.5 * field * field / scale;
        let distance = GAP - bending - 0.05;
        let smooth = (distance * distance + 0.224).sqrt();
        let drop = GAP - 0.5 * (distance + smooth);
        gate.chain(gate.value - drop, 1.0 - (0.5 - 0.5 / root) * (1.0 + distance / smooth))
    }

    /// The same for a gate of any doping whose bands bend by the band gap at
    /// most, without a smooth transition.
    pub(crate) fn effective_with_sharp_limit<const N: usize>(&self, gate: Dual<N>) -> Dual<N> {
        if self.doping <= 0.0 || gate.value <= self.onset {
            return gate;
        }
        let scale = 1e6 * self.charge * self.doping / (self.capacitance * self.capacitance);
        let above = gate.value - self.onset;
        let root = (1.0 + 2.0 * above / scale).sqrt();
        let field = 2.0 * above / (root + 1.0);
        if 0.5 * field * field / scale < GAP {
            gate.chain(self.onset + field, 1.0 / root)
        } else {
            gate - GAP
        }
    }
}
