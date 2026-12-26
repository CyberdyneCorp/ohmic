//! Solutions of a factored matrix that satisfy every equation.

use num_complex::Complex64;
use ohmic_linalg::{Pattern, SparseLu};

/// The largest error of an equation, relative to its terms.
const TOLERANCE: f64 = 1e-12;
/// Numbers near the end of their range have few digits. No equation of a
/// circuit is about terms as small as this.
const SMALLEST: f64 = 1e-250;
/// Each correction usually gains at least ten digits.
const MOST_CORRECTIONS: usize = 3;

/// A solver, and the matrix it has factored.
///
/// The order of the pivots stays the same over many frequencies. In a chain of
/// derivatives, as in a transfer function of high order, rounding errors can
/// then grow from each to the next until nothing is left of a small output.
/// Where an equation is not satisfied, solving for the difference corrects it.
pub(crate) struct Refined<'a> {
    pub(crate) solver: &'a mut dyn SparseLu<Complex64>,
    /// Absent when the solver works with more digits than these values have.
    pub(crate) matrix: Option<(&'a Pattern, &'a [Complex64])>,
}

impl Refined<'_> {
    /// Solves `A x = b` in place.
    pub(crate) fn solve(&mut self, rhs: &mut [Complex64]) {
        self.solve_with(rhs, false, |solver, rhs| solver.solve(rhs));
    }

    /// Solves `Aᵀ x = b` in place, without conjugation.
    pub(crate) fn solve_transpose(&mut self, rhs: &mut [Complex64]) {
        self.solve_with(rhs, true, |solver, rhs| solver.solve_transpose(rhs));
    }

    /// What the equations lack at `x`, or nothing when that is only rounding.
    fn residual(
        &self,
        right_side: &[Complex64],
        x: &[Complex64],
        transposed: bool,
    ) -> Option<Vec<Complex64>> {
        let (pattern, values) = self.matrix?;
        let mut residual = right_side.to_vec();
        let mut sizes: Vec<f64> = right_side.iter().map(|value| value.l1_norm()).collect();
        for (column, places) in pattern.column_starts.windows(2).enumerate() {
            for place in places[0]..places[1] {
                let row = pattern.rows[place] as usize;
                let (to, from) = if transposed { (column, row) } else { (row, column) };
                let term = values[place] * x[from];
                residual[to] -= term;
                sizes[to] += term.l1_norm();
            }
        }
        let is_wrong =
            |(lack, size): (&Complex64, &f64)| lack.l1_norm() > TOLERANCE * size + SMALLEST;
        residual.iter().zip(&sizes).any(is_wrong).then_some(residual)
    }

    fn solve_with(
        &mut self,
        rhs: &mut [Complex64],
        transposed: bool,
        solve: fn(&mut dyn SparseLu<Complex64>, &mut [Complex64]),
    ) {
        let right_side = rhs.to_vec();
        solve(self.solver, rhs);
        for _ in 0..MOST_CORRECTIONS {
            let Some(mut change) = self.residual(&right_side, rhs, transposed) else { return };
            solve(self.solver, &mut change);
            rhs.iter_mut().zip(&change).for_each(|(value, change)| *value += change);
        }
    }
}
