#![doc = include_str!("../DESIGN.md")]

pub mod balance;
pub mod circuit;
mod gmres;
mod netlist;
pub mod noise;
pub mod orbit;
pub mod progress;
mod rounding;
pub mod settings;
pub mod shooting;
mod signals;
mod sources;
pub mod spectrum;
mod tables;
mod tuner;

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
    matches!(
        spec,
        AnalysisSpec::PeriodicSteadyState(_)
            | AnalysisSpec::HarmonicBalance(_)
            | AnalysisSpec::PeriodicNoise(_)
            | AnalysisSpec::ToneNoise(_)
            | AnalysisSpec::PeriodicAc(_)
            | AnalysisSpec::PeriodicTransfer(_)
            | AnalysisSpec::LoadPull(_)
            | AnalysisSpec::Envelope(_)
    )
}

/// Runs `.pss`, `.hb`, `.pnoise`, `.pac`, `.pxf`, `.loadpull` or `.env` and writes its tables to `run.sink`.
///
/// `.pss` makes `pss`, the waveforms over one period, `pssfreq`, their
/// harmonics, and `pssinfo`, their accuracy and stability. `.hb` makes `hb`, the
/// harmonics or products, for one tone `hbtime`, the waveforms, and `hberror`,
/// the estimated errors. `.pnoise` makes `pnoise`, the densities by frequency,
/// and `pnoiseinfo`, single values. `.pac` and `.pxf` make `pac` and `pxf`, small signals next to one
/// product, `pacharm` and `pxfharm`, the same for all, and `pacinfo` and `pxfinfo`, single values. `.loadpull` makes `loadpull`, the results by
/// impedance, and `loadpullinfo`, the best of them. `.env` makes `env`, the envelopes of one
/// product, `envharm`, those of all, `envfft`, the spectrum around the one, and `envinfo`, single
/// values. Nothing is written before the solution is known, so
/// an analysis that fails leaves no table behind. The circuit is not changed.
///
/// The text of an error is for the author of the netlist with `spec`, and may name its
/// statements. That of the solvers, such as [`balance::solve`], does not.
pub fn run(circuit: &Circuit, spec: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
    analyse(circuit, spec, run).map_err(|error| netlist::advise(error, spec))
}

fn analyse(circuit: &Circuit, spec: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
    ohmic_engine::toolkit::require_noise(circuit, spec)?;
    match spec {
        AnalysisSpec::PeriodicSteadyState(request) => {
            let steady = if settings::needs_balance(circuit) {
                balance::steady(circuit, request, run)?
            } else {
                shooting::solve(circuit, request, run)?
            };
            let orbit = &steady.orbit;
            let mut spectrum = orbit.harmonics(request.harmonics, run.cancel)?;
            if orbit.autonomous {
                spectrum.align(request.observed);
            }
            tables::waveforms(circuit, "pss", orbit, run)?;
            tables::spectrum(circuit, "pssfreq", &spectrum, run)?;
            tables::quality(circuit, &steady, run)
        }
        AnalysisSpec::HarmonicBalance(request) => {
            let balance::Balanced { mut spectrum, orbit, accuracy } =
                balance::solve(circuit, request, run)?;
            if let Some(oscillation) = request.oscillator {
                spectrum.align(oscillation);
            }
            let first = spectrum.products.iter().position(|&product| product == [1, 0]);
            let frequency = first.map_or(f64::NAN, |at| spectrum.frequencies[at]);
            tables::spectrum(circuit, "hb", &spectrum, run)?;
            if let Some(orbit) = orbit {
                tables::waveforms(circuit, "hbtime", &orbit, run)?;
            }
            tables::errors(circuit, frequency, accuracy.as_ref(), run)
        }
        AnalysisSpec::PeriodicNoise(request) => noise::run(circuit, request, run),
        AnalysisSpec::ToneNoise(request) => balance::noise::run(circuit, request, run),
        AnalysisSpec::PeriodicAc(request) => {
            balance::transfers::run_response(circuit, request, run)
        }
        AnalysisSpec::PeriodicTransfer(request) => {
            balance::transfers::run_transfer(circuit, request, run)
        }
        AnalysisSpec::LoadPull(request) => balance::pull::run(circuit, request, run),
        AnalysisSpec::Envelope(request) => balance::envelope::run(circuit, request, run),
        other => {
            Err(SimError::Request(format!("`.{}` is not an analysis of a period", other.name())))
        }
    }
}
