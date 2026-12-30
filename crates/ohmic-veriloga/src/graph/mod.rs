//! A calculation as a graph of values.
//!
//! Each value is an operation on values before it, and equal values exist once.
//! There are three kinds of them:
//!
//! - literals,
//! - values that are **fixed** for a device: they follow from its parameters and its
//!   temperature,
//! - **live** values, which also depend on the solution or on time.
//!
//! The graph is made for one device, whose fixed values are known at once. So a
//! condition on a fixed value is decided while the graph is made, and a live value
//! times a fixed zero disappears. Whatever was decided in this way is noted as a
//! [`Guard`]. The graph serves every other device for which all guards hold.

mod derive;
mod linear;
mod loops;
mod operation;
mod rate;
mod simplify;

use std::collections::{HashMap, HashSet};

use derive::By;
pub(crate) use linear::Shape;
pub(crate) use loops::{Loop, LoopId};
pub(crate) use operation::{LARGEST_EXPONENT, Operation, Run};

/// A value in a [`Graph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Id(u32);

impl Id {
    /// The literal 0, which every graph begins with.
    pub(crate) const ZERO: Self = Self(0);
    /// The literal 1.
    pub(crate) const ONE: Self = Self(1);

    /// The value at a position.
    pub(crate) const fn new(index: usize) -> Self {
        Self(index as u32)
    }

    /// The position in the graph. Values come after what they are made from.
    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }
}

/// A number that comes from the circuit at every evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    /// The voltage or current of an axis.
    Axis(u32),
    /// The value that the limited axis with this number had in the last iteration.
    Last(u32),
    /// 1 while voltages may be limited.
    Limiting,
    /// 1 in the first iteration, where there is no last value.
    First,
    /// Time in seconds.
    Time,
    /// The conductance that helps to find a solution.
    Gmin,
    /// The factor on all sources while they are raised.
    Ramp,
    /// 1 at the first point of an analysis.
    Begin,
    /// 1 while charges are found for given initial conditions.
    Starting,
    /// 1 at a point that follows another one in time, and 0 at rest and for small signals.
    Moving,
    /// A number that the device remembers, by its slot.
    Memory(u32),
    /// 1 during an analysis, by the position in [`crate::environment::ANALYSES`].
    Analysis(u32),
}

/// How a value comes about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Node {
    /// A constant, by its bits.
    Literal(u64),
    /// A fixed number of the device, by its position.
    Setting(u32),
    /// A live number.
    Live(Source),
    /// An operation. Operands beyond its arity are [`Id::ZERO`].
    Apply(Operation, [Id; 3]),
    /// The limited value of an axis, which is this value. Everything after it is
    /// derived by the axis as if it were free.
    Limited(u32, Id),
    /// A variable at the beginning of a pass of a loop.
    Carried(LoopId, u32),
    /// The same after the last pass.
    Final(LoopId, u32),
}

/// What must hold for a device so that a graph is right for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Guard {
    /// The value is not zero, or it is.
    Truth(Id, bool),
    /// The value is this number.
    Equals(Id, f64),
}

/// The axes a value may change with, one bit for each. The last bit stands for all
/// axes from there on.
type Axes = u128;

fn bit(axis: u32) -> Axes {
    1 << axis.min(Axes::BITS - 1)
}

#[derive(Clone, Debug)]
struct Entry {
    node: Node,
    /// The number, if it is a literal or fixed.
    number: Option<f64>,
    axes: Axes,
    /// The innermost loop that it changes in.
    region: Option<LoopId>,
    course: Course,
}

/// How a value depends on the axes: only by way of one value before it, the origin.
///
/// The slope of the origin is multiplied by that of the way from it, so the way must not
/// hide a slope that is no number. It ends at a choice with a side that depends on nothing,
/// since the other side may be invalid when it is not taken. And it ends at a function
/// that may be infinitely steep, where a slope of zero before it stays zero after it.
#[derive(Clone, Copy, Debug)]
struct Course {
    /// The value itself, if two or more ways lead to it.
    origin: Id,
    /// How many operations there are from the origin to it.
    length: u32,
}

