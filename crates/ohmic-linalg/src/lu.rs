//! The solver object that ties analysis, factorisation and solves together.

use crate::factors::{Factors, GROWTH_LIMIT, Input, PIVOT_THRESHOLD};
use crate::full::{Elimination, Failure};
use crate::symbolic::Symbolic;
use crate::{LinalgError, Pattern, PatternError, Scalar, SparseLu};

/// Where even the best pivots grow beyond [`GROWTH_LIMIT`], a refactorisation may
/// grow this much more. Otherwise such a matrix would never reuse its pivots.
const GROWTH_SLACK: f64 = 10.0;

/// Counters that show how the solver is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LuStats {
    /// Diagonal blocks of the block triangular form.
    pub blocks: usize,
    /// Unknowns in the largest block.
    pub largest_block: usize,
    /// Entries of the triangular factors: `L` without its unit diagonal, `U`
    /// with the pivots, and entries outside the diagonal blocks.
    pub factor_entries: usize,
    /// Factorisations that chose new pivots, failed ones included.
    pub full_factorizations: u64,
    /// Factorisations that reused the previous pivots.
    pub refactorizations: u64,
}

/// A sparse LU solver for one pattern.
///
/// Orderings are computed once by [`Lu::new`]. The first
/// [`factor`](SparseLu::factor) chooses pivots, and later ones reuse them until
/// a pivot becomes too small or the factors grow too much. Neither a
/// factorisation with reused pivots nor a solve allocates memory.
///
/// A pivot counts as zero, and the matrix as singular, when it is not larger
/// than the rounding error of the terms that formed it. Rows are scaled first,
/// so the units of an equation do not matter. Those of the unknowns do: like
/// any solver without column scaling, it is accurate relative to the largest
/// term of each equation, not to every single unknown.
#[derive(Clone, Debug)]
pub struct Lu<T> {
    size: usize,
    entries: usize,
    state: State<T>,
    work: Vec<T>,
    full_factorizations: u64,
    refactorizations: u64,
}

#[derive(Clone, Debug)]
enum State<T> {
    /// No values can make this column independent of the others.
    Singular {
        column: usize,
    },
    Ready(Box<Solver<T>>),
}

#[derive(Clone, Debug)]
struct Solver<T> {
    symbolic: Symbolic,
    factors: Factors<T>,
    elimination: Elimination<T>,
    /// Whether the stored pivots and factor patterns are complete.
    has_pivots: bool,
    /// Whether the factors belong to the last matrix given.
    is_factored: bool,
}

impl<T: Scalar> Lu<T> {
    /// Checks and analyses a pattern.
    ///
    /// A pattern that is singular for all values is accepted here, and
    /// [`factor`](SparseLu::factor) then always reports the column. Use
    /// [`Self::structurally_singular_column`] to find out earlier.
    pub fn new(pattern: &Pattern) -> Result<Self, PatternError> {
        pattern.validate()?;
        let state = match Symbolic::new(pattern) {
            Ok(symbolic) => State::Ready(Box::new(Solver {
                factors: Factors::new(&symbolic),
                elimination: Elimination::new(pattern.size),
                symbolic,
                has_pivots: false,
                is_factored: false,
            })),
            Err(column) => State::Singular { column },
        };
        Ok(Self {
            size: pattern.size,
            entries: pattern.entry_count(),
            state,
            work: vec![T::ZERO; pattern.size],
            full_factorizations: 0,
            refactorizations: 0,
        })
    }

    /// Number of unknowns.
    #[must_use]
    pub fn size(&self) -> usize {
        self.size
    }

    /// A column that makes the matrix singular for all values, if there is one.
    #[must_use]
    pub fn structurally_singular_column(&self) -> Option<usize> {
        match self.state {
            State::Singular { column } => Some(column),
            State::Ready(_) => None,
        }
    }

    /// Whether the last factorisation succeeded, so that solves are meaningful.
    #[must_use]
    pub fn is_factored(&self) -> bool {
        matches!(&self.state, State::Ready(solver) if solver.is_factored)
    }

    /// Makes the next factorisation choose new pivots.
    pub fn forget_pivots(&mut self) {
        if let State::Ready(solver) = &mut self.state {
            solver.has_pivots = false;
        }
    }

