//! Steady state by harmonic balance: `.hb`.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{BalanceRequest, Circuit};
use ohmic_results::Run;

use crate::orbit::Orbit;
use crate::spectrum::Spectrum;

/// What harmonic balance finds.
#[derive(Clone, Debug, PartialEq)]
pub struct Balanced {
    /// The amplitudes of all products.
    pub spectrum: Spectrum,
    /// The waveforms, if there is a single tone.
    pub orbit: Option<Orbit>,
}

/// Finds the steady state for one tone or two, or that of an oscillator together
/// with its frequency when the request says what shows the oscillation.
///
/// Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn solve(
    _circuit: &Circuit,
    _request: &BalanceRequest,
    _run: &mut Run<'_>,
) -> SimResult<Balanced> {
    Err(SimError::Request("`.hb` is not supported yet".to_owned()))
}
