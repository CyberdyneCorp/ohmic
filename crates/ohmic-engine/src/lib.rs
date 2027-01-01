//! Newton iteration, integration and circuit analyses.
//!
//! The engine solves `f(x) + dq(x)/dt = 0` for the devices of an
//! [`ohmic_device::Circuit`]. [`run`] runs any analysis. For many small circuits,
//! [`solve_operating_points`] solves the operating points together. Crates with
//! analyses of their own build them from the parts in [`toolkit`].

mod ac;
mod batch;
mod blocks;
mod breakpoints;
mod currents;
mod curvature;
mod dc;
mod disto;
mod eigen;
mod evaluate;
mod exact;
mod floating;
mod frequency;
mod integrate;
mod linear;
mod losses;
mod matrix;
mod mixed;
mod newton;
mod noise;
mod op;
mod options;
mod output;
mod pencil;
mod pseudo;
mod pz;
mod ratings;
mod records;
mod refined;
mod remarks;
mod rest;
mod sens;
mod snapshot;
mod solver;
mod sp;
mod stb;
mod stepper;
mod tf;
mod thermostat;
pub mod toolkit;
mod tran;

use ohmic_base::{SimError, SimResult, SimWarning};
use ohmic_device::{AnalysisSpec, Circuit, DcSweep, FrequencySweep};
use ohmic_results::{FilePart, Observer, Progress, Quantity, Run, TableInfo};

pub use batch::{
    DenseAnswers, DenseSolver, MAX_BATCH_EQUATIONS, OperatingPoint, check_batch,
    solve_operating_points, write_operating_point,
};
pub use dc::Recompile;
pub use records::{on_one_thread, uses_threads};
pub use tf::shares_between;
pub use tran::paused::{AfterStep, PausedTransient, Pauses, begin_transient, resume_transient};

/// Whether `.noise` over these frequencies has totals, which takes two of them.
#[must_use]
pub fn has_noise_totals(sweep: &FrequencySweep) -> bool {
    noise::frequencies(sweep).is_ok_and(|frequencies| frequencies.len() > 1)
}

/// Runs one analysis and streams its rows to `run.sink`.
///
/// Columns after the scale are every node voltage as `v(name)` and every
/// branch current as `i(name)`, in the order of the topology. The tables of
/// `.noise`, `.tf`, `.sens`, `.pz`, `.sp` and `.stb` instead hold their own results:
/// that of `.noise` has `onoise_spectrum` and `inoise_spectrum`, and a second
/// one with a single row holds `onoise_total` and `inoise_total`. The value of
/// an outer DC sweep follows the scale, as
/// [`ohmic_results::outer_sweep_name`] names it.
///
/// A table is begun once the first operating point is known, so an analysis
/// that fails before that leaves no table behind.
///
/// A DC sweep works on a copy, so `circuit` is the same afterwards even when
/// the sweep fails.
///
/// `run.observer` gets each warning once, even if many points give it.
pub fn run(circuit: &Circuit, spec: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
    validate(circuit)?;
    toolkit::require_noise(circuit, spec)?;
    let mut observer = Once::new(&mut *run.observer);
    let run = &mut Run { sink: &mut *run.sink, observer: &mut observer, cancel: run.cancel };
    match spec {
        AnalysisSpec::Op => op::run(circuit, run),
        AnalysisSpec::Dc(sweeps) => dc::run(circuit, sweeps, None, run),
        AnalysisSpec::Tran { step, stop, start, max_step, uic } => {
            let window = tran::Window::new(*step, *stop, *start, *max_step)?;
            tran::run(circuit, &window, *uic, run)
        }
        AnalysisSpec::Ac(sweep) => ac::run(circuit, sweep, run),
        AnalysisSpec::Noise { output, source, sweep, summary } => {
            noise::run(circuit, *output, source, sweep, *summary, run)
        }
        AnalysisSpec::TransferFunction { output, source } => tf::run(circuit, *output, source, run),
        AnalysisSpec::Sensitivity { output, sweep } => {
            sens::run(circuit, *output, sweep.as_ref(), run)
        }
        AnalysisSpec::PoleZero { input, output, drive, poles, zeros } => {
            let transfer = pz::Transfer { input: *input, output: *output, drive: *drive };
            pz::run(circuit, transfer, *poles, *zeros, run)
        }
        AnalysisSpec::Scattering { sweep, noise } => sp::run(circuit, sweep, *noise, run),
        AnalysisSpec::Distortion { sweep, ratio } => disto::run(circuit, sweep, *ratio, run),
        AnalysisSpec::Stability { source, sweep } => stb::run(circuit, source, sweep, run),
        // The enum may grow; an analysis added later must not pass unnoticed.
        other => Err(SimError::Request(format!("`.{}` is not supported", other.name()))),
    }
}

/// Runs a DC sweep of a circuit whose values depend on the temperature in ways
/// that only its netlist knows. `recompile` gives the circuit for each
/// temperature of the sweep.
pub fn run_dc_with(
    circuit: &Circuit,
    sweeps: &[DcSweep],
    recompile: &Recompile<'_>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    validate(circuit)?;
    let mut observer = Once::new(&mut *run.observer);
    let mut run = Run { sink: &mut *run.sink, observer: &mut observer, cancel: run.cancel };
    dc::run(circuit, sweeps, Some(recompile), &mut run)
}

/// Describes the table of a transient analysis before there is one, without the outputs that a
/// netlist derives from others.
#[must_use]
pub fn transient_table(circuit: &Circuit) -> TableInfo {
    output::table(circuit, "tran", false, Some(output::scale("time", Quantity::Time)))
}

/// Passes everything on, but each warning only once.
struct Once<'a> {
    observer: &'a mut dyn Observer,
    seen: Vec<SimWarning>,
}

impl<'a> Once<'a> {
    fn new(observer: &'a mut dyn Observer) -> Self {
        Self::after(observer, Vec::new())
    }

    /// For an analysis that goes on, with the warnings that it gave before.
    fn after(observer: &'a mut dyn Observer, seen: Vec<SimWarning>) -> Self {
        Self { observer, seen }
    }
}

impl Observer for Once<'_> {
    fn progress(&mut self, progress: &Progress) {
        self.observer.progress(progress);
    }

    fn warning(&mut self, warning: &SimWarning) {
        if !self.seen.contains(warning) {
            self.seen.push(warning.clone());
            self.observer.warning(warning);
        }
    }

    fn file(&mut self, part: &FilePart<'_>) -> Result<(), String> {
        self.observer.file(part)
    }
}

fn validate(circuit: &Circuit) -> SimResult<()> {
    if circuit.topology.unknowns.len() < 2 {
        return Err(SimError::Request("the circuit has no nodes besides ground".to_owned()));
    }
    options::validate(&circuit.options)
}
