//! Time steps of circuits without nonlinear devices.
//!
//! Such a circuit obeys `G x + d(C x)/dt + s(t) = 0` with constant matrices.
//! Only the independent sources change from step to step, and the matrix
//! `G + rate C` stays the same as long as the step and the order do.

use ohmic_device::{Circuit, DeviceBatch, Stamps, Topology, UnknownKind};

use crate::evaluate::{Conditions, Evaluation, Solution};

/// `factor * (x[plus] - x[minus])`, added to entry `to`.
#[derive(Clone, Copy, Debug)]
struct Term {
    to: u32,
    plus: u32,
    minus: u32,
    factor: f64,
}

/// A matrix, written so that its product keeps the digits of small elements.
///
/// A large conductance between two nodes swallows a small one beside it when
/// both are added up on the diagonal. In a sum over voltage differences it does
/// not, just as if every device were evaluated.
#[derive(Debug)]
struct Product(Vec<Term>);

impl Product {
    fn add_to(&self, x: &[f64], sums: &mut [f64]) {
        for &Term { to, plus, minus, factor } in &self.0 {
            sums[to as usize] += factor * (x[plus as usize] - x[minus as usize]);
        }
    }

    /// Rewrites the matrix of `values`, given its product with one volt at
    /// every node. That product holds what each row has beside differences.
    fn new(topology: &Topology, values: &[f64], at_one_volt: &[f64]) -> Self {
        let is_node = |unknown: usize| topology.unknowns[unknown].kind == UnknownKind::Voltage;
        let entries = topology.entries.iter().zip(values).filter(|&(_, &factor)| factor != 0.0);
        let mut terms: Vec<Term> = entries
            .filter(|((row, column), _)| !row.is_ground() && !column.is_ground())
            .filter(|((row, column), _)| row != column || !is_node(row.index()))
            .map(|(&(row, column), &factor)| {
                let differs = is_node(row.index()) && is_node(column.index());
                let minus = if differs { row.0 } else { 0 };
                Term { to: row.0, plus: column.0, minus, factor }
            })
            .collect();
        let rest = at_one_volt.iter().enumerate().take(topology.unknowns.len()).skip(1);
        terms.extend(
            rest.filter(|&(row, &factor)| is_node(row) && factor != 0.0)
                .map(|(row, &factor)| Term { to: row as u32, plus: row as u32, minus: 0, factor }),
        );
        // In the order of the results, so that memory is read in order.
        terms.sort_by_key(|term| term.to);
        Self(terms)
    }
}

fn difference(values: &[f64], others: &[f64]) -> Vec<f64> {
    values.iter().zip(others).map(|(value, other)| value - other).collect()
}

/// The constant parts of a linear circuit.
#[derive(Debug)]
pub(crate) struct LinearParts {
    /// Derivatives of the currents by matrix slot.
    pub(crate) g: Vec<f64>,
    /// Derivatives of the charges by matrix slot.
    pub(crate) c: Vec<f64>,
    /// The rate for which the matrix has been factored.
    pub(crate) factored_rate: Option<f64>,
    currents: Product,
    /// Includes the charges that devices report one by one.
    charges: Product,
    /// The batches whose equations have a part that is not proportional to
    /// the unknowns.
    sources: Vec<usize>,
    /// All unknowns at zero, where only that part is left.
    zero: Solution,
}

impl LinearParts {
    /// Evaluates the devices of a linear circuit.
    pub(crate) fn new(
        circuit: &Circuit,
        conditions: &Conditions,
        evaluation: &mut Evaluation,
    ) -> Self {
        let topology = &circuit.topology;
        let zero = Solution::zero(topology);
        let mut one = zero.clone();
        for (value, info) in one.x.iter_mut().zip(&topology.unknowns).skip(1) {
            *value = if info.kind == UnknownKind::Voltage { 1.0 } else { 0.0 };
        }
        let conditions = Conditions { source_scale: 0.0, ..*conditions };
        // The scale does not reach a constant current or charge in a model of the user.
        evaluation.run(&circuit.batches, &conditions.at(&zero, false));
        let [f, q] = [evaluation.f.clone(), evaluation.q.clone()];
        evaluation.run(&circuit.batches, &conditions.at(&one, false));
        let currents = Product::new(topology, &evaluation.g, &difference(&evaluation.f, &f));
        let mut charges = Product::new(topology, &evaluation.c, &difference(&evaluation.q, &q));
        let first = topology.unknowns.len();
        let reported = topology.charge_slopes.iter().zip(&evaluation.charge_slopes);
        charges.0.extend(reported.map(|(&(charge, [plus, minus]), &factor)| Term {
            to: (first + charge) as u32,
            plus: plus.0,
            minus: minus.0,
            factor,
        }));
        let batches = circuit.batches.iter().enumerate();
        Self {
            g: evaluation.g.clone(),
            c: evaluation.c.clone(),
            factored_rate: None,
            currents,
            charges,
            sources: batches.filter(|(_, b)| !b.is_proportional()).map(|(at, _)| at).collect(),
            zero,
        }
    }

    /// Evaluates the currents and charges at `x`. The derivatives in
    /// `evaluation` are of no use afterwards: those of the sources pile up.
    pub(crate) fn evaluate(
        &self,
        batches: &[Box<dyn DeviceBatch>],
        conditions: &Conditions,
        x: &[f64],
        evaluation: &mut Evaluation,
    ) {
        let Evaluation { f, q, charge_slopes, g, c, next_state, .. } = evaluation;
        f.fill(0.0);
        q.fill(0.0);
        let (sums, charges) = q.split_at_mut(f.len());
        let cx = conditions.at(&self.zero, false);
        let mut stamps = Stamps {
            f,
            q: sums,
            charges,
            charge_slopes,
            g,
            c,
            next_state,
            limited: false,
            details: None,
        };
        for &source in &self.sources {
            batches[source].eval(&cx, &mut stamps);
        }
        self.currents.add_to(x, f);
        self.charges.add_to(x, q);
    }

    /// Adds the charges that belong to the change `x` of the unknowns.
    pub(crate) fn add_charges(&self, x: &[f64], q: &mut [f64]) {
        self.charges.add_to(x, q);
    }
}
