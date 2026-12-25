//! Newton iteration, integration and circuit analyses.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{AnalysisSpec, Circuit};
use ohmic_results::Run;

/// Runs one analysis and streams its rows to `run.sink`.
///
/// Columns after the scale are every node voltage as `v(name)` and every
/// branch current as `i(name)`, in the order of the topology.
///
/// A DC sweep changes `circuit` while it runs and restores it afterwards.
pub fn run(_circuit: &mut Circuit, spec: &AnalysisSpec, _run: &mut Run<'_>) -> SimResult<()> {
    Err(SimError::Request(format!("`.{}` is not implemented yet", spec.name())))
}
