//! The equations of a device: `f(x) + dq(x)/dt = 0` with all derivatives.

use std::collections::{BTreeMap, BTreeSet};

use crate::environment;
use crate::form::{Analysis, BranchId, Module, NodeId, NoiseId};
use crate::graph::{Graph, Id, Operation, Source};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::structure::{Extra, Structure};
use crate::trace::{Number, Subject, Trace, Tracer, Unknown, drive};

/// One equation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    /// What it decides: for a node, the sum of all currents is zero.
    pub(crate) unknown: Unknown,
    /// The part `f`.
    pub(crate) still: Id,
    /// The part `q`.
    pub(crate) charge: Id,
}

/// The derivatives of one equation by one unknown.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    /// The equation, by its position.
    pub(crate) row: usize,
    /// The unknown, by its position.
    pub(crate) column: usize,
    /// The derivative of `f`.
    pub(crate) still: Id,
    /// The derivative of `q`.
    pub(crate) charge: Id,
}

/// A charge between two nodes with its derivatives by voltages.
#[derive(Clone, Debug)]
pub(crate) struct Stored {
    pub(crate) charge: Id,
    /// Positions of two unknowns, and the derivative by their difference.
    pub(crate) slopes: Vec<([Option<usize>; 2], Id)>,
}

/// A noise current.
#[derive(Clone, Debug)]
pub(crate) struct NoiseFlow {
    /// The source in the model.
    pub(crate) source: NoiseId,
    /// Positions of the equations that it leaves and enters. Nothing is ground.
    pub(crate) ends: [Option<usize>; 2],
    /// It is no current between nodes, but a term of another equation.
    pub(crate) is_extra: bool,
    /// What its power is multiplied by.
    pub(crate) factor: Id,
    /// See [`crate::trace::NoiseUse::values`].
    pub(crate) values: Vec<Id>,
}

/// Everything about a device that follows from its model.
#[derive(Debug)]
pub(crate) struct Equations {
    pub(crate) structure: Structure,
    /// Rows and columns of all derivatives that devices with other parameters may have.
    pub(crate) pattern: Vec<(usize, usize)>,
    /// One equation for each unknown, in the same order.
    pub(crate) rows: Vec<Row>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) stored: Vec<Stored>,
    /// Positions of the unknowns that are nothing but the derivative of a charge.
    pub(crate) rates: Vec<usize>,
    pub(crate) noise: Vec<NoiseFlow>,
    /// How many of the allowed values it took to find all this.
    pub(crate) work: usize,
    /// Everything else, and the graph with the values.
    pub(crate) trace: Trace,
}

impl Equations {
    /// Follows a model for a device.
    pub(crate) fn new(module: &Module, subject: &Subject) -> Checked<Self> {
        let (first, kept, mut work) = first_look(module, subject)?;
        let structure = Structure::new(module, subject, &first);
        drop(first);
        let builder = |keeps_zeros| -> Checked<Builder<'_>> {
            let tracer = Tracer::new(module, subject, Some(&structure), (&kept, keeps_zeros));
            let trace = tracer.run()?.0;
            let sums = BTreeMap::new();
            Ok(Builder { module, structure: &structure, connected: subject.connected, trace, sums })
        };
        let (pattern, more) = builder(true)?.pattern();
        work += more;
        let mut found = builder(false)?.build(structure.clone(), pattern, subject.largest)?;
        found.work = work + found.trace.cost();
        Ok(found)
    }
}

/// Follows a model without knowing its structure, again and again until it is known which
/// variables keep their value. Returns that too, and what it cost.
fn first_look(module: &Module, subject: &Subject) -> Checked<(Trace, Vec<bool>, usize)> {
    let mut kept = vec![false; module.variables.len()];
    let mut work = 0;
    loop {
        // Every round but the last one adds a variable.
        let (trace, more) = Tracer::new(module, subject, None, (&kept, true)).run()?;
        work += trace.cost();
        kept = more;
        if !trace.wants_memory {
            return Ok((trace, kept, work));
        }
        if work > subject.largest {
            let message = "the model takes too much work for these parameters";
            return Err(Box::new(Problem::error(code::TOO_LARGE, module.place, message)));
        }
    }
}

