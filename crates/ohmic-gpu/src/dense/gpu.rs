//! The GPU solver.

use std::ops::Range;
use std::sync::Arc;

use ohmic_base::CancelToken;

use super::DEFAULT_BACKWARD_ERROR;
use super::batch::{BatchSolution, BatchSolver, DenseBatch, MemberStatus, Processor};
use super::cpu::solve_member;
use super::elimination::{Real, tiny_pivot};
use super::refine::{Answer, MAX_REFINEMENTS};
use super::scaling::{Scaled, residual};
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

    /// Solves the systems in one dispatch. There is no answer for one that is not finite, that
    /// the kernel gave up on or that it never reached.
    fn dispatch<R: Real>(&self, systems: &[System<'_>]) -> GpuResult<Vec<Option<Vec<f64>>>> {
        let (n, count) = (systems[0].1.len(), systems.len());
        let mut cells = vec![R::from_f64(0.0); n * (n + 1) * count];
        let packed: Vec<Option<Vec<i32>>> = systems
            .iter()
            .enumerate()
            .map(|(lane, &system)| pack(system, lane, count, &mut cells))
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
                data: bytemuck::cast_slice(&cells),
                read_data: right_sides..size_of_val(cells.as_slice()),
                results: bytemuck::cast_slice(&vec![NOT_RUN; count]),
            },
        )?;
        let answers: Vec<R> = bytemuck::pod_collect_to_vec(&output.data);
        let outcomes: Vec<u32> = bytemuck::pod_collect_to_vec(&output.results);
        let unpack = |(lane, exponents): (usize, Option<Vec<i32>>)| {
            let exponents = exponents.filter(|_| outcomes[lane] == 0)?;
            let mut x: Vec<f64> =
                answers.iter().skip(lane).step_by(count).map(|v| v.to_f64()).collect();
            Scaled::restore(&exponents, &mut x);
            Some(x)
        };
        Ok(packed.into_iter().enumerate().map(unpack).collect())
    }

    /// Solves the systems, checks the answers and corrects those that need it.
    fn solve_part<R: Real>(
        &self,
        batch: &DenseBatch,
        members: Range<usize>,
        solution: &mut BatchSolution,
    ) -> GpuResult<()> {
        let limit = self.options.max_backward_error;
        let systems: Vec<System<'_>> = members.map(|member| batch.member(member)).collect();
        let first = self.dispatch::<R>(&systems)?;
        let mut answers: Vec<Option<Answer>> = first
            .into_iter()
            .zip(&systems)
            .map(|(x, (a, b))| Some(Answer::new(a, b, x?)))
            .collect();
        let is_poor = |answer: &Option<Answer>| {
            answer.as_ref().is_some_and(|answer| answer.error > limit && answer.error.is_finite())
        };
        let mut poor: Vec<usize> = (0..systems.len()).filter(|&at| is_poor(&answers[at])).collect();
        for _ in 0..MAX_REFINEMENTS {
            if poor.is_empty() {
                break;
            }
            poor = self.correct::<R>(&systems, &mut answers, poor)?;
        }
        for (answer, (a, b)) in answers.into_iter().zip(systems) {
            match answer.filter(|answer| answer.error <= limit) {
                Some(Answer { x, error }) => {
                    let by = Processor::Gpu;
                    solution.push(MemberStatus::Solved { by, backward_error: error }, &x);
                }
                // Singular, not finite, too inaccurate or never run: the CPU has the last word.
                None => {
                    let (status, x) = solve_member(a, b, limit);
                    solution.push(status, &x);
                }
            }
        }
        Ok(())
    }

    /// Corrects the answers at the places `poor` once, and returns the places where another
    /// correction is worth a try.
    fn correct<R: Real>(
        &self,
        systems: &[System<'_>],
        answers: &mut [Option<Answer>],
        poor: Vec<usize>,
    ) -> GpuResult<Vec<usize>> {
        let limit = self.options.max_backward_error;
        let left_over = |&at: &usize| {
            let (a, b) = systems[at];
            answers[at].as_ref().map_or_else(|| b.to_vec(), |answer| residual(a, b, &answer.x))
        };
        let sides: Vec<Vec<f64>> = poor.iter().map(left_over).collect();
        let again: Vec<System<'_>> =
            poor.iter().zip(&sides).map(|(&at, side)| (systems[at].0, &side[..])).collect();
        let corrections = self.dispatch::<R>(&again)?;
        let mut still_poor = Vec::new();
        for (at, correction) in poor.into_iter().zip(corrections) {
            let (a, b) = systems[at];
            let better = answers[at]
                .as_ref()
                .zip(correction)
                .and_then(|(answer, correction)| answer.corrected(a, b, &correction, limit));
            if let Some(better) = better {
                if better.error > limit {
                    still_poor.push(at);
                }
                answers[at] = Some(better);
            }
        }
        Ok(still_poor)
    }
}

/// A matrix, row by row, and its right-hand side.
type System<'a> = (&'a [f64], &'a [f64]);

/// Scales one system, writes it into its lane and returns the exponents that undo the scaling. A
/// system that is not finite has none and stays zero, which the kernel gives up on at once.
fn pack<R: Real>(
    (a, b): System<'_>,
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
