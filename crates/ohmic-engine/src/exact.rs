//! A second look at a matrix that the solver has refused.
//!
//! A node held by nothing but a leakage or a small capacitance, behind a tiny
//! resistance, has a matrix entry such as 1000 S + 1 pS. The sum keeps one
//! digit of the leakage, and elimination loses them, so that the matrix looks
//! like that of a circuit without a path to ground. Here the entries are added
//! up and eliminated with twice the digits, which tells the two apart.
//!
//! More digits also turn a matrix that is singular except for the rounding of
//! device values, such as a loop of amplifiers with the gains 3 and 1/3, into a
//! regular one. So the solution must stay the same when the last digit of every
//! device value changes. That of a leaking node does, because a conductance
//! between two nodes that changes does not begin to leak: all its entries change
//! alike.

use std::marker::PhantomData;

use ohmic_base::SimResult;
use ohmic_device::{Circuit, Detail, Details, EvalContext, Topology, UnknownKind, scatter};
use ohmic_linalg::{Extended, LinalgError, Lu, Pattern, Scalar, SparseLu};

use crate::evaluate::Evaluation;
use crate::matrix::MatrixMap;
use crate::snapshot::{Tape, damaged};

/// How much a solution may change, relative to its size, when the last digit
/// of every device value does.
const LARGEST_CHANGE: f64 = 1e-2;

/// How many matrices one check of the digits is good for.
const MATRICES_PER_CHECK: u32 = 16;

/// When to check that a transient analysis has enough digits. A check takes
/// about as long as a time step.
#[derive(Debug, Default)]
pub(crate) struct Checks {
    /// The rate at the last one, and how many matrices there were since.
    last: Option<(f64, u32)>,
}

impl Checks {
    pub(crate) fn exchange(&mut self, tape: &mut Tape<'_>) -> SimResult<()> {
        let mut is_there = self.last.is_some();
        tape.flag(&mut is_there)?;
        let (mut rate, since) = self.last.unwrap_or_default();
        let mut since = u64::from(since);
        tape.number(&mut rate)?;
        tape.count(&mut since, u64::from(MATRICES_PER_CHECK))?;
        self.last = is_there.then_some((rate, since as u32));
        Ok(())
    }

    /// Whether to check a matrix with this factor on the derivatives of the
    /// charges. A lower one holds nodes less, and currents change with time.
    pub(crate) fn is_due(&mut self, rate: f64) -> bool {
        if let Some((checked, since)) = &mut self.last
            && rate > *checked / 2.0
            && *since < MATRICES_PER_CHECK
        {
            *since += 1;
            return false;
        }
        self.last = Some((rate, 0));
        true
    }
}

/// The derivatives of the devices, to add up with all their digits.
pub(crate) struct Derivatives<'a> {
    pub(crate) circuit: &'a Circuit,
    pub(crate) map: &'a MatrixMap,
    /// Where the devices are evaluated.
    pub(crate) cx: EvalContext<'a>,
}

/// The sum of the terms of one matrix position.
#[derive(Clone, Copy)]
struct Entry<W> {
    sum: W,
    /// See [`Detail::change`].
    change: W,
}

/// The entries of a matrix, by position.
pub(crate) struct Entries<W>(Vec<Entry<W>>);

impl<W: Scalar> Entries<W> {
    /// Adds a value that has no more digits than usual.
    pub(crate) fn add(&mut self, position: usize, value: W) {
        self.0[position].sum += value;
        let share = scatter(value.magnitude().to_bits());
        self.0[position].change += value.scaled(share);
    }
}

/// A solver for numbers `N` that works with numbers `W` of twice the digits.
pub(crate) struct ExactSolver<N, W> {
    solver: Lu<W>,
    work: Vec<W>,
    numbers: PhantomData<N>,
}

impl<N: Scalar + From<W>, W: Scalar + From<N>> ExactSolver<N, W> {
    /// Prepares for circuits of this topology. There is no solver for one with
    /// voltages that nothing decides, however many digits there are.
    pub(crate) fn new(topology: &Topology, map: &MatrixMap) -> Option<Self> {
        let mut nodes = topology.unknowns.iter().zip(&topology.connected);
        let floats =
            nodes.any(|(info, group)| info.kind == UnknownKind::Voltage && !group.is_ground());
        if floats {
            return None;
        }
        let solver = Lu::new(map.pattern()).ok()?;
        Some(Self { solver, work: Vec::new(), numbers: PhantomData })
    }

    /// Factors a matrix, unless its solution is a matter of rounding.
    pub(crate) fn factor_entries(
        &mut self,
        pattern: &Pattern,
        entries: &Entries<W>,
    ) -> Result<(), LinalgError> {
        let values: Vec<_> = entries.0.iter().map(|entry| entry.sum).collect();
        self.solver.factor(&values)?;
        // For a small change `D` of the matrix `A`, the solution `x` changes by `A⁻¹ D x`.
        let mut digits = Digits::default();
        let mut sample: Vec<_> =
            (0..pattern.size).map(|_| W::from_real(1.5 + digits.next())).collect();
        self.solver.solve(&mut sample);
        let mut change = vec![W::ZERO; pattern.size];
        for (column, places) in pattern.column_starts.windows(2).enumerate() {
            for place in places[0]..places[1] {
                let term = entries.0[place].change * sample[column];
                change[pattern.rows[place] as usize] += term.scaled(f64::EPSILON);
            }
        }
        self.solver.solve(&mut change);
        let differs = |(sample, change): (&W, &W)| {
            let is_near = change.magnitude() <= LARGEST_CHANGE * sample.magnitude();
            !is_near
        };
        match sample.iter().zip(&change).position(differs) {
            Some(column) => Err(LinalgError::Singular { column }),
            None => Ok(()),
        }
    }

