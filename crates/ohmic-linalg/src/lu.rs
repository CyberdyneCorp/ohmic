//! The solver object that ties analysis, factorisation and solves together.

use crate::factors::{Factors, GROWTH_LIMIT, Input, PIVOT_THRESHOLD};
use crate::full::{Elimination, Failure, Limits};
use crate::symbolic::Symbolic;
use crate::{LinalgError, Pattern, PatternError, Scalar, SparseLu};

/// Where even the best pivots grow beyond [`GROWTH_LIMIT`], a refactorisation may
/// grow this much more. Otherwise such a matrix would never reuse its pivots.
const GROWTH_SLACK: f64 = 10.0;

/// How many times the entries that the first order promises the factors may have
/// before the solver tries an order that does not depend on the pivots. That one
/// needs several times the entries where the first keeps its promise.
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
    /// Columns that these have computed. They leave out every column that would stay the same.
    pub recomputed_columns: u64,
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
/// ordering, which suits any pivots, and takes it only if its factors are smaller.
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
    /// See [`SparseLu::pivot_values`].
    pivot_values: Vec<T>,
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

    fn select(&mut self, uses_any: bool) {
        self.uses_any = uses_any;
        if uses_any {
            self.any.get_or_insert_with(|| self.diagonal.for_any_pivots());
        }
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
            pivot_values: Vec::new(),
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
            self.pivot_values.clear();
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
            stats.recomputed_columns = solver.factors.previous.recomputed;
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
        self.factors.previous.forget();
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

    /// Tries both orders with the same limit on the entries, and doubles it
    /// while neither fits. So the second order is only taken where the first
    /// has more entries.
    fn choose_pivots(&mut self, values: &[T], work: &mut [T]) -> Result<f64, Failure> {
        let mut limit = self.orders.diagonal.expected_entries.saturating_mul(FILL_LIMIT);
        loop {
            for uses_any in [false, true] {
                self.orders.select(uses_any);
                let result = self.factor_within(limit, values, work);
                if !matches!(result, Err(Failure::TooFull(_))) {
                    return result;
                }
            }
            limit = limit.saturating_mul(2);
        }
    }

    /// Factors in the current order with at most `entries` entries. The first
    /// order needs the diagonal, so smaller pivots will do unless they make the
    /// factors grow too much. The second gains nothing from them and always takes
    /// the largest, which loses fewer digits. Leaves `work` zero.
    fn factor_within(
        &mut self,
        entries: usize,
        values: &[T],
        work: &mut [T],
    ) -> Result<f64, Failure> {
        let input = Input { symbolic: self.orders.current(), values };
        let mut attempt = |threshold| {
            let limits = Limits { threshold, entries };
            let result = self.elimination.factor(input, limits, &mut self.factors, work);
            if result.is_err() {
                work.fill(T::ZERO);
            }
            result
        };
        if !self.orders.uses_any {
            match attempt(PIVOT_THRESHOLD) {
                Ok(growth) if growth > GROWTH_LIMIT => {}
                Err(Failure::Singular(_) | Failure::Overflow(_)) => {}
                result => return result,
            }
        }
        attempt(1.0)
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
            self.pivot_values.clear();
            solver.factor_fully(values, &mut self.work)?;
            self.pivot_values.extend_from_slice(values);
        }
        solver.is_factored = true;
        Ok(())
    }

    fn pivot_values(&self) -> &[T] {
        &self.pivot_values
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain of nodes with a small leakage to ground, each tied to one of a few
    /// rails. The links are branches, and one of every `nth` is almost a short circuit.
    fn rails(nodes: usize, rails: usize, nth: usize) -> (Pattern, Vec<f64>) {
        let mut entries: Vec<_> = (0..nodes).map(|a| (a, a, 1e-3)).collect();
        let to_rail = (rails..nodes).map(|a| (a * a % 101 % rails, a));
        let links = to_rail.chain((rails + 1..nodes).map(|a| (a - 1, a)));
        for (branch, (a, b)) in links.enumerate() {
            let i = nodes + branch;
            entries.extend([(a, i, 1.0), (b, i, -1.0), (i, a, 1.0), (i, b, -1.0)]);
            entries.push((i, i, if branch % nth == 0 { -1e-7 } else { -1.0 }));
        }
        let size = 3 * nodes - 2 * rails - 1;
        let pairs: Vec<_> = entries.iter().map(|&(row, column, _)| (row, column)).collect();
        let (pattern, slots) = Pattern::from_pairs(size, &pairs).unwrap();
        let mut values = vec![0.0; pattern.entry_count()];
        for (slot, (_, _, value)) in slots.into_iter().zip(entries) {
            values[slot] += value;
        }
        (pattern, values)
    }

    /// Entries of the factors in one order without a limit.
    fn entries_in_order(lu: &mut Lu<f64>, uses_any: bool, values: &[f64]) -> usize {
        let State::Ready(solver) = &mut lu.state else { panic!("a singular pattern") };
        solver.orders.select(uses_any);
        solver.factor_within(usize::MAX, values, &mut lu.work).unwrap();
        solver.has_pivots = true;
        lu.stats().factor_entries
    }

    #[test]
    fn the_second_order_is_only_taken_where_it_has_fewer_entries() {
        // The limit that the first order exceeds lies far below what the second needs.
        let (pattern, values) = rails(200, 12, 2);
        let mut lu = Lu::new(&pattern).unwrap();
        let [first, second] = [false, true].map(|any| entries_in_order(&mut lu, any, &values));
        let State::Ready(solver) = &lu.state else { panic!("a singular pattern") };
        let limit = FILL_LIMIT * solver.orders.diagonal.expected_entries + pattern.size;
        assert!(limit < first && 2 * first < second, "{limit} {first} {second}");
        for nth in [1, 2, 3, 200] {
            let (pattern, values) = rails(200, 12, nth);
            let mut lu = Lu::new(&pattern).unwrap();
            let first = entries_in_order(&mut lu, false, &values);
            lu.forget_pivots();
            lu.factor(&values).unwrap();
            let chosen = lu.stats().factor_entries;
            assert!(chosen <= first, "{nth}: {chosen} against {first}");
        }
    }
}