/// A graph under construction.
#[derive(Clone, Debug, Default)]
pub(crate) struct Graph {
    entries: Vec<Entry>,
    known: HashMap<Node, Id>,
    guards: Vec<Guard>,
    /// Values with a guard, and whether that is about the number itself.
    guarded: HashSet<(Id, bool)>,
    slopes: HashMap<(Id, By), Id>,
    loops: Vec<Loop>,
    /// One more than the last axis in use.
    axes: u32,
    /// The loop whose body is being made.
    inside: Option<LoopId>,
    /// The fixed numbers of the device that the graph is made for.
    settings: Vec<f64>,
    /// Whether live values are kept even if they are multiplied by a fixed zero.
    pub(crate) keeps_zeros: bool,
}

impl Graph {
    /// An empty graph for a device with these settings.
    pub(crate) fn new(settings: Vec<f64>) -> Self {
        let mut graph = Self { settings, ..Self::default() };
        graph.literal(0.0);
        graph.literal(1.0);
        graph
    }

    /// How many values there are.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// How a value comes about.
    pub(crate) fn node(&self, id: Id) -> Node {
        self.entries[id.index()].node
    }

    /// The value that comes about in this way, if there is one.
    pub(crate) fn find(&self, node: Node) -> Option<Id> {
        self.known.get(&node).copied()
    }

    /// The number, unless the value is live.
    pub(crate) fn number(&self, id: Id) -> Option<f64> {
        self.entries[id.index()].number
    }

    /// The number of a literal.
    pub(crate) fn constant(&self, id: Id) -> Option<f64> {
        match self.node(id) {
            Node::Literal(bits) => Some(f64::from_bits(bits)),
            _ => None,
        }
    }

    /// Whether the value depends on the solution or on time.
    pub(crate) fn is_live(&self, id: Id) -> bool {
        self.number(id).is_none()
    }

    /// Whether the value depends on anything that a device remembers.
    pub(crate) fn recalls(&self, id: Id) -> bool {
        let sources = self.sources([id]);
        sources.iter().any(|source| matches!(source, Source::Memory(_) | Source::Moving))
    }

    /// Everything live that these values depend on in a transient analysis.
    pub(crate) fn sources(&self, ids: impl IntoIterator<Item = Id>) -> HashSet<Source> {
        let (mut waiting, mut known) = (Vec::from_iter(ids), HashSet::new());
        let mut found = HashSet::new();
        while let Some(id) = waiting.pop() {
            if !self.is_live(id) || !known.insert(id) {
                continue;
            }
            match self.node(id) {
                Node::Live(source) => {
                    found.insert(source);
                }
                // The other side counts at rest only.
                Node::Apply(Operation::Select, [condition, moving, _])
                    if self.node(condition) == Node::Live(Source::Moving) =>
                {
                    waiting.extend([condition, moving]);
                }
                Node::Apply(operation, operands) => {
                    waiting.extend(&operands[..operation.arity()]);
                }
                Node::Limited(_, value) => waiting.push(value),
                Node::Carried(which, _) | Node::Final(which, _) => {
                    let around = self.find_loop(which);
                    waiting.extend(around.carried.iter().flatten().chain([&around.condition]));
                }
                _ => {}
            }
        }
        found
    }

    /// Whether the value may change with an axis.
    pub(crate) fn depends(&self, id: Id, axis: u32) -> bool {
        self.entries[id.index()].axes & bit(axis) != 0
    }

    /// The innermost loop that the value changes in.
    pub(crate) fn region(&self, id: Id) -> Option<LoopId> {
        self.entries[id.index()].region
    }

    /// What was assumed about the device.
    pub(crate) fn guards(&self) -> &[Guard] {
        &self.guards
    }

    /// A constant.
    pub(crate) fn literal(&mut self, value: f64) -> Id {
        // Both zeros are one value.
        let value = if value == 0.0 { 0.0 } else { value };
        self.enter(Node::Literal(value.to_bits()), Some(value), 0, None)
    }

    /// A fixed number of the device.
    pub(crate) fn setting(&mut self, index: usize) -> Id {
        let value = self.settings.get(index).copied().unwrap_or(f64::NAN);
        self.enter(Node::Setting(index as u32), Some(value), 0, None)
    }