    fn with_all_digits(&mut self, values: &mut [N], solve: impl Fn(&mut Lu<W>, &mut [W])) {
        self.work.clear();
        self.work.extend(values.iter().map(|&value| W::from(value)));
        solve(&mut self.solver, &mut self.work);
        for (value, solved) in values.iter_mut().zip(&self.work) {
            *value = N::from(*solved);
        }
    }
}

impl ExactSolver<f64, Extended> {
    /// Exchanges the values that decide the pivots, `length` of them, in two parts each.
    pub(crate) fn exchange(&mut self, tape: &mut Tape<'_>, length: usize) -> SimResult<()> {
        let values = self.solver.pivot_values();
        let mut large: Vec<f64> = values.iter().map(|&value| value.into()).collect();
        let rest = values.iter().zip(&large).map(|(&value, &large)| (value - large.into()).into());
        let mut small: Vec<f64> = rest.collect();
        tape.list(&mut large, length)?;
        tape.list(&mut small, length)?;
        if tape.reads() && !large.is_empty() {
            let values: Vec<_> = large
                .iter()
                .zip(&small)
                .map(|(&large, &small)| Extended::sum(large, small))
                .collect();
            self.solver.factor(&values).map_err(|_| damaged("its matrix is singular"))?;
        }
        Ok(())
    }
}

impl<N: Scalar + From<W>, W: Scalar + From<N>> SparseLu<N> for ExactSolver<N, W> {
    fn factor(&mut self, values: &[N]) -> Result<(), LinalgError> {
        self.solver.factor(&values.iter().map(|&value| W::from(value)).collect::<Vec<_>>())
    }

    fn solve(&mut self, right_side: &mut [N]) {
        self.with_all_digits(right_side, |solver, work| solver.solve(work));
    }

    fn solve_transpose(&mut self, right_side: &mut [N]) {
        self.with_all_digits(right_side, |solver, work| solver.solve_transpose(work));
    }
}

impl Derivatives<'_> {
    /// Evaluates the devices and adds up their derivatives, and `f` into
    /// `currents`. `join` makes a matrix entry of the derivatives of `f` and `q`.
    pub(crate) fn entries<W: Scalar>(
        &self,
        join: impl Fn(Extended, Extended) -> W,
        currents: &mut Vec<Detail>,
    ) -> Entries<W> {
        let Self { circuit, map, ref cx } = *self;
        let mut evaluation = Evaluation::new(&circuit.topology);
        let mut of_g = vec![Detail::default(); circuit.topology.entries.len()];
        let mut of_c = of_g.clone();
        currents.clear();
        currents.resize(circuit.topology.unknowns.len(), Detail::default());
        let details = Details { f: currents, g: &mut of_g, c: &mut of_c };
        evaluation.run_in_detail(&circuit.batches, cx, details);
        let mut entries = vec![Entry { sum: W::ZERO, change: W::ZERO }; map.len()];
        for (slot, position) in map.stamps() {
            let [g, c] =
                [of_g[slot], of_c[slot]].map(|detail| Extended::sum(detail.sum, detail.lost));
            entries[position].sum += join(g, c);
            entries[position].change += join(of_g[slot].change.into(), of_c[slot].change.into());
        }
        Entries(entries)
    }
}

/// Whether the last digit of the matrix `values` decides more of a voltage than
/// the share `limit`, for a right-hand side without any pattern. `solver` has factored them
/// without complaint.
pub(crate) fn lacks_digits<N: Scalar>(
    solver: &mut dyn SparseLu<N>,
    map: &MatrixMap,
    values: &[N],
    limit: f64,
) -> bool {
    let pattern = map.pattern();
    let mut digits = Digits::default();
    let mut sample: Vec<_> = (0..pattern.size).map(|_| N::from_real(1.5 + digits.next())).collect();
    solver.solve(&mut sample);
    let mut change = vec![N::ZERO; pattern.size];
    for (column, places) in pattern.column_starts.windows(2).enumerate() {
        for place in places[0]..places[1] {
            let term = values[place] * sample[column];
            change[pattern.rows[place] as usize] += term.scaled(f64::EPSILON * digits.next());
        }
    }
    solver.solve(&mut change);
    map.diagonals().iter().any(|&(node, _)| {
        let at = node.index() - 1;
        change[at].magnitude() > limit * sample[at].magnitude()
    })
}

/// Numbers between -1 and 1 without any pattern, the same in every run.
#[derive(Default)]
pub(crate) struct Digits(u64);

impl Digits {
    pub(crate) fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        scatter(self.0)
    }
}
