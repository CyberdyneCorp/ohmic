//! The GPU solver.

use std::ops::Range;
use std::sync::Arc;

use ohmic_base::CancelToken;

use super::DEFAULT_BACKWARD_ERROR;
use super::batch::{BatchSolution, BatchSolver, DenseBatch, MemberStatus, Processor};
use super::cpu::solve_member;
use super::elimination::{Real, tiny_pivot};
use super::scaling::{Scaled, backward_error};
use super::split::{Budget, members_per_dispatch};
use crate::context::{GpuContext, Job, Kernel, Params};
use crate::df::Df32;
use crate::error::{GpuError, GpuResult};
use crate::probe::require_strict;
use crate::shader::{ELIMINATION_ENTRY, Precision, elimination_source};

/// Written before a dispatch, so that a kernel that never ran is not taken for a success.
const NOT_RUN: u32 = u32::MAX;

/// How a [`GpuSolver`] works.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuSolverOptions {
    /// The number format, or `None` for 64-bit floats where the device has them and double-float
    /// numbers elsewhere.
    pub precision: Option<Precision>,
    /// Largest componentwise backward error accepted from the GPU, and from the CPU after it.
    pub max_backward_error: f64,
    /// Memory for the systems of one dispatch.
    pub max_bytes_per_dispatch: u64,
    /// Multiply-subtract steps in one dispatch. Systems reset a GPU that works for about two
    /// seconds without a pause, and no driver tells how long a dispatch will take.
    pub max_operations_per_dispatch: u64,
}

impl Default for GpuSolverOptions {
    fn default() -> Self {
        Self {
            precision: None,
            max_backward_error: DEFAULT_BACKWARD_ERROR,
            max_bytes_per_dispatch: 64 << 20,
            max_operations_per_dispatch: 64 << 20,
        }
    }
}

/// Solves batches on a GPU, with every answer checked in `f64` on the CPU.
#[derive(Debug)]
pub struct GpuSolver {
    context: Arc<GpuContext>,
    kernel: Kernel,
    precision: Precision,
    options: GpuSolverOptions,
    device: String,
}

impl GpuSolver {
    /// Compiles the kernel. With double-float numbers it first proves that the device keeps them
    /// exact, and fails if it does not.
    pub fn new(context: Arc<GpuContext>, options: GpuSolverOptions) -> GpuResult<Self> {
        let native = context.report().float64;
        let precision = match options.precision {
            Some(Precision::Float64) if !native => {
                return Err(GpuError::Unsupported {
                    adapter: context.report().name.clone(),
                    missing: "64-bit floats in shaders".to_owned(),
                });
            }
            Some(precision) => precision,
            None if native => Precision::Float64,
            None => Precision::DoubleFloat,
        };
        if precision == Precision::DoubleFloat {
            require_strict(&context)?;
        }
        let kernel = context.kernel(&elimination_source(precision), ELIMINATION_ENTRY)?;
        let format = match precision {
            Precision::Float64 => "64-bit floats",
            Precision::DoubleFloat => "double-float numbers",
        };
        let device = format!("{} ({}), {format}", context.report().name, context.report().backend);
        Ok(Self { context, kernel, precision, options, device })
    }

    /// The number format in use.
    pub fn precision(&self) -> Precision {
        self.precision
    }

    fn solve_part<R: Real>(
        &self,
        batch: &DenseBatch,
        members: Range<usize>,
        solution: &mut BatchSolution,
    ) -> GpuResult<()> {
        let (n, count) = (batch.size(), members.len());
        let mut system = vec![R::from_f64(0.0); n * (n + 1) * count];
        let packed: Vec<Option<Vec<i32>>> = members
            .clone()
            .enumerate()
            .map(|(lane, member)| pack(batch.member(member), lane, count, &mut system))
            .collect();
        // The split keeps both counts within 32 bits.
        let params = Params {
            size: n as u32,
            count: count as u32,
            guard_key: 0,
            tiny_pivot: tiny_pivot::<R>(n),
        };
        let right_sides = n * n * count * size_of::<R>();
        let output = self.context.run(
            &self.kernel,
            &Job {
                params,
                data: bytemuck::cast_slice(&system),
                read_data: right_sides..size_of_val(system.as_slice()),
                results: bytemuck::cast_slice(&vec![NOT_RUN; count]),
            },
        )?;
        let answers: Vec<R> = bytemuck::pod_collect_to_vec(&output.data);
        let outcomes: Vec<u32> = bytemuck::pod_collect_to_vec(&output.results);
        for (lane, member) in members.enumerate() {
            let (a, b) = batch.member(member);
            let mut x: Vec<f64> =
                answers.iter().skip(lane).step_by(count).map(|v| v.to_f64()).collect();
            let limit = self.options.max_backward_error;
            let error = match &packed[lane] {
                Some(exponents) if outcomes[lane] == 0 => {
                    Scaled::restore(exponents, &mut x);
                    backward_error(a, b, &x)
                }
                _ => f64::INFINITY,
            };
            if error <= limit {
                let by = Processor::Gpu;
                solution.push(MemberStatus::Solved { by, backward_error: error }, &x);
            } else {
                // Singular, not finite, too inaccurate or never run: the CPU has the last word.
                let (status, x) = solve_member(a, b, limit);
                solution.push(status, &x);
            }
        }
        Ok(())
    }
}

/// Scales one system, writes it into its lane and returns the exponents that undo the scaling. A
/// system that is not finite has none and stays zero, which the kernel gives up on at once.
fn pack<R: Real>(
    (a, b): (&[f64], &[f64]),
    lane: usize,
    count: usize,
    system: &mut [R],
) -> Option<Vec<i32>> {
    if !a.iter().chain(b).all(|x| x.is_finite()) {
        return None;
    }
    let scaled = Scaled::new(a, b);
    let cells = scaled.a.iter().chain(&scaled.b);
    for (slot, &value) in system.iter_mut().skip(lane).step_by(count).zip(cells) {
        *slot = R::from_f64(value);
    }
    Some(scaled.into_exponents())
}

impl BatchSolver for GpuSolver {
    fn device(&self) -> &str {
        &self.device
    }

    fn solve(&self, batch: &DenseBatch, cancel: &CancelToken) -> GpuResult<BatchSolution> {
        let budget = Budget {
            bytes: self.options.max_bytes_per_dispatch,
            operations: self.options.max_operations_per_dispatch,
        };
        let part = members_per_dispatch(batch.size(), &self.context.report().limits, budget)?;
        let mut solution = BatchSolution::new(batch.size(), batch.count(), self.device.clone());
        for start in (0..batch.count()).step_by(part) {
            cancel.check().map_err(|_| GpuError::Cancelled)?;
            let members = start..batch.count().min(start + part);
            match self.precision {
                Precision::Float64 => self.solve_part::<f64>(batch, members, &mut solution)?,
                Precision::DoubleFloat => self.solve_part::<Df32>(batch, members, &mut solution)?,
            }
        }
        Ok(solution)
    }
}
