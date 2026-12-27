//! `$limit`: how far a voltage may move from one iteration to the next.
//!
//! The rules for junctions and gates are the published ones of SPICE (L. W. Nagel,
//! *SPICE2*, 1975, with the later treatment of negative voltages), as in
//! `ohmic_models::limit`, here written with the values of a graph.

use super::{Cell, Tracer};
use crate::form::{ExprId, Limiting};
use crate::graph::{Graph, Id, Node, Operation, Source};
use crate::problem::{Checked, Problem, code};

impl Tracer<'_> {
    /// The limited value of an expression, which is a potential or flow or the
    /// negative of one.
    pub(super) fn limit(
        &mut self,
        value: ExprId,
        method: &Limiting,
        arguments: &[ExprId],
    ) -> Checked<Id> {
        let plain = self.real_number(value)?;
        let mut numbers = Vec::new();
        for id in arguments {
            numbers.push(self.real_number(*id)?);
        }
        let (axis, is_turned) = match self.out.graph.node(plain) {
            Node::Live(Source::Axis(axis)) => (axis, false),
            Node::Apply(Operation::Negate, [operand, ..]) => match self.out.graph.node(operand) {
                Node::Live(Source::Axis(axis)) => (axis, true),
                _ => return Ok(plain),
            },
            // Two joined nodes have no voltage to limit.
            _ => return Ok(plain),
        };
        if matches!(method, Limiting::Any(_)) || self.out.axes[axis as usize].is_short() {
            return Ok(plain);
        }
        let key = (plain, numbers.clone());
        if let Some((known, limited)) = self.limits.get(&key)
            && known == method
        {
            return Ok(*limited);
        }
        let mut own = self.out.axes[axis as usize].clone();
        if is_turned {
            own.ends.reverse();
            own.names.reverse();
        }
        let own = self.new_axis(own);
        let last = self.graph().live(Source::Last(own));
        let limited = self.limited_value(value, method, [plain, last], &numbers)?;
        let may_limit = self.graph().live(Source::Limiting);
        let limited = self.graph().select(may_limit, limited, plain);
        self.out.axes[own as usize].limit = Some([plain, limited]);
        let result = self.graph().limited(own, limited);
        self.limits.insert(key, (method.clone(), result));
        Ok(result)
    }

    fn limited_value(
        &mut self,
        site: ExprId,
        method: &Limiting,
        [new, last]: [Id; 2],
        arguments: &[Id],
    ) -> Checked<Id> {
        let is_first = self.graph().live(Source::First);
        match (method, arguments) {
            (Limiting::Junction, [scale, critical, ..]) => {
                let limited = junction(self.graph(), new, last, [*scale, *critical]);
                Ok(self.graph().select(is_first, *critical, limited))
            }
            (Limiting::Gate, [threshold, ..]) => {
                let limited = gate(self.graph(), new, last, *threshold);
                Ok(self.graph().select(is_first, new, limited))
            }
            (Limiting::Function(function), _) => {
                let last = self.graph().select(is_first, new, last);
                let variables = &self.module.functions[function.index()].arguments;
                let values = [new, last].into_iter().chain(arguments.iter().copied());
                let inputs: Vec<_> = variables
                    .iter()
                    .zip(values)
                    .map(|(argument, value)| (argument.variable, Cell::real(value)))
                    .collect();
                self.enter_function(*function, &inputs)?;
                self.calls.pop();
                let result = self.module.functions[function.index()].result;
                Ok(self.cells[self.starts[result.index()]].id().unwrap_or(new))
            }
            _ => {
                let message = "this method of `$limit` needs more arguments";
                Err(Box::new(Problem::error(code::BAD_ARGUMENTS, self.place(site), message)))
            }
        }
    }
}

/// A logarithmic step above the critical voltage, and doubling steps in reverse.
fn junction(graph: &mut Graph, new: Id, old: Id, [scale, critical]: [Id; 2]) -> Id {
    let two = graph.literal(2.0);
    let critical = graph.binary(Operation::Maximum, critical, scale);
    let change = graph.subtract(new, old);
    let size = graph.unary(Operation::Absolute, change);
    let is_above = graph.binary(Operation::Less, critical, new);
    let double = graph.multiply(two, scale);
    let is_far = graph.binary(Operation::Less, double, size);
    let is_steep = graph.binary(Operation::And, is_above, is_far);

    let ratio = graph.divide(new, scale);
    let ratio = graph.unary(Operation::Logarithm, ratio);
    let from_rest = graph.multiply(scale, ratio);
    let ratio = graph.divide(size, scale);
    let ratio = graph.subtract(ratio, Id::ONE);
    let ratio = graph.unary(Operation::Logarithm, ratio);
    let steps = graph.add(two, ratio);
    let step = graph.multiply(scale, steps);
    let (higher, lower) = (graph.add(old, step), graph.subtract(old, step));
    let falls = graph.binary(Operation::Less, change, Id::ZERO);
    let climbed = graph.select(falls, lower, higher);
    let is_at_rest = graph.binary(Operation::LessEqual, old, Id::ZERO);
    let steep = graph.select(is_at_rest, from_rest, climbed);

    let below = graph.subtract(old, Id::ONE);
    let mirrored = graph.negate(old);
    let mirrored = graph.subtract(mirrored, Id::ONE);
    let doubled = graph.add(old, below);
    let lowest = graph.select(is_at_rest, doubled, mirrored);
    let flat = graph.binary(Operation::Maximum, new, lowest);
    graph.select(is_steep, steep, flat)
}

/// Steps around the threshold of a field-effect transistor.
fn gate(graph: &mut Graph, new: Id, old: Id, threshold: Id) -> Id {
    let numbers = [2.0, 3.5, 4.0, 0.5];
    let [two, far, four, half] = numbers.map(|value| graph.literal(value));
    let rises = graph.binary(Operation::Less, old, new);
    let drive = graph.subtract(old, threshold);
    let drive = graph.unary(Operation::Absolute, drive);
    let short = graph.add(drive, Id::ONE);
    let long = graph.multiply(two, short);

    let [over, mid, high, edge] =
        [half, two, four, far].map(|distance| graph.add(threshold, distance));
    let below = graph.subtract(threshold, half);

    let [up_short, up_long] = [short, long].map(|step| graph.add(old, step));
    let [down_short, down_long] = [short, long].map(|step| graph.subtract(old, step));
    let mut least = |a: Id, b: Id| graph.binary(Operation::Minimum, a, b);
    let [off_up, on_up, near_up] = [least(new, up_short), least(new, up_long), least(new, high)];
    let mut most = |a: Id, b: Id| graph.binary(Operation::Maximum, a, b);
    let off_down = most(new, down_long);
    let on_down = most(new, down_short);
    let to_middle = most(new, mid);
    let near_down = most(new, below);

    let is_under = graph.binary(Operation::LessEqual, new, over);
    let crossing = graph.select(is_under, off_up, over);
    let off = graph.select(rises, crossing, off_down);
    let stays_on = graph.binary(Operation::LessEqual, edge, new);
    let falling = graph.select(stays_on, on_down, to_middle);
    let strong = graph.select(rises, on_up, falling);
    let weak = graph.select(rises, near_up, near_down);
    let is_strong = graph.binary(Operation::LessEqual, edge, old);
    let on = graph.select(is_strong, strong, weak);
    let is_off = graph.binary(Operation::Less, old, threshold);
    graph.select(is_off, off, on)
}
