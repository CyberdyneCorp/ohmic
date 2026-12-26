//! The device that `--device` asks for.

use ohmic_session::DenseSolver;

use crate::args::Device;
use crate::failure::Failure;

/// Opens the device that solves the linear systems, or returns nothing for the
/// CPU. A GPU that is asked for and cannot be used is an error.
///
/// `auto` stays on the CPU: no benchmark has shown yet where a GPU is faster.
pub(crate) fn open(device: Option<Device>) -> Result<Option<Box<dyn DenseSolver>>, Failure> {
    match device {
        None | Some(Device::Auto | Device::Cpu) => Ok(None),
        Some(Device::Gpu) => gpu().map(Some),
    }
}

#[cfg(not(feature = "gpu"))]
fn gpu() -> Result<Box<dyn DenseSolver>, Failure> {
    Err(Failure::usage("this `ohmic` was built without the feature `gpu`"))
}

#[cfg(feature = "gpu")]
fn gpu() -> Result<Box<dyn DenseSolver>, Failure> {
    use std::sync::Arc;

    use ohmic_base::SimError;
    use ohmic_gpu::dense::{GpuSolver, GpuSolverOptions};
    use ohmic_gpu::{AdapterChoice, GpuContext, find_adapter};

    let solver = find_adapter(&AdapterChoice::default())
        .and_then(|adapter| GpuContext::open(&adapter))
        .and_then(|context| GpuSolver::new(Arc::new(context), GpuSolverOptions::default()));
    Ok(Box::new(on_gpu::Gpu(solver.map_err(SimError::from)?)))
}

#[cfg(feature = "gpu")]
mod on_gpu {
    use ohmic_base::{CancelToken, SimResult};
    use ohmic_gpu::dense::{BatchSolver, DenseBatch, MemberStatus, Processor};
    use ohmic_session::{DenseAnswers, DenseSolver};

    /// Lets a solver of `ohmic-gpu` serve the engine.
    pub(super) struct Gpu<S>(pub(super) S);

    impl<S: BatchSolver + Sync> DenseSolver for Gpu<S> {
        fn device(&self) -> &str {
            self.0.device()
        }

        /// Passes on what the GPU itself solved. The CPU has solved the rest,
        /// but a point that needed that goes to the CPU as a whole, so that its
        /// report can name one device.
        fn solve(
            &self,
            size: usize,
            matrices: Vec<f64>,
            right_sides: Vec<f64>,
            cancel: &CancelToken,
        ) -> SimResult<DenseAnswers> {
            let batch = DenseBatch::new(size, matrices, right_sides)?;
            let solution = self.0.solve(&batch, cancel)?;
            let mut answers = DenseAnswers { values: Vec::new(), solved: Vec::new() };
            for (member, status) in solution.statuses().iter().enumerate() {
                let by_gpu = matches!(status, MemberStatus::Solved { by: Processor::Gpu, .. });
                let values = solution.values(member).filter(|_| by_gpu);
                answers.solved.push(values.is_some());
                match values {
                    Some(values) => answers.values.extend_from_slice(values),
                    None => answers.values.extend(std::iter::repeat_n(f64::NAN, size)),
                }
            }
            Ok(answers)
        }
    }

    #[cfg(test)]
    mod tests {
        use ohmic_gpu::dense::CpuSolver;

        use super::*;

        #[test]
        fn an_answer_of_the_cpu_does_not_pass_for_one_of_the_gpu() {
            let solver = Gpu(CpuSolver::default());
            let cancel = CancelToken::default();
            let answers = solver.solve(1, vec![2.0, 0.0], vec![4.0, 1.0], &cancel).unwrap();
            assert_eq!(answers.solved, [false, false]);
            assert!(answers.values.iter().all(|value| value.is_nan()) && answers.values.len() == 2);
        }
    }
}
