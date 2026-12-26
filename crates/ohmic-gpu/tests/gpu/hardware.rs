//! Checks on every real GPU of this machine. Without one they report a skip.

use std::io::Write;
use std::sync::Arc;

use crate::amplifier::{AMPLIFIER_MATRIX, AMPLIFIER_SIDE};
use ohmic_base::CancelToken;
use ohmic_gpu::dense::{
    BatchSolution, BatchSolver, CpuSolver, DEFAULT_BACKWARD_ERROR, DenseBatch, GpuSolver,
    GpuSolverOptions, MemberStatus, Processor,
};
use ohmic_gpu::probe::probe_route;
use ohmic_gpu::shader::{Precision, Route};
use ohmic_gpu::{GpuContext, list_adapters};

/// Every hardware GPU, opened. The test runner hides what a passing test prints, so a skip is
/// written past it, straight to standard error.
fn gpus(test: &str) -> Vec<Arc<GpuContext>> {
    let mut adapters = list_adapters();
    adapters.retain(|gpu| !gpu.report.is_software());
    if adapters.is_empty() {
        let mut stderr = std::io::stderr();
        writeln!(stderr, "skipped: {test}: no GPU found through Vulkan or Metal").unwrap();
    }
    adapters.iter().map(|gpu| Arc::new(GpuContext::open(gpu).unwrap())).collect()
}

/// Every number format this GPU has.
fn formats(gpu: &GpuContext) -> Vec<Precision> {
    let mut formats = vec![Precision::DoubleFloat];
    if gpu.report().float64 {
        formats.push(Precision::Float64);
    }
    formats
}

/// Conductance networks between `10^-decades` and 1 S, where every node is tied to all others and
/// to ground. The last node is held at 1 V by a source when there are three unknowns or more.
fn networks(size: usize, count: usize, decades: f64) -> DenseBatch {
    let mut step = 0u32;
    let mut conductance = || {
        step += 1;
        // The golden ratio sequence covers the decades evenly, the same on every machine.
        let position = (f64::from(step) * 0.618_033_988_749_894_9).fract();
        10f64.powf((position - 1.0) * decades)
    };
    let (mut matrices, mut sides) = (Vec::new(), Vec::new());
    let nodes = if size > 2 { size - 1 } else { size };
    for _ in 0..count {
        let mut a = vec![0.0; size * size];
        let mut b = vec![0.0; size];
        for i in 0..nodes {
            a[i * size + i] += conductance();
            b[i] = conductance();
            for j in 0..i {
                let g = conductance();
                a[i * size + i] += g;
                a[j * size + j] += g;
                a[i * size + j] -= g;
                a[j * size + i] -= g;
            }
        }
        if nodes < size {
            // The current of the source, and the equation v = 1.
            a[(nodes - 1) * size + nodes] = 1.0;
            a[nodes * size + nodes - 1] = 1.0;
            b[nodes] = 1.0;
        }
        matrices.append(&mut a);
        sides.append(&mut b);
    }
    DenseBatch::new(size, matrices, sides).unwrap()
}

fn solve(gpu: &Arc<GpuContext>, options: GpuSolverOptions, batch: &DenseBatch) -> BatchSolution {
    let solver = GpuSolver::new(Arc::clone(gpu), options).unwrap();
    solver.solve(batch, &CancelToken::default()).unwrap()
}

#[test]
fn guarded_arithmetic_is_exact_on_real_gpus() {
    for gpu in gpus("guarded arithmetic") {
        let report = probe_route(&gpu, Route::Guarded).unwrap();
        assert!(report.passed(), "{}: {:?}", gpu.report().name, report.first_failure());
    }
}

/// Counting only answers of the GPU itself keeps the CPU from hiding a broken shader.
#[test]
fn real_gpus_solve_every_size_without_help() {
    for gpu in gpus("sizes") {
        for precision in formats(&gpu) {
            let options = GpuSolverOptions { precision: Some(precision), ..Default::default() };
            for size in [1, 2, 3, 5, 8, 13, 24, 40, 64] {
                let batch = networks(size, 300, 6.0);
                let solution = solve(&gpu, options, &batch);
                let name = &gpu.report().name;
                assert_eq!(
                    solution.solved_by(Processor::Gpu),
                    batch.count(),
                    "{name}, {precision:?}, {size} unknowns"
                );
            }
        }
    }
}

#[test]
fn real_gpus_agree_with_the_cpu() {
    let batch = networks(9, 1000, 6.0);
    let want = CpuSolver::default().solve(&batch, &CancelToken::default()).unwrap();
    for gpu in gpus("agreement with the CPU") {
        for precision in formats(&gpu) {
            // Several dispatches, the last of them smaller.
            let options = GpuSolverOptions {
                precision: Some(precision),
                max_bytes_per_dispatch: 90 * 8 * 300,
                ..Default::default()
            };
            let got = solve(&gpu, options, &batch);
            for member in 0..batch.count() {
                let pairs = got.values(member).unwrap().iter().zip(want.values(member).unwrap());
                for (got, want) in pairs {
                    let name = &gpu.report().name;
                    assert!(
                        (got - want).abs() <= 1e-8 * want.abs(),
                        "{name}, {precision:?}, system {member}: {got} instead of {want}"
                    );
                }
            }
        }
    }
}

/// In a circuit that iterates, the nodes that sources hold do not move at all.
#[test]
fn real_gpus_correct_the_noise_of_unknowns_that_are_zero() {
    let (matrix, side) = (AMPLIFIER_MATRIX, AMPLIFIER_SIDE);
    let batch = DenseBatch::new(side.len(), matrix.repeat(100), side.repeat(100)).unwrap();
    let cpu = CpuSolver::default().solve(&batch, &CancelToken::default()).unwrap();
    assert_eq!(cpu.values(0).unwrap()[0], 0.0);
    for gpu in gpus("noise") {
        for precision in formats(&gpu) {
            let options = GpuSolverOptions { precision: Some(precision), ..Default::default() };
            let solution = solve(&gpu, options, &batch);
            assert_eq!(solution.solved_by(Processor::Gpu), 100, "{precision:?}");
            assert!((0..100).all(|member| solution.values(member).unwrap()[0] == 0.0));
        }
    }
}

#[test]
fn real_gpus_leave_hopeless_systems_to_the_cpu() {
    let (n, count) = (4, 200);
    let good = networks(n, count, 12.0);
    let (mut matrices, mut sides) = (Vec::new(), Vec::new());
    for member in 0..count {
        let (a, b) = good.member(member);
        matrices.extend_from_slice(a);
        sides.extend_from_slice(b);
    }
    matrices[7 * n * n..8 * n * n].fill(1.0);
    matrices[9 * n * n] = f64::NAN;
    let batch = DenseBatch::new(n, matrices, sides).unwrap();
    for gpu in gpus("hopeless systems") {
        for precision in formats(&gpu) {
            let options = GpuSolverOptions { precision: Some(precision), ..Default::default() };
            let solution = solve(&gpu, options, &batch);
            for (member, status) in solution.statuses().iter().enumerate() {
                match (member, status) {
                    (7, MemberStatus::Singular { .. }) | (9, MemberStatus::NonFinite) => {}
                    (_, MemberStatus::Solved { backward_error, .. })
                        if ![7, 9].contains(&member) =>
                    {
                        assert!(*backward_error <= DEFAULT_BACKWARD_ERROR);
                    }
                    other => panic!("{}, {precision:?}: {other:?}", gpu.report().name),
                }
            }
        }
    }
}
