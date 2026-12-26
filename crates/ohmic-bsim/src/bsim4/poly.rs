//! Depletion of a gate of polysilicon.
//!
//! Derived from `b4ld.c` (`BSIM4polyDepletion`) of BSIM4 4.8.3 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::{CHARGE, Dual};

/// Band bending in the gate stops near this voltage, the band gap.
const GAP: f64 = 1.12;

/// The gate voltage without the part that the depleted gate takes.
///
/// `onset` is the voltage of an undepleted gate, `doping` that of the gate in
/// cm⁻³, `permittivity` its own (F/m) and `capacitance` that of the oxide (F/m²).
pub(super) fn effective_gate<const N: usize>(
    gate: Dual<N>,
    onset: f64,
    doping: f64,
    permittivity: f64,
    capacitance: f64,
) -> Dual<N> {
    let depletes = doping > 1e18 && doping < 1e25 && permittivity != 0.0;
    if !depletes || gate.value <= onset {
        return gate;
    }
    let scale = 1e6 * CHARGE * permittivity * doping / (capacitance * capacitance);
    let above = gate.value - onset;
    let root = (1.0 + 2.0 * above / scale).sqrt();
    let field = 2.0 * above / (root + 1.0);
    let bending = 0.5 * field * field / scale;
    let distance = GAP - bending - 0.05;
    let smooth = (distance * distance + 0.224).sqrt();
    let drop = GAP - 0.5 * (distance + smooth);
    gate.chain(gate.value - drop, 1.0 - (0.5 - 0.5 / root) * (1.0 + distance / smooth))
}