    /// Sizes and counters. Sizes are zero while there is nothing to measure.
    #[must_use]
    pub fn stats(&self) -> LuStats {
        let mut stats = LuStats {
            full_factorizations: self.full_factorizations,
            refactorizations: self.refactorizations,
            ..LuStats::default()
        };
        if let State::Ready(solver) = &self.state {
            let starts = &solver.symbolic.block_starts;
            stats.blocks = starts.len() - 1;
            stats.largest_block = starts.windows(2).map(|r| r[1] - r[0]).max().unwrap_or(0);
            let Factors { lower, upper, above, .. } = &solver.factors;
            if solver.has_pivots {
                stats.factor_entries =
                    lower.rows.len() + upper.rows.len() + above.rows.len() + self.size;
            }
        }
        stats
    }

    /// The solver, if its factors may be used for a right-hand side of this
    /// length.
    fn solver_for(&mut self, length: usize) -> Option<(&Solver<T>, &mut [T])> {
        match &self.state {
            State::Ready(solver) if solver.is_factored && length == self.size => {
                Some((solver, &mut self.work))
            }
            _ => None,
        }
    }
}

impl<T: Scalar> Solver<T> {
    /// Chooses new pivots. If preferring the diagonal makes the factors grow
    /// too much, sparsity is given up and the largest pivots are taken.
    fn factor_fully(&mut self, values: &[T], work: &mut [T]) -> Result<(), LinalgError> {
        self.has_pivots = false;
        let input = Input { symbolic: &self.symbolic, values };
        let (elimination, factors) = (&mut self.elimination, &mut self.factors);
        let mut result = elimination.factor(input, PIVOT_THRESHOLD, factors, work);
        if !matches!(result, Ok(growth) if growth <= GROWTH_LIMIT) {
            work.fill(T::ZERO);
            result = elimination.factor(input, 1.0, factors, work);
        }
        match result {
            Ok(growth) => {
                let is_unavoidable = growth > GROWTH_LIMIT;
                factors.growth_limit =
                    if is_unavoidable { GROWTH_SLACK * growth } else { GROWTH_LIMIT };
                self.has_pivots = true;
                Ok(())
            }
            Err(failure) => {
                work.fill(T::ZERO);
                Err(match failure {
                    Failure::Singular(column) => {
                        LinalgError::Singular { column: self.symbolic.columns[column] as usize }
                    }
                    Failure::Overflow(column) => self.non_finite(column),
                })
            }
        }
    }

    fn non_finite(&self, position: usize) -> LinalgError {
        LinalgError::NonFinite { column: self.symbolic.columns[position] as usize }
    }
}

impl<T: Scalar> SparseLu<T> for Lu<T> {
    /// See [`SparseLu::factor`]. A slice of the wrong length is reported as
    /// [`LinalgError::WrongLength`]. After an error the solver has no factors,
    /// but it can be given new values.
    fn factor(&mut self, values: &[T]) -> Result<(), LinalgError> {
        if let State::Ready(solver) = &mut self.state {
            solver.is_factored = false;
        }
        if values.len() != self.entries {
            return Err(LinalgError::WrongLength { expected: self.entries, found: values.len() });
        }
        let solver = match &mut self.state {
            State::Singular { column } => return Err(LinalgError::Singular { column: *column }),
            State::Ready(solver) => solver,
        };
        if let Err(column) = solver.factors.rescale(&solver.symbolic, values) {
            return Err(solver.non_finite(column));
        }
        let reused =
            solver.has_pivots && solver.factors.refactor(&solver.symbolic, values, &mut self.work);
        if reused {
            self.refactorizations += 1;
        } else {
            self.full_factorizations += 1;
            solver.factor_fully(values, &mut self.work)?;
        }
        solver.is_factored = true;
        Ok(())
    }

    /// See [`SparseLu::solve`]. Without factors ([`Lu::is_factored`]), or if
    /// `rhs` has the wrong length, every element becomes NaN, because there is
    /// no error to return and stale numbers would go unnoticed.
    fn solve(&mut self, rhs: &mut [T]) {
        match self.solver_for(rhs.len()) {
            Some((solver, work)) => {
                solver.factors.solve(&solver.symbolic, rhs, work);
                work.fill(T::ZERO);
            }
            None => rhs.fill(T::from_real(f64::NAN)),
        }
    }

    /// See [`SparseLu::solve_transpose`]. Fails like [`Self::solve`].
    fn solve_transpose(&mut self, rhs: &mut [T]) {
        match self.solver_for(rhs.len()) {
            Some((solver, work)) => {
                solver.factors.solve_transpose(&solver.symbolic, rhs, work);
                work.fill(T::ZERO);
            }
            None => rhs.fill(T::from_real(f64::NAN)),
        }
    }
}