struct Builder<'a> {
    module: &'a Module,
    structure: &'a Structure,
    /// How many of the first nodes are connected terminals.
    connected: usize,
    trace: Trace,
    /// The sum of the flows out of each node, and the other equations.
    sums: BTreeMap<Unknown, Number>,
}

impl Builder<'_> {
    /// Finds all equations.
    fn sum(&mut self) {
        self.spread_noise();
        self.sum_flows();
        self.add_equations();
        self.add_integrals();
        // An unknown that lost its use must be zero.
        for extra in 0..self.structure.extras.len() as u32 {
            if !self.sums.contains_key(&Unknown::Extra(extra)) {
                let itself = Number::plain(self.value(extra));
                self.sums.insert(Unknown::Extra(extra), itself);
            }
        }
    }

    /// Lists which unknowns may appear in which equations if no parameter is zero.
    fn pattern(mut self) -> (BTreeSet<(Unknown, Unknown)>, usize) {
        self.sum();
        let mut pattern = BTreeSet::new();
        for (row, sum) in &self.sums {
            for (index, axis) in self.trace.axes.iter().enumerate() {
                let graph = &self.trace.graph;
                if axis.is_short() {
                    continue;
                }
                if [sum.still, sum.charge].iter().any(|part| graph.depends(*part, index as u32)) {
                    pattern.extend(axis.ends.iter().flatten().map(|column| (*row, *column)));
                }
            }
        }
        (pattern, self.trace.cost())
    }

    fn build(
        mut self,
        structure: Structure,
        pattern: BTreeSet<(Unknown, Unknown)>,
        largest: usize,
    ) -> Checked<Equations> {
        self.sum();
        let noise = self.collect_noise();
        let mut unknowns: Vec<Unknown> = self.sums.keys().copied().collect();
        let axes = self.trace.axes.iter().filter(|axis| !axis.is_short());
        let ends = axes.flat_map(|axis| axis.ends).flatten();
        unknowns.extend(ends);
        unknowns.extend(pattern.iter().flat_map(|(row, column)| [*row, *column]));
        unknowns.sort_unstable();
        unknowns.dedup();
        let position = |unknown: Option<Unknown>| unknowns.binary_search(&unknown?).ok();
        let noise = noise
            .into_iter()
            .map(|(flow, ends)| NoiseFlow { ends: ends.map(position), ..flow })
            .collect();
        let mut rows: Vec<Row> = unknowns
            .iter()
            .map(|unknown| {
                let parts = self.sums.get(unknown).map(|sum| (sum.still, sum.charge));
                let (still, charge) = parts.unwrap_or_default();
                Row { unknown: *unknown, still, charge }
            })
            .collect();
        let mut entries = self.derive(&mut rows, position, largest)?;
        self.hold_idle(&mut rows, &mut entries);
        let stored = self.stored(position);
        let is_rate = |row: &Row| self.is_rate(row);
        let rates = (0..rows.len()).filter(|index| is_rate(&rows[*index])).collect();
        let pattern = pattern
            .into_iter()
            .filter_map(|(row, column)| Some((position(Some(row))?, position(Some(column))?)))
            .collect();
        let trace = self.trace;
        Ok(Equations { structure, pattern, rows, entries, stored, rates, noise, work: 0, trace })
    }

    fn graph(&mut self) -> &mut Graph {
        &mut self.trace.graph
    }

    /// The value of an extra unknown.
    fn value(&mut self, extra: u32) -> Id {
        let ends = [Some(Unknown::Extra(extra)), None];
        self.difference(ends)
    }

    fn difference(&mut self, ends: [Option<Unknown>; 2]) -> Id {
        let turned = [ends[1], ends[0]];
        if ends[0] == ends[1] {
            return Id::ZERO;
        }
        let axes = &self.trace.axes;
        let find = |ends| axes.iter().position(|axis| axis.limit.is_none() && axis.ends == ends);
        if let Some(axis) = find(turned) {
            let value = self.graph().live(Source::Axis(axis as u32));
            return self.graph().negate(value);
        }
        let axis = find(ends).unwrap_or_else(|| {
            self.trace.axes.push(crate::trace::Axis { ends, names: ends, limit: None });
            self.trace.axes.len() - 1
        });
        self.graph().live(Source::Axis(axis as u32))
    }

    fn root(&self, node: Option<NodeId>) -> Option<Unknown> {
        self.structure.roots[node?.index()].map(Unknown::Node)
    }

    /// The nodes of a branch.
    fn ends(&self, branch: usize) -> [Option<Unknown>; 2] {
        let branch = &self.module.branches[branch];
        [self.root(branch.high), self.root(branch.low)]
    }

    fn extra(&self, extra: Extra) -> Option<u32> {
        self.structure.extras.iter().position(|known| *known == extra).map(|index| index as u32)
    }

    fn add(&mut self, unknown: Option<Unknown>, number: &Number, is_negative: bool) {
        let Some(unknown) = unknown else { return };
        let sum = self.sums.entry(unknown).or_insert(Number::ZERO);
        *sum = if is_negative {
            sum.subtract(&mut self.trace.graph, number)
        } else {
            sum.add(&mut self.trace.graph, number)
        };
    }

    /// Puts the unknowns of noise sources that reach several branches in the place of
    /// the sources.
    fn spread_noise(&mut self) {
        let keys: Vec<_> = self.trace.noise.iter().map(|source| source.key).collect();
        for (index, key) in keys.iter().enumerate() {
            let Some(extra) = self.structure.has_noise(*key) else { continue };
            let value = self.value(extra);
            for driven in &mut self.trace.drives {
                for number in [&mut driven.flow, &mut driven.potential] {
                    let at = number.noise.iter().position(|(source, _)| *source as usize == index);
                    if let Some(at) = at {
                        let (_, factor) = number.noise.swap_remove(at);
                        let product = self.trace.graph.multiply(factor, value);
                        number.still = self.trace.graph.add(number.still, product);
                    }
                }
            }
            let own =
                Number { still: value, charge: Id::ZERO, noise: vec![(index as u32, Id::ONE)] };
            self.sums.insert(Unknown::Extra(extra), own);
        }
    }

    /// Adds the flow of every branch to its nodes.
    fn sum_flows(&mut self) {
        for index in 0..self.module.branches.len() {
            let driven = self.trace.drives[index].clone();
            if self.structure.is_joined[index] {
                // The nodes are one only as long as the potential is zero.
                self.graph().pin(driven.potential.still);
                continue;
            }
            let ends = self.ends(index);
            let flow = match self.extra(Extra::Flow(BranchId::new(index))) {
                Some(extra) => {
                    let flow = Number::plain(self.value(extra));
                    let equation = self.branch_equation(&driven, &flow, ends);
                    self.sums.insert(Unknown::Extra(extra), equation);
                    flow
                }
                None => driven.flow,
            };
            self.add(ends[0], &flow, false);
            self.add(ends[1], &flow, true);
        }
    }

    /// What is zero for the right flow through a branch.
    fn branch_equation(
        &mut self,
        driven: &crate::trace::Drive,
        flow: &Number,
        ends: [Option<Unknown>; 2],
    ) -> Number {
        let across = Number::plain(self.difference(ends));
        let kind = driven.kind;
        let graph = &mut self.trace.graph;
        let by_flow = flow.subtract(graph, &driven.flow);
        let by_potential = across.subtract(graph, &driven.potential);
        let known = graph.constant(kind);
        // A flow that is only read is that of a short circuit.
        if known == Some(drive::NONE) {
            return across;
        }
        let [flows, holds, constrained] =
            [drive::FLOW, drive::POTENTIAL, drive::CONSTRAINT].map(|value| {
                let value = graph.literal(value);
                graph.binary(Operation::Equal, kind, value)
            });
        let otherwise = driven.potential.or(graph, constrained, flow);
        let otherwise = by_potential.or(graph, holds, &otherwise);
        by_flow.or(graph, flows, &otherwise)
    }

    /// The equations of flows into terminals, of time derivatives and of filters.
    fn add_equations(&mut self) {
        for (index, extra) in self.structure.extras.iter().enumerate() {
            if let Extra::Terminal(node) = extra {
                let sum = self
                    .root(Some(*node))
                    .and_then(|root| self.sums.get(&root).cloned())
                    .unwrap_or(Number::ZERO);
                let value = Number::plain(self.value(index as u32));
                let equation = value.subtract(self.graph(), &sum);
                self.sums.insert(Unknown::Extra(index as u32), equation);
            }
        }
        for (extra, charge) in self.trace.rates.clone() {
            let still = self.value(extra);
            let charge = self.graph().negate(charge);
            let equation = Number { still, charge, noise: Vec::new() };
            self.sums.insert(Unknown::Extra(extra), equation);
        }
        for (extra, [still, charge]) in self.trace.equations.clone() {
            let equation = Number { still, charge, noise: Vec::new() };
            self.sums.insert(Unknown::Extra(extra), equation);
        }
    }

    fn add_integrals(&mut self) {
        for integral in self.trace.integrals.clone() {
            let value = self.value(integral.extra);
            let mut charge = value;
            let graph = self.graph();
            let mut still = graph.negate(integral.slope);
            if let Some(initial) = integral.initial {
                let flag = |analysis| Source::Analysis(environment::flag(analysis));
                let rests = graph.live(flag(Analysis::Static));
                let start = graph.subtract(value, initial);
                still = graph.select(rests, start, still);
                // Without an operating point, the integral begins with that value too.
                let starts = graph.live(Source::Starting);
                charge = graph.select(starts, initial, value);
            }
            let equation = Number { still, charge, noise: Vec::new() };
            self.sums.insert(Unknown::Extra(integral.extra), equation);
        }
    }

    /// Finds where the noise of every source flows, and takes it out of the sums.
    fn collect_noise(&mut self) -> Vec<(NoiseFlow, [Option<Unknown>; 2])> {
        let mut flows: Vec<(u32, Id, [Option<Unknown>; 2])> = Vec::new();
        let sums = std::mem::take(&mut self.sums);
        for (unknown, sum) in &sums {
            for (source, factor) in &sum.noise {
                if matches!(unknown, Unknown::Extra(_)) {
                    flows.push((*source, *factor, [Some(*unknown), None]));
                }
            }
        }
        for index in 0..self.module.branches.len() {
            let is_extra = self.extra(Extra::Flow(BranchId::new(index))).is_some();
            let ends = self.ends(index);
            if is_extra || self.structure.is_joined[index] || ends[0] == ends[1] {
                continue;
            }
            for (source, factor) in &self.trace.drives[index].flow.noise {
                flows.push((*source, *factor, ends));
            }
        }
        self.sums = sums;
        flows.sort_by_key(|(source, ..)| *source);
        let mut found = Vec::new();
        for (source, factor, ends) in flows {
            let factor = self.graph().multiply(factor, factor);
            let flow = NoiseFlow {
                source: self.trace.noise[source as usize].key.0,
                ends: [None; 2],
                is_extra: matches!(ends[0], Some(Unknown::Extra(_))),
                factor,
                values: self.trace.noise[source as usize].values.clone(),
            };
            found.push((flow, ends));
        }
        found
    }

    /// Finds all derivatives. Then expresses the equations at the present solution
    /// where the model was evaluated at limited values.
    fn derive(
        &mut self,
        rows: &mut [Row],
        position: impl Fn(Option<Unknown>) -> Option<usize>,
        largest: usize,
    ) -> Checked<Vec<Entry>> {
        let mut entries = Vec::new();
        for (index, row) in rows.iter_mut().enumerate() {
            let mut columns: BTreeMap<usize, [Id; 2]> = BTreeMap::new();
            let parts = [row.still, row.charge];
            let mut corrected = parts;
            for axis in 0..self.trace.axes.len() as u32 {
                let found = self.trace.axes[axis as usize].clone();
                if found.is_short() {
                    continue;
                }
                let graph = &mut self.trace.graph;
                let slopes = parts.map(|part| graph.derive(part, axis));
                if graph.len() > largest {
                    let message = "the model has too many derivatives for these parameters";
                    let place = Place::START;
                    return Err(Box::new(Problem::error(code::TOO_LARGE, place, message)));
                }
                if slopes == [Id::ZERO; 2] {
                    continue;
                }
                let [high, low] = found.ends.map(&position);
                if let Some(column) = high {
                    let entry = columns.entry(column).or_default();
                    *entry = [0, 1].map(|part| graph.add(entry[part], slopes[part]));
                }
                if let Some(column) = low {
                    let entry = columns.entry(column).or_default();
                    *entry = [0, 1].map(|part| graph.subtract(entry[part], slopes[part]));
                }
                if let Some([plain, limited]) = found.limit {
                    let distance = graph.subtract(plain, limited);
                    corrected = [0, 1].map(|part| {
                        let shift = graph.multiply(distance, slopes[part]);
                        graph.add(corrected[part], shift)
                    });
                }
            }
            [row.still, row.charge] = corrected;
            entries.extend(columns.into_iter().map(|(column, [still, charge])| Entry {
                row: index,
                column,
                still,
                charge,
            }));
        }
        entries.retain(|entry| entry.still != Id::ZERO || entry.charge != Id::ZERO);
        Ok(entries)
    }

    /// Holds nodes of the device at zero that no equation has, such as an open terminal
    /// that an option leaves without use.
    fn hold_idle(&mut self, rows: &mut [Row], entries: &mut Vec<Entry>) {
        for (index, row) in rows.iter_mut().enumerate() {
            let is_inside =
                matches!(row.unknown, Unknown::Node(node) if node.index() >= self.connected);
            let is_used = [row.still, row.charge] != [Id::ZERO; 2]
                || entries.iter().any(|entry| entry.column == index);
            if is_inside && !is_used {
                row.still = self.difference([Some(row.unknown), None]);
                let [still, charge] = [Id::ONE, Id::ZERO];
                entries.push(Entry { row: index, column: index, still, charge });
            }
        }
    }

    /// Lists the charges of all branches between nodes.
    fn stored(&mut self, position: impl Fn(Option<Unknown>) -> Option<usize>) -> Vec<Stored> {
        let mut stored: Vec<Stored> = Vec::new();
        for index in 0..self.module.branches.len() {
            let ends = self.ends(index);
            let charge = self.trace.drives[index].flow.charge;
            let is_extra = self.extra(Extra::Flow(BranchId::new(index))).is_some();
            let is_known = stored.iter().any(|known| known.charge == charge);
            if charge == Id::ZERO || is_known || is_extra || ends[0] == ends[1] {
                continue;
            }
            let mut slopes = Vec::new();
            let mut corrected = charge;
            for axis in 0..self.trace.axes.len() as u32 {
                let found = self.trace.axes[axis as usize].clone();
                if found.is_short() {
                    continue;
                }
                let graph = &mut self.trace.graph;
                let slope = graph.derive(charge, axis);
                if slope == Id::ZERO {
                    continue;
                }
                slopes.push((found.ends.map(&position), slope));
                if let Some([plain, limited]) = found.limit {
                    let distance = graph.subtract(plain, limited);
                    let shift = graph.multiply(distance, slope);
                    corrected = graph.add(corrected, shift);
                }
            }
            stored.push(Stored { charge: corrected, slopes });
        }
        stored
    }

    /// Whether an equation has the form `y - dx/dt = 0`.
    fn is_rate(&self, row: &Row) -> bool {
        let Unknown::Extra(_) = row.unknown else { return false };
        let ends = [Some(row.unknown), None];
        let own = self.trace.axes.iter().position(|axis| axis.ends == ends);
        let is_itself = own.is_some_and(|axis| {
            self.trace.graph.node(row.still) == crate::graph::Node::Live(Source::Axis(axis as u32))
        });
        is_itself && row.charge != Id::ZERO
    }
}
