//! Triangular solves with the stored factors.

use crate::Scalar;
use crate::factors::{Factors, subtract_column};
use crate::symbolic::Symbolic;

impl<T: Scalar> Factors<T> {
    /// Solves `A x = b` in place. `work` is scratch space of the matrix size.
    pub(crate) fn solve(&self, symbolic: &Symbolic, rhs: &mut [T], work: &mut [T]) {
        for ((slot, &row), &scale) in work.iter_mut().zip(&self.rows).zip(&self.scale) {
            *slot = rhs[row as usize].scaled(scale);
        }
        for range in symbolic.block_starts.windows(2).rev() {
            for column in range[0]..range[1] {
                subtract_column(&self.lower, column, work[column], work);
            }
            for column in (range[0]..range[1]).rev() {
                let solved = work[column] * self.inverse_pivots[column];
                work[column] = solved;
                subtract_column(&self.upper, column, solved, work);
                subtract_column(&self.above, column, solved, work);
            }
        }
        for (&column, &value) in symbolic.columns.iter().zip(&*work) {
            rhs[column as usize] = value;
        }
    }

    /// Solves `Aᵀ x = b` in place. `work` is scratch space of the matrix size.
    pub(crate) fn solve_transpose(&self, symbolic: &Symbolic, rhs: &mut [T], work: &mut [T]) {
        for (slot, &column) in work.iter_mut().zip(&symbolic.columns) {
            *slot = rhs[column as usize];
        }
        for range in symbolic.block_starts.windows(2) {
            for column in range[0]..range[1] {
                let above = self.above.column(column);
                let known = self.upper.column(column).chain(above);
                let rest = known.fold(work[column], |sum, (row, value)| sum - value * work[row]);
                work[column] = rest * self.inverse_pivots[column];
            }
            for column in (range[0]..range[1]).rev() {
                let known = self.lower.column(column);
                work[column] = known.fold(work[column], |sum, (row, v)| sum - v * work[row]);
            }
        }
        for ((&row, &scale), &value) in self.rows.iter().zip(&self.scale).zip(&*work) {
            rhs[row as usize] = value.scaled(scale);
        }
    }
}
