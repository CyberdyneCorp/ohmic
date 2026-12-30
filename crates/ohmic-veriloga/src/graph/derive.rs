//! Exact derivatives.
//!
//! A derivative is a value of the same graph. It is made when somebody asks for it,
//! together with those of the values that it needs, and it can be derived again.

use std::f64::consts::LN_10;

use super::{Graph, Id, LARGEST_EXPONENT, Node, Operation, Source};

/// What a derivative is taken by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum By {
    Axis(u32),
    /// A value through which all others that matter depend on the axes.
    Origin(Id),
}

impl Graph {
    /// The derivative of a value by an axis, while all other axes stay as they are.
    ///
    /// Where a value depends on several axes only by way of another one, its origin, it is
    /// derived by that once, and the result serves all axes.
    pub(crate) fn derive(&mut self, id: Id, axis: u32) -> Id {
        let by = By::Axis(axis);
        let mut waiting = vec![(id, by)];
        while let Some(&(next, by)) = waiting.last() {
            if self.slope(next, by).is_some() {
                waiting.pop();
                continue;
            }
            let before = waiting.len();
            let needs: Vec<(Id, By)> = match (self.origin(next, by), self.node(next)) {
                (Some(origin), _) => vec![(next, By::Origin(origin)), (origin, by)],
                (None, Node::Apply(_, operands)) => operands.map(|id| (id, by)).to_vec(),
                _ => Vec::new(),
            };
            waiting.extend(needs.into_iter().filter(|(id, by)| self.slope(*id, *by).is_none()));
            if waiting.len() == before {
                waiting.pop();
                let slope = self.rule(next, by);
                self.slopes.insert((next, by), slope);
            }
        }
        self.slope(id, by).unwrap_or(Id::ZERO)
    }

    /// The derivative if it is known already.
    fn slope(&self, id: Id, by: By) -> Option<Id> {
        let entry = &self.entries[id.index()];
        match by {
            By::Axis(axis) => {
                if !self.depends(id, axis) {
                    return Some(Id::ZERO);
                }
                if let Node::Live(Source::Axis(own)) | Node::Limited(own, _) = entry.node {
                    return Some(if own == axis { Id::ONE } else { Id::ZERO });
                }
            }
            By::Origin(origin) if id == origin => return Some(Id::ONE),
            By::Origin(_) if entry.axes == 0 => return Some(Id::ZERO),
            By::Origin(_) => {}
        }
        self.slopes.get(&(id, by)).copied()
    }

    /// The origin of a value, if deriving by way of it saves work.
    fn origin(&self, id: Id, by: By) -> Option<Id> {
        let entry = &self.entries[id.index()];
        let is_shared = entry.axes.count_ones() > 1 && entry.course.length > 1;
        (is_shared && matches!(by, By::Axis(_))).then_some(entry.course.origin)
    }

    fn rule(&mut self, id: Id, by: By) -> Id {
        if let Some(origin) = self.origin(id, by) {
            let slopes = [(origin, by), (id, By::Origin(origin))];
            let [outer, inner] = slopes.map(|(id, by)| self.slope(id, by).unwrap_or(Id::ZERO));
            return self.multiply(outer, inner);
        }
        match (self.node(id), by) {
            (Node::Apply(operation, operands), _) => {
                let slopes = operands.map(|id| self.slope(id, by).unwrap_or(Id::ZERO));
                self.derive_operation(operation, id, operands, slopes)
            }
            (Node::Final(which, index), By::Axis(axis)) => self.derive_loop(which, index, axis),
            _ => Id::ZERO,
        }
    }

