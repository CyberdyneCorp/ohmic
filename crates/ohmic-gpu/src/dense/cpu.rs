//! The CPU solver, which is also the judge of every GPU answer.

use std::num::NonZero;
use std::thread;

use ohmic_base::CancelToken;

use super::DEFAULT_BACKWARD_ERROR;
use super::batch::{BatchSolution, BatchSolver, DenseBatch, MemberStatus, Processor};
use super::elimination::{eliminate, tiny_pivot};
use super::scaling::{Scaled, backward_error, residual};
use crate::error::{GpuError, GpuResult};

/// Corrections tried when the first answer misses the required accuracy. Each gains many digits
/// unless the matrix is singular to working precision, so more would not help.
const MAX_REFINEMENTS: usize = 3;
/// Systems solved between two looks at the cancel token.
const CANCEL_INTERVAL: usize = 256;

/// Solves batches in `f64` on several threads. The answers do not depend on their number.
#[derive(Clone, Debug)]
pub struct CpuSolver {
    threads: NonZero<usize>,
    max_backward_error: f64,
    device: String,
}

impl Default for CpuSolver {
    /// One thread for each available core.
    fn default() -> Self {
        Self::new(thread::available_parallelism().unwrap_or(NonZero::<usize>::MIN))
    }
}

impl CpuSolver {
    /// A solver with the given number of threads.
    pub fn new(threads: NonZero<usize>) -> Self {
        let device = format!("CPU, 64-bit floats, {threads} threads");
        Self { threads, max_backward_error: DEFAULT_BACKWARD_ERROR, device }
    }

    fn solve_range(
        &self,
        batch: &DenseBatch,
        members: std::ops::Range<usize>,
        cancel: &CancelToken,
    ) -> GpuResult<BatchSolution> {
        let mut solution = BatchSolution::new(batch.size(), members.len(), self.device.clone());
        for (done, member) in members.enumerate() {
            if done.is_multiple_of(CANCEL_INTERVAL) {
                cancel.check().map_err(|_| GpuError::Cancelled)?;
            }
            let (a, b) = batch.member(member);
            let (status, x) = solve_member(a, b, self.max_backward_error);
            solution.push(status, &x);
        }
        Ok(solution)
    }
}

impl BatchSolver for CpuSolver {
    fn device(&self) -> &str {
        &self.device
    }

