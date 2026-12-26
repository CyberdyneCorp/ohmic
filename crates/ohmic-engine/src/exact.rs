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
//! between two nodes that changes does not begin to leak.

use std::marker::PhantomData;

use ohmic_device::{Circuit, Detail, Details, EvalContext, Topology, UnknownKind};
use ohmic_linalg::{Extended, LinalgError, Lu, Scalar, SparseLu};

use crate::evaluate::Evaluation;
use crate::matrix::MatrixMap;

/// How much a solution may change, relative to its size, when the last digit
/// of every device value does.
const LARGEST_CHANGE: f64 = 1e-2;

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
    /// The sum of the magnitudes.
    size: f64,
}

/// The entries of a matrix, by position.
pub(crate) struct Entries<W>(Vec<Entry<W>>);

impl<W: Scalar> Entries<W> {
    /// Adds a value that has no more digits than usual.
    pub(crate) fn add(&mut self, position: usize, value: W) {
        self.0[position].sum += value;
        self.0[position].size += value.magnitude();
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
        topology: &Topology,
        map: &MatrixMap,
        entries: &Entries<W>,
    ) -> Result<(), LinalgError> {
        self.solver.factor(&change_last_digits(topology, map, entries))?;
        let other = self.solve_sample(map.pattern().size);
        let values: Vec<_> = entries.0.iter().map(|entry| entry.sum).collect();
        self.solver.factor(&values)?;
        let sample = self.solve_sample(map.pattern().size);
        let differs = |(&a, &b): (&N, &N)| {
            let is_near = (a - b).magnitude() <= LARGEST_CHANGE * a.magnitude();
            !is_near
        };
        match sample.iter().zip(&other).position(differs) {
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

    /// The solution for a right-hand side without any pattern.
    fn solve_sample(&mut self, size: usize) -> Vec<N> {
        let mut digits = Digits::default();
        let mut sample: Vec<_> = (0..size).map(|_| N::from_real(1.5 + digits.next())).collect();
        self.solve(&mut sample);
        sample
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
    /// Evaluates the devices and adds up their derivatives. `join` makes a
    /// matrix entry of those of `f` and `q`, which it multiplies by a number of
    /// the size `rate`.
    pub(crate) fn entries<W: Scalar>(
        &self,
        rate: f64,
        join: impl Fn(Extended, Extended) -> W,
    ) -> Entries<W> {
        let Self { circuit, map, ref cx } = *self;
        let mut evaluation = Evaluation::new(&circuit.topology);
        let mut of_g = vec![Detail::default(); circuit.topology.entries.len()];
        let mut of_c = of_g.clone();
        evaluation.run_in_detail(&circuit.batches, cx, Details { g: &mut of_g, c: &mut of_c });
        let mut entries = vec![Entry { sum: W::ZERO, size: 0.0 }; map.len()];
        for (slot, position) in map.stamps() {
            let [g, c] =
                [of_g[slot], of_c[slot]].map(|detail| Extended::sum(detail.sum, detail.lost));
            entries[position].sum += join(g, c);
            entries[position].size += of_g[slot].size + rate * of_c[slot].size;
        }
        Entries(entries)
    }
}

/// The matrix after a change in the last digit of every device value.
///
/// A conductance between two nodes changes in both entries of a row, so the
/// diagonal follows the other entries. What it has beyond them leads to ground
/// and changes by itself.
fn change_last_digits<W: Scalar>(
    topology: &Topology,
    map: &MatrixMap,
    entries: &Entries<W>,
) -> Vec<W> {
    let pattern = map.pattern();
    let mut digits = Digits::default();
    let mut values: Vec<_> = entries.0.iter().map(|entry| entry.sum).collect();
    // For each row, the change of its diagonal and the size of what leads to ground.
    let mut diagonals = vec![(W::ZERO, 0.0); pattern.size];
    let is_node = |index: usize| topology.unknowns[index + 1].kind == UnknownKind::Voltage;
    for (column, places) in pattern.column_starts.windows(2).enumerate() {
        for place in places[0]..places[1] {
            let row = pattern.rows[place] as usize;
            let (change, to_ground) = &mut diagonals[row];
            if is_node(row) && row == column {
                *to_ground += entries.0[place].size;
                continue;
            }
            let difference = values[place].scaled(digits.next() * f64::EPSILON);
            values[place] += difference;
            if is_node(row) && is_node(column) {
                *change -= difference;
                *to_ground -= entries.0[place].size;
            }
        }
    }
    for &(node, place) in map.diagonals() {
        let (change, to_ground) = diagonals[node.index() - 1];
        let own = digits.next() * f64::EPSILON * to_ground.max(0.0);
        values[place] += change + W::from_real(own);
    }
    values
}

/// Numbers between -1 and 1 without any pattern, the same in every run:
/// SplitMix64 (G. L. Steele, D. Lea and C. H. Flood, OOPSLA 2014).
#[derive(Default)]
struct Digits(u64);

impl Digits {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bits ^= bits >> 31;
        (bits >> 11) as f64 / (1_u64 << 52) as f64 - 1.0
    }
}