    /// A number from the circuit.
    pub(crate) fn live(&mut self, source: Source) -> Id {
        let axes = if let Source::Axis(axis) = source { self.new_axis(axis) } else { 0 };
        self.enter(Node::Live(source), None, axes, None)
    }

    /// Says that `value` is what limiting makes of an axis.
    pub(crate) fn limited(&mut self, axis: u32, value: Id) -> Id {
        let axes = self.new_axis(axis);
        self.enter(Node::Limited(axis, value), None, axes, self.region(value))
    }

    fn new_axis(&mut self, axis: u32) -> Axes {
        self.axes = self.axes.max(axis + 1);
        bit(axis)
    }

    fn enter(&mut self, node: Node, number: Option<f64>, axes: Axes, region: Option<LoopId>) -> Id {
        let next = Id(self.entries.len() as u32);
        let id = *self.known.entry(node).or_insert(next);
        if id == next {
            let course = self.course(next, node, axes, region);
            self.entries.push(Entry { node, number, axes, region, course });
        }
        id
    }

    fn course(&self, id: Id, node: Node, axes: Axes, region: Option<LoopId>) -> Course {
        let own = Course { origin: id, length: 0 };
        let Node::Apply(operation, operands) = node else { return own };
        // What a value in a loop depends on is known only at the end of the loop.
        if region.is_some() || axes == 0 || operation.is_steep() {
            return own;
        }
        let sides = &operands[usize::from(operation == Operation::Select)..operation.arity()];
        let is_moving = |id: &&Id| self.entries[id.index()].axes != 0;
        let hides =
            matches!(operation, Operation::Select | Operation::Minimum | Operation::Maximum);
        if hides && !sides.iter().all(|id| is_moving(&id)) {
            return own;
        }
        let courses = sides.iter().filter(is_moving).map(|id| self.entries[id.index()].course);
        let joined = courses.reduce(|a, b| Course {
            origin: if a.origin == b.origin { a.origin } else { id },
            length: a.length.max(b.length),
        });
        match joined {
            Some(Course { origin, length }) if origin != id => {
                Course { origin, length: length + 1 }
            }
            _ => own,
        }
    }

    /// An operation, as simple as possible.
    pub(crate) fn apply(&mut self, operation: Operation, operands: [Id; 3]) -> Id {
        let mut operands = operands;
        operands[operation.arity()..].fill(Id::ZERO);
        let used = &operands[..operation.arity()];
        if used.iter().all(|id| self.constant(*id).is_some()) {
            let values = operands.map(|id| self.number(id).unwrap_or(0.0));
            return self.literal(operation.apply(values));
        }
        if let Some(simpler) = self.simplify(operation, operands) {
            return simpler;
        }
        if operation.is_symmetric() && operands[0] > operands[1] {
            operands.swap(0, 1);
        }
        self.insert(operation, operands)
    }

    /// Enters an operation as it is.
    fn insert(&mut self, operation: Operation, operands: [Id; 3]) -> Id {
        let [a, b, c] = operands.map(|id| self.number(id));
        let number = match (a, b, c) {
            (Some(a), Some(b), Some(c)) => Some(operation.apply([a, b, c])),
            _ => None,
        };
        let axes = self.axes_of(operation, operands);
        let region =
            operands.iter().fold(None, |deepest, id| self.deeper(deepest, self.region(*id)));
        self.enter(Node::Apply(operation, operands), number, axes, region)
    }

    /// The axes that change the result of an operation. One that jumps from step to
    /// step has no slope.
    fn axes_of(&self, operation: Operation, operands: [Id; 3]) -> Axes {
        let of = |id: Id| self.entries[id.index()].axes;
        let [a, b, c] = operands.map(of);
        match operation {
            Operation::Select => b | c,
            _ if operation.is_smooth() => a | b | c,
            _ => 0,
        }
    }

    pub(crate) fn unary(&mut self, operation: Operation, a: Id) -> Id {
        self.apply(operation, [a, Id::ZERO, Id::ZERO])
    }

