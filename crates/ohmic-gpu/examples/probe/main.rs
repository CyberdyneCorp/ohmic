//! Checks on every GPU of this machine that double-float arithmetic stays exact, and that the
//! batch solver works. Run it and send back everything it prints:
//!
//! ```text
//! cargo run --release -p ohmic-gpu --example probe
//! ```
//!
//! The exit status is 0 when every GPU can be used, 1 when one cannot, and 2 when there is none.

mod strict_metal;

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use ohmic_base::CancelToken;
use ohmic_gpu::dense::{
    BatchSolver, DenseBatch, GpuSolver, GpuSolverOptions, MemberStatus, Processor,
};
use ohmic_gpu::probe::{ProbeReport, probe_module, probe_route};
use ohmic_gpu::shader::{Precision, Route};
use ohmic_gpu::{GpuAdapter, GpuContext, GpuResult, list_adapters};

/// Unknowns in each system of the solver check.
const SIZE: usize = 12;
/// Systems in the solver check.
const SYSTEMS: usize = 5000;

fn main() -> io::Result<ExitCode> {
    let mut out = io::stdout().lock();
    writeln!(out, "ohmic-gpu probe {}, wgpu 31", env!("CARGO_PKG_VERSION"))?;
    writeln!(out, "system: {} {}\n", std::env::consts::OS, std::env::consts::ARCH)?;
    let adapters = list_adapters();
    let (mut hardware, mut usable) = (0, 0);
    for (index, gpu) in adapters.iter().enumerate() {
        writeln!(out, "[{}] {}", index + 1, gpu.report)?;
        let passed = probe_adapter(&mut out, gpu)?;
        if gpu.report.is_software() {
            writeln!(out, "  RESULT: not a GPU; this says nothing about real hardware\n")?;
            continue;
        }
        hardware += 1;
        usable += usize::from(passed);
        let verdict = if passed { "PASS: this GPU can be used" } else { "FAIL" };
        writeln!(out, "  RESULT: {verdict}\n")?;
    }
    if hardware == 0 {
        writeln!(out, "No GPU found through Vulkan or Metal. Nothing was proved.")?;
        return Ok(ExitCode::from(2));
    }
    writeln!(out, "{usable} of {hardware} GPUs can be used.")?;
    Ok(if usable == hardware { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// Runs every check on one adapter. Returns whether the solvers can be used on it.
fn probe_adapter(out: &mut impl Write, gpu: &GpuAdapter) -> io::Result<bool> {
    let context = match GpuContext::open(gpu) {
        Ok(context) => Arc::new(context),
        Err(error) => {
            writeln!(out, "  FAIL  cannot open: {error}")?;
            return Ok(false);
        }
    };
    // Only the guarded route is needed. The others show what this driver does on its own.
    let plain = probe_route(&context, Route::Plain);
    report_route(out, "plain WGSL (for information)", plain)?;
    if gpu.report.backend == wgpu::Backend::Metal {
        report_strict_metal(out, &context)?;
    }
    let guarded = probe_route(&context, Route::Guarded);
    let mut usable = report_route(out, "guarded WGSL (required)", guarded)?;
    if gpu.report.float64 {
        usable &= check_solver(out, &context, Precision::Float64)?;
    }
    usable &= check_solver(out, &context, Precision::DoubleFloat)?;
    Ok(usable)
}

fn report_strict_metal(out: &mut impl Write, context: &GpuContext) -> io::Result<()> {
    let name = "pass-through MSL without fast maths (for information)";
    if !context.report().pass_through {
        return writeln!(out, "  SKIP  {name}: the device does not offer pass-through shaders");
    }
    match strict_metal::strict_source() {
        Ok(source) => {
            let module = strict_metal::compile(context.device(), source);
            report_route(out, name, probe_module(context, &module))?;
        }
        Err(error) => writeln!(out, "  FAIL  {name}: no translation: {error}")?,
    }
    Ok(())
}

/// Prints one line, and one more for each operation that went wrong.
fn report_route(
    out: &mut impl Write,
    name: &str,
    result: GpuResult<ProbeReport>,
) -> io::Result<bool> {
    match result {
        Ok(report) if report.passed() => {
            writeln!(out, "  PASS  {name}: every operation bit for bit")?;
            Ok(true)
        }
        Ok(report) => {
            writeln!(out, "  FAIL  {name}:")?;
            for operation in report.operations.iter().filter(|o| o.mismatches > 0) {
                writeln!(out, "          {operation}")?;
            }
            Ok(false)
        }
        Err(error) => {
            writeln!(out, "  FAIL  {name}: {error}")?;
            Ok(false)
        }
    }
}

/// Solves a batch and passes only if no answer had to be computed again on the CPU.
fn check_solver(
    out: &mut impl Write,
    context: &Arc<GpuContext>,
    precision: Precision,
) -> io::Result<bool> {
    let options = GpuSolverOptions { precision: Some(precision), ..Default::default() };
    let name = match precision {
        Precision::Float64 => "batch solver, 64-bit floats",
        Precision::DoubleFloat => "batch solver, double-float",
    };
    let started = Instant::now();
    let solution = networks().and_then(|batch| {
        GpuSolver::new(Arc::clone(context), options)?.solve(&batch, &CancelToken::default())
    });
    let solution = match solution {
        Ok(solution) => solution,
        Err(error) => {
            writeln!(out, "  FAIL  {name}: {error}")?;
            return Ok(false);
        }
    };
    let passed = solution.solved_by(Processor::Gpu) == SYSTEMS;
    let worst = solution.statuses().iter().fold(0.0f64, |worst, status| match status {
        MemberStatus::Solved { backward_error, .. } => worst.max(*backward_error),
        _ => f64::INFINITY,
    });
    writeln!(
        out,
        "  {}  {name}: {} of {SYSTEMS} systems verified, {} solved again on the CPU, worst \
         backward error {worst:.1e}, {:.0?} with compilation",
        if passed { "PASS" } else { "FAIL" },
        solution.solved_by(Processor::Gpu),
        solution.solved_by(Processor::Cpu),
        started.elapsed()
    )?;
    Ok(passed)
}

/// Resistor networks in which every node is tied to all others and to ground, from 1 µS to 1 S.
fn networks() -> GpuResult<DenseBatch> {
    let mut step = 0u32;
    let mut conductance = || {
        step += 1;
        // The golden ratio sequence covers the six decades evenly, the same on every machine.
        10f64.powf((f64::from(step) * 0.618_033_988_749_894_9).fract() * 6.0 - 6.0)
    };
    let mut matrices = vec![0.0; SIZE * SIZE * SYSTEMS];
    let mut currents = vec![0.0; SIZE * SYSTEMS];
    let (matrix_chunks, _) = matrices.as_chunks_mut::<{ SIZE * SIZE }>();
    let (current_chunks, _) = currents.as_chunks_mut::<SIZE>();
    for (g, i) in matrix_chunks.iter_mut().zip(current_chunks) {
        for a in 0..SIZE {
            g[a * SIZE + a] += conductance();
            i[a] = conductance();
            for b in 0..a {
                let between = conductance();
                g[a * SIZE + a] += between;
                g[b * SIZE + b] += between;
                g[a * SIZE + b] -= between;
                g[b * SIZE + a] -= between;
            }
        }
    }
    DenseBatch::new(SIZE, matrices, currents)
}
