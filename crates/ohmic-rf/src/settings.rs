//! Tolerances and limits that both methods share.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, GateChargeModel, Options, Recall, UnknownKind};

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

    /// The error allowed for an unknown whose largest value is `size`.
    #[must_use]
    pub fn of_unknown(&self, kind: UnknownKind, size: f64) -> f64 {
        let floor = match kind {
            UnknownKind::Voltage | UnknownKind::Digital | UnknownKind::Number => self.voltage,
            UnknownKind::Current => self.current,
        };
        self.relative * size + floor
    }

    /// The error allowed in the equation of an unknown, where currents or
    /// voltages of the total size `flow` meet. The equation of a node sums
    /// currents, that of a branch voltages.
    #[must_use]
    pub fn of_equation(&self, kind: UnknownKind, flow: f64) -> f64 {
        let floor = match kind {
            UnknownKind::Voltage | UnknownKind::Digital | UnknownKind::Number => self.current,
            UnknownKind::Current => self.voltage,
        };
        self.relative * flow + floor
    }
}

/// The copy of a circuit that an analysis of a period works on.
///
/// Meyer's gate charge depends on the path of the voltages, so it need not
/// return to its start after a period. The copy uses the charge that depends on
/// the present voltages alone. Circuits with parts that have events are refused.
pub fn prepare(circuit: &Circuit) -> SimResult<Circuit> {
    if let Some(recall) = circuit.recalls().first() {
        return Err(SimError::Request(refusal(recall.as_ref())));
    }
    prepare_equations(circuit)
}

/// Why a model that remembers is refused.
fn refusal(recall: &dyn Recall) -> String {
    let name = recall.name();
    if recall.is_delay() {
        return format!(
            "`.pss` and `.pnoise` do not support `{name}`, whose model has an `absdelay`; `.hb` does"
        );
    }
    format!(
        "`.pss`, `.pnoise` and `.hb` do not support `{name}`, whose model remembers the past, \
         with events such as `cross` and `timer`, variables that keep their values, \
         `transition`, `slew`, `last_crossing` or an `absdelay` that changes; `.tran` does"
    )
}

/// [`prepare`] for a circuit whose devices may remember.
fn prepare_equations(circuit: &Circuit) -> SimResult<Circuit> {
    if let Some(events) = &circuit.events {
        let message = if events.is_linear() {
            "`.pss` and `.pnoise` do not support transmission lines; `.hb` does"
        } else {
            "`.pss`, `.pnoise` and `.hb` do not support digital parts, bridges and code models \
             that remember the past: `astate`, `delay`, `int` with limits, `memristor`, `oneshot`, \
             `seegen`, `square` and `triangle`"
        };
        return Err(SimError::Request(message.to_owned()));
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
/// lines and of delays: the frequency says all about them. Returns whether there are any.
pub fn prepare_balance(circuit: &Circuit) -> SimResult<(Circuit, bool)> {
    let recalls = circuit.recalls();
    if let Some(recall) = recalls.iter().find(|recall| !recall.is_delay()) {
        return Err(SimError::Request(refusal(recall.as_ref())));
    }
    let has_lines = circuit.events.as_ref().is_some_and(|events| events.is_linear());
    if !has_lines {
        return Ok((prepare_equations(circuit)?, !recalls.is_empty()));
    }
    Ok((prepare_equations(&Circuit { events: None, ..circuit.clone() })?, true))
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
    Err(SimError::Request(format!(
        "{points} points of a circuit with {} unknowns take too much memory; ask for fewer \
         points or harmonics",
        topology.unknowns.len() - 1
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floors_follow_the_unit() {
        let tolerances = Tolerances { relative: 0.1, voltage: 2.0, current: 3.0 };
        assert_eq!(tolerances.of_unknown(UnknownKind::Voltage, 10.0), 3.0);
        assert_eq!(tolerances.of_unknown(UnknownKind::Current, 10.0), 4.0);
        assert_eq!(tolerances.of_equation(UnknownKind::Voltage, 10.0), 4.0);
        assert_eq!(tolerances.of_equation(UnknownKind::Current, 10.0), 3.0);
    }
}
