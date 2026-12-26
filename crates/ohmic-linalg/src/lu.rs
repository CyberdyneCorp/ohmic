//! The solver object that ties analysis, factorisation and solves together.

use crate::factors::{Factors, GROWTH_LIMIT, Input, PIVOT_THRESHOLD};
use crate::full::{Elimination, Failure, Limits};
use crate::symbolic::Symbolic;
use crate::{LinalgError, Pattern, PatternError, Scalar, SparseLu};

/// Where even the best pivots grow beyond [`GROWTH_LIMIT`], a refactorisation may
/// grow this much more. Otherwise such a matrix would never reuse its pivots.
const GROWTH_SLACK: f64 = 10.0;

/// How many times the entries that the first order promises the factors may have
/// before the solver turns to an order that does not depend on the pivots. The
/// second order needs up to 3 times the entries where the first keeps its promise.
const FILL_LIMIT: usize = 2;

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
/// An ordering is computed by [`Lu::new`]. The first
/// [`factor`](SparseLu::factor) chooses pivots, and later ones reuse them until
/// a pivot becomes too small or the factors grow too much. Neither a
/// factorisation with reused pivots nor a solve allocates memory.
///
/// The ordering expects pivots on the diagonal. Values can rule these out in
/// many places, for example where every inductor is a short circuit. If the
/// factors then become much larger than expected, the solver computes a second
/// ordering, which suits any pivots, and keeps it for the next such matrix.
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
    orders: Orders,
    factors: Factors<T>,
    elimination: Elimination<T>,
    /// Whether the stored pivots and factor patterns are complete.
    has_pivots: bool,
    /// Whether the factors belong to the last matrix given.
    is_factored: bool,
}

/// The two analyses of a pattern.
#[derive(Clone, Debug)]
struct Orders {
    /// Best if pivots are on the diagonal.
    diagonal: Symbolic,
    /// Good for any pivots. Computed when first needed.
    any: Option<Symbolic>,
    /// Whether the factors follow `any`.
    uses_any: bool,
}

impl Orders {
    /// The analysis that the factors follow.
    fn current(&self) -> &Symbolic {
        self.any.as_ref().filter(|_| self.uses_any).unwrap_or(&self.diagonal)
    }

    fn switch_to_any(&mut self) {
        self.any.get_or_insert_with(|| self.diagonal.for_any_pivots());
        self.uses_any = true;
    }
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
                orders: Orders { diagonal: symbolic, any: None, uses_any: false },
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
            let starts = &solver.orders.diagonal.block_starts;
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
    /// Chooses new pivots.
    fn factor_fully(&mut self, values: &[T], work: &mut [T]) -> Result<(), LinalgError> {
        self.has_pivots = false;
        match self.choose_pivots(values, work) {
            Ok(growth) => {
                let is_unavoidable = growth > GROWTH_LIMIT;
                self.factors.growth_limit =
                    if is_unavoidable { GROWTH_SLACK * growth } else { GROWTH_LIMIT };
                self.has_pivots = true;
                Ok(())
            }
            Err(failure) => {
                let columns = &self.orders.current().columns;
                Err(match failure {
                    Failure::Singular(position) | Failure::TooFull(position) => {
                        LinalgError::Singular { column: columns[position] as usize }
                    }
                    Failure::Overflow(position) => {
                        LinalgError::NonFinite { column: columns[position] as usize }
                    }
                })
            }
        }
    }

    /// Factors in the order for diagonal pivots, or in the other one if that
    /// becomes too full. If preferring the diagonal makes the factors grow too
    /// much, the largest pivots are taken. Leaves `work` zero.
    fn choose_pivots(&mut self, values: &[T], work: &mut [T]) -> Result<f64, Failure> {
        self.orders.uses_any = false;
        let mut limits = Limits {
            threshold: PIVOT_THRESHOLD,
            entries: FILL_LIMIT * self.orders.diagonal.expected_entries,
        };
        loop {
            let input = Input { symbolic: self.orders.current(), values };
            let result = self.elimination.factor(input, limits, &mut self.factors, work);
            if result.is_err() {
                work.fill(T::ZERO);
            }
            match result {
                Ok(growth) if growth <= GROWTH_LIMIT => return result,
                Err(Failure::TooFull(_)) if !self.orders.uses_any => {
                    self.orders.switch_to_any();
                    limits.entries = usize::MAX;
                }
                _ if limits.threshold < 1.0 => limits.threshold = 1.0,
                _ => return result,
            }
        }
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
        let symbolic = solver.orders.current();
        if let Err(position) = solver.factors.rescale(symbolic, values) {
            return Err(LinalgError::NonFinite { column: symbolic.columns[position] as usize });
        }
        let reused = solver.has_pivots && solver.factors.refactor(symbolic, values, &mut self.work);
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
                solver.factors.solve(solver.orders.current(), rhs, work);
                work.fill(T::ZERO);
            }
            None => rhs.fill(T::from_real(f64::NAN)),
        }
    }

    /// See [`SparseLu::solve_transpose`]. Fails like [`Self::solve`].
    fn solve_transpose(&mut self, rhs: &mut [T]) {
        match self.solver_for(rhs.len()) {
            Some((solver, work)) => {
                solver.factors.solve_transpose(solver.orders.current(), rhs, work);
                work.fill(T::ZERO);
            }
            None => rhs.fill(T::from_real(f64::NAN)),
        }
    }
}
