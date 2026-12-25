//! The systems, their solutions and the solver trait.

use ohmic_base::CancelToken;

use crate::error::{GpuError, GpuResult};

/// Dense systems A x = b, all of the same size.
#[derive(Clone, Debug, PartialEq)]
pub struct DenseBatch {
    size: usize,
    matrices: Vec<f64>,
    right_sides: Vec<f64>,
}

impl DenseBatch {
    /// Takes the matrices row by row and one after another, and the right-hand sides likewise.
    pub fn new(size: usize, matrices: Vec<f64>, right_sides: Vec<f64>) -> GpuResult<Self> {
        if size == 0 {
            return Err(GpuError::Request("a system needs at least one unknown".to_owned()));
        }
        let count = right_sides.len() / size;
        let expected = size.checked_mul(size).and_then(|cells| cells.checked_mul(count));
        if !right_sides.len().is_multiple_of(size) || expected != Some(matrices.len()) {
            return Err(GpuError::Request(format!(
                "{} matrix entries and {} right-hand side entries do not form systems of size \
                 {size}",
                matrices.len(),
                right_sides.len()
            )));
        }
        Ok(Self { size, matrices, right_sides })
    }

    /// Unknowns per system.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Number of systems.
    pub fn count(&self) -> usize {
        self.right_sides.len() / self.size
    }

    /// The matrix, row by row, and the right-hand side of one system.
    ///
    /// # Panics
    ///
    /// If `member` is not below [`count`](Self::count).
    pub fn member(&self, member: usize) -> (&[f64], &[f64]) {
        let cells = self.size * self.size;
        (
            &self.matrices[member * cells..][..cells],
            &self.right_sides[member * self.size..][..self.size],
        )
    }
}

/// What computed an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processor {
    /// The GPU, checked by the CPU.
    Gpu,
    /// The CPU.
    Cpu,
}

/// What became of one system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MemberStatus {
    /// Solved and verified.
    Solved {
        /// What computed the answer.
        by: Processor,
        /// The verified componentwise backward error.
        backward_error: f64,
    },
    /// The matrix is singular to working precision.
    Singular {
        /// The unknown whose column has no usable pivot.
        unknown: usize,
    },
    /// The matrix or the right-hand side contains infinity or NaN.
    NonFinite,
    /// The best answer the CPU could find still misses the required accuracy.
    Inaccurate {
        /// Its backward error.
        backward_error: f64,
    },
}

/// The answers to a [`DenseBatch`].
#[derive(Clone, Debug)]
pub struct BatchSolution {
    size: usize,
    values: Vec<f64>,
    statuses: Vec<MemberStatus>,
    device: String,
}

impl BatchSolution {
    pub(super) fn new(size: usize, count: usize, device: String) -> Self {
        let values = Vec::with_capacity(size * count);
        Self { size, values, statuses: Vec::with_capacity(count), device }
    }

    /// Adds the next system. The values count only if it was solved.
    pub(super) fn push(&mut self, status: MemberStatus, values: &[f64]) {
        if matches!(status, MemberStatus::Solved { .. }) {
            self.values.extend_from_slice(values);
        } else {
            self.values.extend(std::iter::repeat_n(f64::NAN, self.size));
        }
        self.statuses.push(status);
    }

    pub(super) fn append(&mut self, mut later: Self) {
        self.values.append(&mut later.values);
        self.statuses.append(&mut later.statuses);
    }

    /// The device that was asked to do the work. Each status names the one that did it.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// One status per system, in the order of the batch.
    pub fn statuses(&self) -> &[MemberStatus] {
        &self.statuses
    }

    /// The solution of one system, or nothing when it was not solved.
    ///
    /// # Panics
    ///
    /// If `member` is not below the number of systems.
    pub fn values(&self, member: usize) -> Option<&[f64]> {
        let solved = matches!(self.statuses[member], MemberStatus::Solved { .. });
        solved.then(|| &self.values[member * self.size..][..self.size])
    }

    /// How many systems this processor solved.
    pub fn solved_by(&self, processor: Processor) -> usize {
        let solved =
            |s: &&MemberStatus| matches!(s, MemberStatus::Solved { by, .. } if *by == processor);
        self.statuses.iter().filter(solved).count()
    }
}

/// Solves batches of dense systems.
pub trait BatchSolver {
    /// The device, for reports.
    fn device(&self) -> &str;

    /// Solves every system. A system that has no verified answer is reported in its status; an
    /// error means that the batch as a whole could not be processed.
    fn solve(&self, batch: &DenseBatch, cancel: &CancelToken) -> GpuResult<BatchSolution>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_batches_are_refused() {
        for (size, cells, sides) in [(0, 0, 0), (2, 4, 3), (2, 5, 2), (2, 4, 4), (usize::MAX, 1, 0)]
        {
            let batch = DenseBatch::new(size, vec![0.0; cells], vec![0.0; sides]);
            assert!(matches!(batch, Err(GpuError::Request(_))), "{size} {cells} {sides}");
        }
        assert_eq!(DenseBatch::new(3, vec![], vec![]).unwrap().count(), 0);
    }

    #[test]
    fn unsolved_members_expose_no_values() {
        let mut solution = BatchSolution::new(1, 2, "test".into());
        solution.push(MemberStatus::NonFinite, &[5.0]);
        solution.push(MemberStatus::Solved { by: Processor::Cpu, backward_error: 0.0 }, &[6.0]);
        assert_eq!(solution.values(0), None);
        assert_eq!(solution.values(1), Some(&[6.0][..]));
        assert_eq!(
            (solution.solved_by(Processor::Cpu), solution.solved_by(Processor::Gpu)),
            (1, 0)
        );
    }
}