    /// The slope of the operation with the result `y`, from the slopes of its operands.
    pub(super) fn derive_operation(
        &mut self,
        operation: Operation,
        y: Id,
        [a, b, _]: [Id; 3],
        [da, db, dc]: [Id; 3],
    ) -> Id {
        match operation {
            Operation::Add => self.add(da, db),
            Operation::Subtract => self.subtract(da, db),
            Operation::Negate => self.negate(da),
            Operation::Multiply | Operation::Scale => {
                let (left, right) = (self.multiply(da, b), self.multiply(a, db));
                self.add(left, right)
            }
            Operation::Divide => {
                let shift = self.multiply(y, db);
                let change = self.subtract(da, shift);
                self.over(change, b)
            }
            Operation::Remainder => {
                let ratio = self.divide(a, b);
                let count = self.unary(Operation::Truncate, ratio);
                let shift = self.multiply(count, db);
                self.subtract(da, shift)
            }
            Operation::Select => self.select(a, db, dc),
            Operation::Minimum => {
                let is_first = self.binary(Operation::LessEqual, a, b);
                self.select(is_first, da, db)
            }
            Operation::Maximum => {
                let is_first = self.binary(Operation::LessEqual, b, a);
                self.select(is_first, da, db)
            }
            Operation::Power => self.derive_power(y, [a, b], [da, db]),
            Operation::Angle => {
                let (left, right) = (self.multiply(da, b), self.multiply(a, db));
                let change = self.subtract(left, right);
                let (a, b) = (self.multiply(a, a), self.multiply(b, b));
                let square = self.add(a, b);
                self.steep(change, Id::ONE, square)
            }
            Operation::Hypotenuse => {
                let (left, right) = (self.multiply(a, da), self.multiply(b, db));
                let change = self.add(left, right);
                self.steep(change, Id::ONE, y)
            }
            Operation::Absolute => {
                let is_negative = self.binary(Operation::Less, a, Id::ZERO);
                let turned = self.negate(da);
                self.select(is_negative, turned, da)
            }
            _ => self.derive_function(operation, y, a, da),
        }
    }

    /// The slope of a function of one number.
    fn derive_function(&mut self, function: Operation, y: Id, x: Id, dx: Id) -> Id {
        match function {
            Operation::Exponential => self.multiply(dx, y),
            Operation::LimitedExponential => {
                let slope = self.unary(Operation::LimitedSlope, x);
                self.multiply(dx, slope)
            }
            Operation::LimitedSlope => {
                let limit = self.literal(LARGEST_EXPONENT);
                let is_exact = self.binary(Operation::Less, x, limit);
                let slope = self.select(is_exact, y, Id::ZERO);
                self.multiply(dx, slope)
            }
            Operation::Logarithm => self.over(dx, x),
            Operation::Logarithm10 => {
                let factor = self.literal(LN_10);
                let scaled = self.multiply(x, factor);
                self.divide(dx, scaled)
            }
            Operation::SquareRoot => {
                let half = self.literal(0.5);
                self.steep(dx, half, y)
            }
            Operation::Sine => {
                let slope = self.unary(Operation::Cosine, x);
                self.multiply(dx, slope)
            }
            Operation::Cosine => {
                let slope = self.unary(Operation::Sine, x);
                let product = self.multiply(dx, slope);
                self.negate(product)
            }
            Operation::Tangent => {
                let slope = self.square_and(y, Operation::Add);
                self.multiply(dx, slope)
            }
            Operation::HyperbolicSine => {
                let slope = self.unary(Operation::HyperbolicCosine, x);
                self.multiply(dx, slope)
            }
            Operation::HyperbolicCosine => {
                let slope = self.unary(Operation::HyperbolicSine, x);
                self.multiply(dx, slope)
            }
            Operation::HyperbolicTangent => {
                let cosine = self.unary(Operation::HyperbolicCosine, x);
                let square = self.multiply(cosine, cosine);
                self.divide(dx, square)
            }
            _ => self.derive_inverse(function, x, dx),
        }
    }

