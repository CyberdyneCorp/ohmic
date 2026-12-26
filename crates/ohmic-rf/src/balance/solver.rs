//! Chooses how the linear systems are solved.

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::Topology;
use ohmic_engine::toolkit;
use ohmic_linalg::LinalgError;

use super::direct::{self, Direct};
use super::krylov::Preconditioner;
use super::linear::{Border, Linearised};
use crate::gmres::{self, Goal};
use crate::spectrum::Product;

/// Entries of the whole matrix up to which it is factored at once.
const DIRECT: usize = 150_000;
/// Entries up to which it is factored when iteration fails.
const MOST_ENTRIES: usize = 10_000_000;
/// Iterations after which a direct solution is likely to be faster next time, as
/// long as the matrix has no more than so many entries.
const SLOW: (usize, usize) = (100, 3_000_000);
/// The share of a residual that iteration must remove to be of use.
const USEFUL: f64 = 0.1;

/// Solves for the change of all amplitudes.
pub(super) struct Solver {
    direct: Direct,
    preconditioner: Preconditioner,
    is_direct: bool,
    /// Whether iteration has failed on this circuit, or was slow.
    has_failed: bool,
    /// Entries up to which the whole matrix is factored without another try.
    direct_up_to: usize,
    /// Iterations of GMRES so far.
    pub(super) iterations: usize,
}

impl Solver {
    pub(super) fn new(products: &[Product]) -> Self {
        Self {
            direct: Direct::new(products),
            preconditioner: Preconditioner::new(),
            is_direct: false,
            has_failed: false,
            direct_up_to: DIRECT,
            iterations: 0,
        }
    }

    /// Factors what the method needs for `linearised`.
    pub(super) fn prepare(
        &mut self,
        topology: &Topology,
        linearised: &Linearised,
        border: &Border,
    ) -> SimResult<()> {
        self.is_direct = self.has_failed || direct::entry_count(linearised) <= self.direct_up_to;
        if !self.is_direct {
            if self.preconditioner.factor(linearised, border)?.is_ok() {
                return Ok(());
            }
            (self.is_direct, self.has_failed) = (true, true);
        }
        self.factor(topology, linearised, border)
    }

    fn factor(
        &mut self,
        topology: &Topology,
        linearised: &Linearised,
        border: &Border,
    ) -> SimResult<()> {
        if direct::entry_count(linearised) > MOST_ENTRIES {
            let message = "the equations of harmonic balance are too many to solve directly, and \
                           iteration does not converge; ask for fewer harmonics";
            return Err(SimError::Request(message.to_owned()));
        }
        let size = linearised.harmonics.transform.components();
        // A column belongs to an unknown, the last one to the frequency.
        let unknown = |column: usize| (column / size).min(linearised.pattern.size - 1);
        let named = |error: LinalgError| match error {
            LinalgError::Singular { column } => LinalgError::Singular { column: unknown(column) },
            LinalgError::NonFinite { column } => LinalgError::NonFinite { column: unknown(column) },
            other => other,
        };
        let result = self.direct.factor(linearised, border)?;
        result.map_err(|error| toolkit::solver_error(topology, named(error)))
    }

    /// Solves in place, to `goal` as judged by `weights`, the tolerances of all
    /// components.
    pub(super) fn solve(
        &mut self,
        topology: &Topology,
        linearised: &Linearised,
        border: &Border,
        vector: &mut Vec<f64>,
        (weights, goal): (&[f64], Goal),
        cancel: &CancelToken,
    ) -> SimResult<()> {
        if !self.is_direct {
            let original = vector.clone();
            let preconditioner = &mut self.preconditioner;
            preconditioner.solve(vector);
            let apply = |x: &[f64]| {
                let mut product = apply(linearised, border, x);
                preconditioner.solve(&mut product);
                product
            };
            let reached = gmres::solve(apply, vector, weights, goal, cancel)?;
            self.iterations += reached.iterations;
            if reached.is_good || reached.remaining <= USEFUL {
                self.has_failed =
                    reached.iterations > SLOW.0 && direct::entry_count(linearised) <= SLOW.1;
                return Ok(());
            }
            *vector = original;
            self.factor(topology, linearised, border)?;
            (self.is_direct, self.has_failed) = (true, true);
        }
        self.direct.solve(vector);
        Ok(())
    }
}

/// The product with the matrix and its border.
pub(super) fn apply(linearised: &Linearised, border: &Border, x: &[f64]) -> Vec<f64> {
    let (inner, last) = x.split_at(linearised.size());
    let mut product = linearised.apply(inner);
    for (column, last) in border.columns.iter().zip(last) {
        product.iter_mut().zip(column).for_each(|(value, column)| *value += column * last);
    }
    product.extend(border.sums(inner));
    product
}