    fn solve(&self, batch: &DenseBatch, cancel: &CancelToken) -> GpuResult<BatchSolution> {
        let count = batch.count();
        let share = count.div_ceil(self.threads.get()).max(1);
        let parts = thread::scope(|scope| {
            let workers: Vec<_> = (0..count)
                .step_by(share)
                .map(|start| {
                    let members = start..(start + share).min(count);
                    scope.spawn(move || self.solve_range(batch, members, cancel))
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| {
                    worker.join().unwrap_or_else(|_| {
                        Err(GpuError::Request("a CPU solver thread failed".to_owned()))
                    })
                })
                .collect::<GpuResult<Vec<_>>>()
        })?;
        let mut solution = BatchSolution::new(batch.size(), count, self.device.clone());
        parts.into_iter().for_each(|part| solution.append(part));
        Ok(solution)
    }
}

/// Solves one system and verifies the answer. The values count only if the status says solved.
pub(super) fn solve_member(a: &[f64], b: &[f64], limit: f64) -> (MemberStatus, Vec<f64>) {
    if !a.iter().chain(b).all(|x| x.is_finite()) {
        return (MemberStatus::NonFinite, Vec::new());
    }
    let mut x = match solve_once(a, b) {
        Ok(x) => x,
        Err(unknown) => return (MemberStatus::Singular { unknown }, Vec::new()),
    };
    let mut error = backward_error(a, b, &x);
    for _ in 0..MAX_REFINEMENTS {
        if error <= limit {
            break;
        }
        let Ok(correction) = solve_once(a, &residual(a, b, &x)) else { break };
        let candidate: Vec<f64> = x.iter().zip(&correction).map(|(v, d)| v + d).collect();
        let candidate_error = backward_error(a, b, &candidate);
        if candidate_error >= error {
            break;
        }
        (x, error) = (candidate, candidate_error);
    }
    if error <= limit {
        (MemberStatus::Solved { by: Processor::Cpu, backward_error: error }, x)
    } else {
        (MemberStatus::Inaccurate { backward_error: error }, x)
    }
}

fn solve_once(a: &[f64], b: &[f64]) -> Result<Vec<f64>, usize> {
    let mut scaled = Scaled::new(a, b);
    eliminate(&mut scaled.a, &mut scaled.b, tiny_pivot::<f64>(b.len()))?;
    let mut x = std::mem::take(&mut scaled.b);
    Scaled::restore(&scaled.into_exponents(), &mut x);
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::SplitMix64;

    /// Random systems with entries over twelve decades.
    fn random_batch(size: usize, count: usize) -> DenseBatch {
        let mut rng = SplitMix64::new(3);
        let mut draw = |n: usize| (0..n).map(|_| rng.magnitude(-40.0, 0.0)).collect::<Vec<_>>();
        DenseBatch::new(size, draw(size * size * count), draw(size * count)).unwrap()
    }

    #[test]
    fn hilbert_matrix() {
        // Entries are 1/(i+j+1). Row sums as the right-hand side make every unknown one.
        let n = 6;
        let a: Vec<f64> = (0..n * n).map(|k| 1.0 / ((k / n + k % n + 1) as f64)).collect();
        let b: Vec<f64> = a.chunks(n).map(|row| row.iter().sum()).collect();
        let (status, x) = solve_member(&a, &b, DEFAULT_BACKWARD_ERROR);
        assert!(matches!(status, MemberStatus::Solved { by: Processor::Cpu, .. }));
        // The condition number is 1.5e7, so nine digits must survive.
        assert!(x.iter().all(|v| (v - 1.0).abs() < 1e-8), "{x:?}");
    }

    #[test]
    fn a_circuit_with_extreme_conductances() {
        // 1 V behind 1 mΩ, into a node held only by 1e-12 S: rows for node 1, node 2, source.
        let a = [1e3, -1e3, 1.0, -1e3, 1e3 + 1e-12, 0.0, 1.0, 0.0, 0.0];
        let (status, x) = solve_member(&a, &[0.0, 0.0, 1.0], DEFAULT_BACKWARD_ERROR);
        assert!(matches!(status, MemberStatus::Solved { .. }), "{status:?}");
        assert_eq!(x[0], 1.0);
        assert!((x[1] - 1.0).abs() < 1e-12);
    }

    #[test]
    fn each_member_gets_its_own_verdict() {
        let matrices = vec![2.0, 0.0, 0.0, 4.0, 1.0, 2.0, 2.0, 4.0, f64::NAN, 0.0, 0.0, 1.0];
        let batch = DenseBatch::new(2, matrices, vec![2.0, 4.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
        let solution = CpuSolver::default().solve(&batch, &CancelToken::default()).unwrap();
        assert_eq!(solution.values(0), Some(&[1.0, 1.0][..]));
        assert_eq!(solution.statuses()[1], MemberStatus::Singular { unknown: 1 });
        assert_eq!(solution.statuses()[2], MemberStatus::NonFinite);
    }

    #[test]
    fn threads_do_not_change_the_answers() {
        let batch = random_batch(7, 50);
        let cancel = CancelToken::default();
        let one = CpuSolver::new(NonZero::<usize>::MIN).solve(&batch, &cancel).unwrap();
        let many = CpuSolver::new(NonZero::new(7).unwrap()).solve(&batch, &cancel).unwrap();
        assert_eq!(one.statuses(), many.statuses());
        assert!((0..50).all(|m| one.values(m) == many.values(m)));
        assert_eq!(one.solved_by(Processor::Cpu), 50);
    }

    #[test]
    fn cancelling_stops_the_batch_and_an_empty_one_succeeds() {
        let cancel = CancelToken::default();
        let empty = DenseBatch::new(4, vec![], vec![]).unwrap();
        assert!(CpuSolver::default().solve(&empty, &cancel).unwrap().statuses().is_empty());
        cancel.cancel();
        let result = CpuSolver::default().solve(&random_batch(2, 10), &cancel);
        assert_eq!(result.unwrap_err(), GpuError::Cancelled);
    }
}