    /// The slopes of the inverse circular and hyperbolic functions.
    fn derive_inverse(&mut self, function: Operation, x: Id, dx: Id) -> Id {
        match function {
            Operation::ArcTangent => {
                let square = self.square_and(x, Operation::Add);
                self.divide(dx, square)
            }
            Operation::AreaTangent => {
                let square = self.square_and(x, Operation::Subtract);
                self.divide(dx, square)
            }
            Operation::ArcSine | Operation::ArcCosine | Operation::AreaSine => {
                let sign = if function == Operation::AreaSine {
                    Operation::Add
                } else {
                    Operation::Subtract
                };
                let square = self.square_and(x, sign);
                let root = self.unary(Operation::SquareRoot, square);
                let slope = self.steep(dx, Id::ONE, root);
                if function == Operation::ArcCosine { self.negate(slope) } else { slope }
            }
            Operation::AreaCosine => {
                let square = self.multiply(x, x);
                let square = self.subtract(square, Id::ONE);
                let root = self.unary(Operation::SquareRoot, square);
                self.steep(dx, Id::ONE, root)
            }
            // The others jump from step to step and depend on no axis.
            _ => Id::ZERO,
        }
    }

    /// A slope over a value. The slopes by all axes share one division, which takes several
    /// times as long as a product. If the inverse is infinite, a slope of zero stays zero.
    fn over(&mut self, slope: Id, below: Id) -> Id {
        let inverse = self.divide(Id::ONE, below);
        self.multiply(slope, inverse)
    }

    /// `1 + x x` or `1 - x x`.
    fn square_and(&mut self, x: Id, sign: Operation) -> Id {
        let square = self.multiply(x, x);
        self.binary(sign, Id::ONE, square)
    }

    /// `dx * above / below`, which is zero if `dx` is, also where `below` is.
    fn steep(&mut self, dx: Id, above: Id, below: Id) -> Id {
        let slope = self.divide(above, below);
        self.binary(Operation::Scale, dx, slope)
    }