    pub(crate) fn binary(&mut self, operation: Operation, a: Id, b: Id) -> Id {
        self.apply(operation, [a, b, Id::ZERO])
    }

    pub(crate) fn add(&mut self, a: Id, b: Id) -> Id {
        self.binary(Operation::Add, a, b)
    }

    pub(crate) fn subtract(&mut self, a: Id, b: Id) -> Id {
        self.binary(Operation::Subtract, a, b)
    }

    pub(crate) fn multiply(&mut self, a: Id, b: Id) -> Id {
        self.binary(Operation::Multiply, a, b)
    }

    pub(crate) fn divide(&mut self, a: Id, b: Id) -> Id {
        self.binary(Operation::Divide, a, b)
    }

    pub(crate) fn negate(&mut self, a: Id) -> Id {
        self.unary(Operation::Negate, a)
    }

    /// `yes` if `condition` is not zero, or else `no`.
    pub(crate) fn select(&mut self, condition: Id, yes: Id, no: Id) -> Id {
        self.apply(Operation::Select, [condition, yes, no])
    }

    /// Whether a value is zero or not, if it is fixed. The answer becomes a guard.
    pub(crate) fn decide(&mut self, id: Id) -> Option<bool> {
        let truth = self.number(id)? != 0.0;
        if self.constant(id).is_none() && self.guarded.insert((id, false)) {
            self.guards.push(Guard::Truth(id, truth));
        }
        Some(truth)
    }

    /// The number of a fixed value, which becomes a guard.
    pub(crate) fn pin(&mut self, id: Id) -> Option<f64> {
        let number = self.number(id)?;
        if self.constant(id).is_none() && self.guarded.insert((id, true)) {
            self.guards.push(Guard::Equals(id, number));
        }
        Some(number)
    }

    /// Whether a value is zero for every device that the graph serves.
    pub(crate) fn is_zero(&mut self, id: Id) -> bool {
        if self.constant(id) == Some(0.0) {
            return true;
        }
        let is_zero = !self.keeps_zeros && self.number(id) == Some(0.0);
        if is_zero {
            self.pin(id);
        }
        is_zero
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_values_exist_once() {
        let mut graph = Graph::new(vec![2.0, 3.0]);
        let (a, b) = (graph.live(Source::Axis(0)), graph.setting(0));
        let one = graph.multiply(a, b);
        assert_eq!(graph.multiply(b, a), one);
        assert_ne!(graph.subtract(a, b), graph.subtract(b, a));
    }

    #[test]
    fn decisions_about_fixed_values_are_noted_once() {
        let mut graph = Graph::new(vec![2.0, 0.0]);
        let (live, two, none) = (graph.live(Source::Time), graph.setting(0), graph.setting(1));
        assert_eq!(graph.select(two, live, none), live);
        assert_eq!(graph.select(two, none, live), none);
        assert_eq!(graph.multiply(none, live), Id::ZERO);
        assert_eq!(graph.add(live, none), live);
        assert_eq!(graph.guards(), [Guard::Truth(two, true), Guard::Equals(none, 0.0)]);
        // A literal needs no guard.
        assert_eq!(graph.select(Id::ONE, live, two), live);
        assert_eq!(graph.guards().len(), 2);
    }

    #[test]
    fn a_graph_for_the_structure_keeps_fixed_zeros() {
        let mut graph = Graph::new(vec![0.0]);
        graph.keeps_zeros = true;
        let (live, none) = (graph.live(Source::Axis(3)), graph.setting(0));
        let product = graph.multiply(none, live);
        assert!(graph.depends(product, 3) && graph.guards().is_empty());
        assert_eq!(graph.multiply(Id::ZERO, live), Id::ZERO);
    }

    #[test]
    fn fixed_values_are_calculated_at_once() {
        let mut graph = Graph::new(vec![2.0, 3.0]);
        let (a, b) = (graph.setting(0), graph.setting(1));
        let power = graph.binary(Operation::Power, a, b);
        assert_eq!((graph.number(power), graph.constant(power)), (Some(8.0), None));
        let (half, two) = (graph.literal(0.5), graph.literal(2.0));
        assert_eq!(graph.multiply(half, two), Id::ONE);
    }
}
