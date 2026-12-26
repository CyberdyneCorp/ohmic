#![doc = include_str!("../DESIGN.md")]

pub mod balance;
pub mod circuit;
pub mod orbit;
pub mod progress;
pub mod settings;
pub mod shooting;
mod sources;
pub mod spectrum;
mod tables;

use ohmic_base::{SimError, SimResult};
use ohmic_device::{AnalysisSpec, Circuit};
use ohmic_results::Run;

pub use circuit::{Continuation, PeriodicCircuit, Sample, Start};
pub use orbit::Orbit;
pub use settings::Tolerances;
pub use spectrum::{Grid, Instant, Product, Spectrum};

/// Whether [`run`] carries out this analysis.
#[must_use]
pub const fn handles(spec: &AnalysisSpec) -> bool {
    matches!(spec, AnalysisSpec::PeriodicSteadyState(_) | AnalysisSpec::HarmonicBalance(_))
}

/// Runs `.pss` or `.hb` and writes its tables to `run.sink`.
///
/// `.pss` makes `pss`, the waveforms over one period, and `pssfreq`, their
/// harmonics, and `pssinfo`, their quality. `.hb` makes `hb`, the harmonics or products, and for one tone
/// `hbtime`, the waveforms. Nothing is written before the solution is known, so
/// an analysis that fails leaves no table behind. The circuit is not changed.
pub fn run(circuit: &Circuit, spec: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
    match spec {
        AnalysisSpec::PeriodicSteadyState(request) => {
            let steady = shooting::solve(circuit, request, run)?;
            let orbit = &steady.orbit;
            let mut spectrum = orbit.harmonics(request.harmonics);
            if orbit.autonomous {
                spectrum.align(request.observed);
            }
            tables::waveforms(circuit, "pss", orbit, run)?;
            tables::spectrum(circuit, "pssfreq", &spectrum, run)?;
            tables::quality(circuit, &steady, run)
        }
        AnalysisSpec::HarmonicBalance(request) => {
            let balance::Balanced { mut spectrum, orbit } = balance::solve(circuit, request, run)?;
            if let Some(oscillation) = request.oscillator {
                spectrum.align(oscillation);
            }
            tables::spectrum(circuit, "hb", &spectrum, run)?;
            orbit.map_or(Ok(()), |orbit| tables::waveforms(circuit, "hbtime", &orbit, run))
        }
        other => {
            Err(SimError::Request(format!("`.{}` is not an analysis of a period", other.name())))
        }
    }
}
