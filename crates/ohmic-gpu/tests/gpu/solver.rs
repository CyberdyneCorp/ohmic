//! The solver on wgpu's no-op backend, which checks every call and copies buffers, but never runs
//! a shader. It plays a GPU that returns garbage.

use std::sync::Arc;

use crate::strict_metal;
use ohmic_base::CancelToken;
use ohmic_gpu::dense::{
    BatchSolver, CpuSolver, DenseBatch, GpuSolver, GpuSolverOptions, MemberStatus, Processor,
};
use ohmic_gpu::probe::{probe_module, probe_route};
use ohmic_gpu::shader::{Precision, Route};
use ohmic_gpu::{GpuContext, GpuError};
use wgpu::{Device, DeviceDescriptor, Features};

fn context(required_features: Features) -> Arc<GpuContext> {
    let descriptor = DeviceDescriptor { required_features, ..Default::default() };
    let (device, queue) = Device::noop(&descriptor);
    Arc::new(GpuContext::from_device(device, queue).unwrap())
}

/// Tridiagonal ladder networks, one of them singular and one not finite.
fn ladders(count: usize) -> DenseBatch {
    let n = 3;
    let (mut matrices, mut sides) = (Vec::new(), Vec::new());
    for m in 0..count {
        let g = 1.0 + m as f64;
        matrices.extend([2.0 * g, -g, 0.0, -g, 2.0 * g, -g, 0.0, -g, 2.0 * g]);
        sides.extend([1.0, 0.0, m as f64]);
    }
    matrices[9..18].fill(1.0);
    matrices[18] = f64::INFINITY;
    DenseBatch::new(n, matrices, sides).unwrap()
}

#[test]
fn the_no_op_device_counts_as_software() {
    assert!(context(Features::empty()).report().is_software());
}

#[test]
fn garbage_from_the_gpu_is_found_and_solved_on_the_cpu() {
    let batch = ladders(40);
    let cancel = CancelToken::default();
    // 7 systems a dispatch: 3 unknowns take 96 bytes each.
    let options = GpuSolverOptions { max_bytes_per_dispatch: 700, ..Default::default() };
    let solver = GpuSolver::new(context(Features::SHADER_F64), options).unwrap();
    assert_eq!(solver.precision(), Precision::Float64);
    let got = solver.solve(&batch, &cancel).unwrap();
    let want = CpuSolver::default().solve(&batch, &cancel).unwrap();
    assert_eq!(got.statuses(), want.statuses());
    assert!((0..40).all(|m| got.values(m) == want.values(m)));
    assert_eq!((got.solved_by(Processor::Gpu), got.solved_by(Processor::Cpu)), (0, 38));
    assert!(matches!(got.statuses()[1], MemberStatus::Singular { .. }));
    assert_eq!(got.statuses()[2], MemberStatus::NonFinite);
}

#[test]
fn a_device_that_fails_the_probe_is_refused() {
    let gpu = context(Features::empty());
    assert!(!probe_route(&gpu, Route::Guarded).unwrap().passed());
    let error = GpuSolver::new(gpu, GpuSolverOptions::default()).unwrap_err();
    assert!(matches!(error, GpuError::NotStrict { .. }), "{error}");
}

#[test]
fn missing_float64_is_an_error_when_asked_for() {
    let options = GpuSolverOptions { precision: Some(Precision::Float64), ..Default::default() };
    let error = GpuSolver::new(context(Features::empty()), options).unwrap_err();
    assert!(matches!(error, GpuError::Unsupported { .. }), "{error}");
}

#[test]
fn limits_and_cancellation_stop_a_batch() {
    let batch = ladders(3);
    let gpu = context(Features::SHADER_F64);
    let options = GpuSolverOptions { max_operations_per_dispatch: 5, ..Default::default() };
    let small = GpuSolver::new(Arc::clone(&gpu), options).unwrap();
    let error = small.solve(&batch, &CancelToken::default()).unwrap_err();
    assert!(matches!(error, GpuError::TooLarge { size: 3, .. }), "{error}");
    let cancel = CancelToken::default();
    cancel.cancel();
    let solver = GpuSolver::new(gpu, GpuSolverOptions::default()).unwrap();
    assert_eq!(solver.solve(&batch, &cancel).unwrap_err(), GpuError::Cancelled);
}

/// The no-op backend takes no pass-through shader at all, so this only shows that a refused
/// module ends as an error. The route itself runs on Metal alone.
#[test]
fn a_refused_pass_through_module_is_an_error() {
    let gpu = context(Features::PASSTHROUGH_SHADERS);
    let module = strict_metal::compile(gpu.device(), strict_metal::strict_source().unwrap());
    let error = probe_module(&gpu, &module).unwrap_err();
    assert!(error.to_string().contains("not contain any code compatible"), "{error}");
}
