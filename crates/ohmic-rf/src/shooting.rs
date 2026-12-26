//! Periodic steady state by shooting: `.pss`.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, PeriodicRequest};
use ohmic_results::Run;

use crate::orbit::Orbit;

/// Finds the steady state of a driven circuit, or of an oscillator together with
/// its frequency.
///
/// Whether the circuit is one or the other follows from its sources, as
/// [`PeriodicCircuit::is_autonomous`](crate::PeriodicCircuit::is_autonomous)
/// tells. Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn solve(
    _circuit: &Circuit,
    _request: &PeriodicRequest,
    _run: &mut Run<'_>,
) -> SimResult<Orbit> {
    Err(SimError::Request("`.pss` is not supported yet".to_owned()))
}