    fn derive_power(&mut self, y: Id, [a, b]: [Id; 2], [da, db]: [Id; 2]) -> Id {
        // `y / a` is `a^(b-1)`, but not at zero.
        let less = self.subtract(b, Id::ONE);
        let at_zero = self.binary(Operation::Power, Id::ZERO, less);
        let elsewhere = self.divide(y, a);
        let lower = self.select(a, elsewhere, at_zero);
        let slope = self.multiply(b, lower);
        let by_base = self.binary(Operation::Scale, da, slope);
        if db == Id::ZERO {
            return by_base;
        }
        let logarithm = self.unary(Operation::Logarithm, a);
        let slope = self.multiply(y, logarithm);
        let by_exponent = self.binary(Operation::Scale, db, slope);
        self.add(by_base, by_exponent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number of a value for these numbers on the axes.
    pub(in crate::graph) fn at(graph: &Graph, id: Id, axes: &[f64]) -> f64 {
        match graph.node(id) {
            Node::Live(Source::Axis(axis)) => axes[axis as usize],
            Node::Apply(operation, operands) => {
                operation.apply(operands.map(|id| at(graph, id, axes)))
            }
            _ => graph.number(id).unwrap(),
        }
    }

    /// Compares first and second derivatives with differences.
    fn check(operation: Operation, x: [f64; 2]) {
        let mut graph = Graph::new(Vec::new());
        let (a, b) = (graph.live(Source::Axis(0)), graph.live(Source::Axis(1)));
        let y = graph.binary(operation, a, b);
        let step = 1e-5;
        for (axis, order) in [(0, 1), (1, 1), (0, 2), (1, 2)] {
            let base = if order == 1 { y } else { graph.derive(y, 0) };
            let slope = graph.derive(base, axis);
            let value = |shift: f64| {
                let mut x = x;
                x[axis as usize] += shift;
                at(&graph, base, &x)
            };
            let expected = (value(step) - value(-step)) / (2.0 * step);
            let found = at(&graph, slope, &x);
            let error = (found - expected).abs();
            assert!(error < 1e-7 * (1.0 + expected.abs()), "{operation:?} {axis} {order}: {found}");
        }
    }

    #[test]
    fn slopes_are_the_derivatives_of_the_values() {
        for operation in [
            Operation::Add,
            Operation::Subtract,
            Operation::Multiply,
            Operation::Scale,
            Operation::Divide,
            Operation::Remainder,
            Operation::Power,
            Operation::Minimum,
            Operation::Maximum,
            Operation::Angle,
            Operation::Hypotenuse,
            Operation::Absolute,
            Operation::Exponential,
            Operation::LimitedExponential,
            Operation::LimitedSlope,
            Operation::Logarithm,
            Operation::Logarithm10,
            Operation::SquareRoot,
            Operation::Sine,
            Operation::Cosine,
            Operation::Tangent,
            Operation::ArcSine,
            Operation::ArcCosine,
            Operation::ArcTangent,
            Operation::HyperbolicSine,
            Operation::HyperbolicCosine,
            Operation::HyperbolicTangent,
            Operation::AreaSine,
            Operation::AreaTangent,
        ] {
            check(operation, [0.4, 0.7]);
            check(operation, [0.8, 0.3]);
        }
        check(Operation::AreaCosine, [1.7, 0.0]);
        check(Operation::LimitedExponential, [82.0, 0.0]);
    }

    #[test]
    fn a_slope_of_zero_stays_zero_on_a_steep_function() {
        let mut graph = Graph::new(Vec::new());
        let x = graph.live(Source::Axis(0));
        let square = graph.multiply(x, x);
        let y = graph.unary(Operation::SquareRoot, square);
        let slope = graph.derive(y, 0);
        assert_eq!(at(&graph, slope, &[0.0]), 0.0);
        assert_eq!(at(&graph, slope, &[-2.0]), -1.0);
        let half = graph.literal(1.5);
        let power = graph.binary(Operation::Power, x, half);
        let slope = graph.derive(power, 0);
        assert_eq!(at(&graph, slope, &[0.0]), 0.0);
        assert!((at(&graph, slope, &[4.0]) - 3.0).abs() < 1e-14);
    }

    /// A graph with the sum and the product of two axes.
    fn two_axes() -> (Graph, [Id; 2], [Id; 2]) {
        let mut graph = Graph::new(Vec::new());
        let axes = [0, 1].map(|axis| graph.live(Source::Axis(axis)));
        let both = [graph.add(axes[0], axes[1]), graph.multiply(axes[0], axes[1])];
        (graph, axes, both)
    }

    #[test]
    fn a_slope_from_a_side_not_taken_stays_hidden() {
        let (mut graph, [a, b], _) = two_axes();
        let root = graph.unary(Operation::SquareRoot, a);
        let invalid = graph.add(root, b);
        let is_valid = graph.binary(Operation::Less, Id::ZERO, a);
        let five = graph.literal(5.0);
        let choice = graph.select(is_valid, invalid, Id::ZERO);
        let least = graph.binary(Operation::Minimum, choice, five);
        for y in [choice, least] {
            let y = graph.unary(Operation::Exponential, y);
            for axis in [0, 1] {
                let slope = graph.derive(y, axis);
                assert_eq!(at(&graph, slope, &[-1.0, 2.0]), 0.0);
            }
        }
    }

    #[test]
    fn a_slope_of_zero_stays_zero_after_a_steep_function() {
        let (mut graph, _, [_, product]) = two_axes();
        let root = graph.unary(Operation::SquareRoot, product);
        let y = graph.multiply(root, product);
        for axis in [0, 1] {
            let slope = graph.derive(y, axis);
            assert_eq!(at(&graph, slope, &[0.0, 0.0]), 0.0);
            assert_eq!(at(&graph, slope, &[1.0, 1.0]), 1.5);
        }
    }

    #[test]
    fn axes_share_the_slope_of_what_they_have_in_common() {
        let (mut graph, _, [sum, _]) = two_axes();
        let mut y = sum;
        for _ in 0..10 {
            y = graph.unary(Operation::HyperbolicTangent, y);
        }
        let first = graph.derive(y, 0);
        let count = graph.len();
        let second = graph.derive(y, 1);
        assert!(graph.len() <= count + 1, "{} more values", graph.len() - count);
        assert_eq!(at(&graph, first, &[0.2, 0.3]), at(&graph, second, &[0.2, 0.3]));
    }
}
