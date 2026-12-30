//! Tolerances and limits that both methods share.

use ohmic_base::{PeriodicFailure, PeriodicSize, SimResult};
use ohmic_device::{Circuit, GateChargeModel, Options, Recall, UnknownInfo, UnknownKind};

/// The tolerances inside a period as a share of those the user asks for.
///
/// The outer iteration sees the errors of the inner one as noise, and cannot
/// converge below it. Newton's method gains these digits in about one step.
pub const INNER_SHARE: f64 = 1e-3;

/// Most numbers that the samples of a period may hold, which is 2 GiB.
pub const MOST_VALUES: usize = 1 << 28;

/// How small an error has to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerances {
    /// Share of the value.
    pub relative: f64,
    /// Volts that never matter.
    pub voltage: f64,
    /// Amperes that never matter.
    pub current: f64,
}

impl Tolerances {
    /// Those of `.options`.
    #[must_use]
    pub const fn new(options: &Options) -> Self {
        Self { relative: options.reltol, voltage: options.vntol, current: options.abstol }
    }

    /// The error allowed for an unknown whose largest value is `most`.
    #[must_use]
    pub fn of_unknown(&self, info: &UnknownInfo, most: f64) -> f64 {
        let floor = match info.kind {
            UnknownKind::Voltage | UnknownKind::Digital | UnknownKind::Number => self.voltage,
            UnknownKind::Current => self.current,
        };
        self.relative * most + floor * info.size.value
    }

    /// The error allowed in the equation of an unknown, where currents or
    /// voltages of the total size `flow` meet. The equation of a node sums
    /// currents, that of a branch voltages.
    #[must_use]
    pub fn of_equation(&self, info: &UnknownInfo, flow: f64) -> f64 {
        let floor = match info.kind {
            UnknownKind::Voltage | UnknownKind::Digital | UnknownKind::Number => self.current,
            UnknownKind::Current => self.voltage,
        };
        self.relative * flow + floor * info.size.equation
    }
}

/// The copy of a circuit that an analysis of a period works on.
///
/// Meyer's gate charge depends on the path of the voltages, so it need not
/// return to its start after a period. The copy uses the charge that depends on
/// the present voltages alone. Circuits with parts that have events are refused.
pub fn prepare(circuit: &Circuit) -> SimResult<Circuit> {
    if let Some(recall) = circuit.recalls().first() {
        return Err(refusal(recall.as_ref()).into());
    }
    prepare_equations(circuit)
}

/// Why a model that remembers is refused.
fn refusal(recall: &dyn Recall) -> PeriodicFailure {
    let instance = recall.name().to_owned();
    if recall.is_delay() {
        PeriodicFailure::Delay { instance }
    } else {
        PeriodicFailure::Memory { instance }
    }
}

/// [`prepare`] for a circuit whose devices may remember.
fn prepare_equations(circuit: &Circuit) -> SimResult<Circuit> {
    if let Some(events) = &circuit.events {
        let is_linear = events.is_linear();
        let failure =
            if is_linear { PeriodicFailure::TransmissionLines } else { PeriodicFailure::Events };
        return Err(failure.into());
    }
    ohmic_engine::toolkit::forbid_frequency(circuit, "a periodic steady state")?;
    ohmic_engine::toolkit::validate(circuit)?;
    let mut copy = circuit.clone();
    if copy.options.gate_charge != GateChargeModel::Conserving {
        copy.options.gate_charge = GateChargeModel::Conserving;
        for batch in &mut copy.batches {
            batch.set_temperature(&copy.options)?;
        }
    }
    Ok(copy)
}

/// The same for harmonic balance, which has no use for the past of transmission
/// lines and of delays: the frequency says all about them.
pub fn prepare_balance(circuit: &Circuit) -> SimResult<Circuit> {
    let recalls = circuit.recalls();
    if let Some(recall) = recalls.iter().find(|recall| !recall.is_delay()) {
        return Err(refusal(recall.as_ref()).into());
    }
    if circuit.events.as_ref().is_some_and(|events| events.is_linear()) {
        return prepare_equations(&Circuit { events: None, ..circuit.clone() });
    }
    prepare_equations(circuit)
}

/// Whether only harmonic balance takes the circuit, because of transmission lines or delays.
#[must_use]
pub fn needs_balance(circuit: &Circuit) -> bool {
    let has_lines = circuit.events.as_ref().is_some_and(|events| events.is_linear());
    let has_events = circuit.events.is_some() && !has_lines;
    let recalls = circuit.recalls();
    let has_memory = recalls.iter().any(|recall| !recall.is_delay());
    !has_events && !has_memory && (has_lines || !recalls.is_empty())
}

/// The same circuit with the tolerances for steps inside a period.
#[must_use]
pub fn tightened(circuit: &Circuit) -> Circuit {
    let mut copy = circuit.clone();
    for tolerance in [&mut copy.options.reltol, &mut copy.options.vntol, &mut copy.options.abstol] {
        *tolerance *= INNER_SHARE;
    }
    copy
}

/// Fails when the samples of a period would take too much memory. Call it
/// before anything is allocated.
pub fn check_storage(circuit: &Circuit, points: usize) -> SimResult<()> {
    let topology = &circuit.topology;
    // Unknown, current, flow and charge; state twice; two derivatives.
    let each = 4 * topology.unknowns.len() + 2 * topology.states + 2 * topology.entries.len();
    if points.checked_mul(each).is_some_and(|values| values <= MOST_VALUES) {
        return Ok(());
    }
    let unknowns = topology.unknowns.len() - 1;
    Err(PeriodicFailure::TooLarge(PeriodicSize::Waveforms { points, unknowns }).into())
}

#[cfg(test)]
mod tests {
    use ohmic_device::UnknownSize;

    use super::*;

    #[test]
    fn floors_follow_the_unit() {
        let tolerances = Tolerances { relative: 0.1, voltage: 2.0, current: 3.0 };
        let mut node = UnknownInfo::new("a".to_owned(), UnknownKind::Voltage);
        let branch = UnknownInfo::new("v1".to_owned(), UnknownKind::Current);
        assert_eq!(tolerances.of_unknown(&node, 10.0), 3.0);
        assert_eq!(tolerances.of_unknown(&branch, 10.0), 4.0);
        assert_eq!(tolerances.of_equation(&node, 10.0), 4.0);
        assert_eq!(tolerances.of_equation(&branch, 10.0), 3.0);
        node.size = UnknownSize { value: 0.5, equation: 0.25 };
        assert_eq!(tolerances.of_unknown(&node, 10.0), 2.0);
        assert_eq!(tolerances.of_equation(&node, 10.0), 1.75);
    }
}
