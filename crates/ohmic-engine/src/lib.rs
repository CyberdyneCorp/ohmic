//! Newton iteration, integration and circuit analyses.
//!
//! The engine solves `f(x) + dq(x)/dt = 0` for the devices of an
//! [`ohmic_device::Circuit`]. [`run`] is the only entry point.

mod ac;
mod breakpoints;
mod dc;
mod evaluate;
mod frequency;
mod integrate;
mod matrix;
mod newton;
mod noise;
mod op;
mod options;
mod output;
mod pseudo;
mod solver;
mod stepper;
mod tran;

use ohmic_base::{SimError, SimResult};
use ohmic_device::{AnalysisSpec, Circuit};
use ohmic_results::Run;

/// Runs one analysis and streams its rows to `run.sink`.
///
/// Columns after the scale are every node voltage as `v(name)` and every
/// branch current as `i(name)`, in the order of the topology. A noise table
/// instead holds `onoise_spectrum` and `inoise_spectrum`, and a second one with
/// a single row holds `onoise_total` and `inoise_total`. The value of an outer
/// DC sweep follows the scale, as [`ohmic_results::outer_sweep_name`] names it.
///
/// A table is begun once the first operating point is known, so an analysis
/// that fails before that leaves no table behind.
///
/// A DC sweep works on a copy, so `circuit` is the same afterwards even when
/// the sweep fails.
pub fn run(circuit: &mut Circuit, spec: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
    if circuit.topology.unknowns.len() < 2 {
        return Err(SimError::Request("the circuit has no nodes besides ground".to_owned()));
    }
    options::validate(&circuit.options)?;
    match spec {
        AnalysisSpec::Op => op::run(circuit, run),
        AnalysisSpec::Dc(sweeps) => dc::run(circuit, sweeps, run),
        AnalysisSpec::Tran { step, stop, start, max_step, uic } => {
            let window = tran::Window::new(*step, *stop, *start, *max_step)?;
            tran::run(circuit, &window, *uic, run)
        }
        AnalysisSpec::Ac(sweep) => ac::run(circuit, sweep, run),
        AnalysisSpec::Noise { output, source, sweep } => {
            noise::run(circuit, *output, source, sweep, run)
        }
        // The enum may grow; an analysis added later must not pass unnoticed.
        other => Err(SimError::Request(format!("`.{}` is not supported", other.name()))),
    }
}
