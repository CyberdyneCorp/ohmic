//! Rules that make an operation simpler before it enters the graph.

use super::{Graph, Id, Node, Operation};

impl Graph {
    /// A simpler value that is equal for every device the graph serves.
    pub(super) fn simplify(&mut self, operation: Operation, [a, b, c]: [Id; 3]) -> Option<Id> {
        match operation {
            Operation::Add => self.simplify_sum(a, b),
            Operation::Subtract => self.simplify_difference(a, b),
            Operation::Multiply => self.simplify_product(a, b),
            Operation::Divide => self.simplify_quotient(a, b),
            Operation::Negate => self.negated(a),
            Operation::Scale => match self.constant(b) {
                _ if self.vanishes(a, b) => Some(Id::ZERO),
                Some(factor) if factor.is_finite() => Some(self.multiply(a, b)),
                _ => {
                    let a = self.negated(a)?;
                    let product = self.binary(Operation::Scale, a, b);
                    Some(self.negate(product))
                }
            },
            Operation::Select => self.simplify_choice(a, b, c),
            Operation::Power => self.simplify_power(a, b),
            Operation::Minimum | Operation::Maximum => (a == b).then_some(a),
            Operation::And | Operation::Or => self.simplify_logic(operation, a, b),
            Operation::Not => match self.node(a) {
                Node::Apply(Operation::NotEqual, [x, y, _]) => {
                    Some(self.binary(Operation::Equal, x, y))
                }
                Node::Apply(Operation::Equal, [x, y, _]) => {
                    Some(self.binary(Operation::NotEqual, x, y))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether `a` is zero for all devices. If `other` is fixed as well, only a
    /// literal counts, because the result costs nothing during a simulation.
    fn vanishes(&mut self, a: Id, other: Id) -> bool {
        if self.is_live(other) { self.is_zero(a) } else { a == Id::ZERO }
    }

    /// The operand of a negation.
    fn negated(&self, id: Id) -> Option<Id> {
        match self.node(id) {
            Node::Apply(Operation::Negate, [operand, ..]) => Some(operand),
            _ => None,
        }
    }

    fn simplify_sum(&mut self, a: Id, b: Id) -> Option<Id> {
        if self.vanishes(a, b) {
            return Some(b);
        }
        if self.vanishes(b, a) {
            return Some(a);
        }
        if let Some(b) = self.negated(b) {
            return Some(self.subtract(a, b));
        }
        let a = self.negated(a)?;
        Some(self.subtract(b, a))
    }

    fn simplify_difference(&mut self, a: Id, b: Id) -> Option<Id> {
        if self.vanishes(b, a) {
            return Some(a);
        }
        if self.vanishes(a, b) {
            return Some(self.negate(b));
        }
        if a == b {
            return Some(Id::ZERO);
        }
        if let Some(b) = self.negated(b) {
            return Some(self.add(a, b));
        }
        let a = self.negated(a)?;
        let sum = self.add(a, b);
        Some(self.negate(sum))
    }

    fn simplify_product(&mut self, a: Id, b: Id) -> Option<Id> {
        if self.vanishes(a, b) || self.vanishes(b, a) {
            return Some(Id::ZERO);
        }
        for (factor, other) in [(a, b), (b, a)] {
            match self.constant(factor) {
                Some(1.0) => return Some(other),
                Some(-1.0) => return Some(self.negate(other)),
                _ => {}
            }
        }
        match (self.negated(a), self.negated(b)) {
            (Some(a), Some(b)) => Some(self.multiply(a, b)),
            (Some(a), None) => {
                let product = self.multiply(a, b);
                Some(self.negate(product))
            }
            (None, Some(b)) => {
                let product = self.multiply(a, b);
                Some(self.negate(product))
            }
            (None, None) => None,
        }
    }

    fn simplify_quotient(&mut self, a: Id, b: Id) -> Option<Id> {
        if self.vanishes(a, b) {
            return Some(Id::ZERO);
        }
        match self.constant(b) {
            Some(1.0) => return Some(a),
            Some(-1.0) => return Some(self.negate(a)),
            _ => {}
        }
        // Signs move outwards, where a sum can take them.
        if let Some(a) = self.negated(a) {
            let quotient = self.divide(a, b);
            return Some(self.negate(quotient));
        }
        if let Some(b) = self.negated(b) {
            let quotient = self.divide(a, b);
            return Some(self.negate(quotient));
        }
        // A division takes several times as long as a product, so that of a live
        // value by a fixed one is done beforehand.
        if self.is_live(a) && !self.is_live(b) {
            let inverse = self.divide(Id::ONE, b);
            return Some(self.multiply(a, inverse));
        }
        None
    }

    fn simplify_choice(&mut self, condition: Id, yes: Id, no: Id) -> Option<Id> {
        if yes == no {
            return Some(yes);
        }
        // With three fixed values the choice costs nothing, and a guard would split
        // the devices for no gain.
        let is_live = [condition, yes, no].iter().any(|id| self.is_live(*id));
        if is_live && let Some(is_true) = self.decide(condition) {
            return Some(if is_true { yes } else { no });
        }
        let signs = [yes, no].map(|id| if id == Id::ZERO { Some(id) } else { self.negated(id) });
        if let [Some(yes), Some(no)] = signs {
            let choice = self.select(condition, yes, no);
            return Some(self.negate(choice));
        }
        match self.node(condition) {
            Node::Apply(Operation::Not, [condition, ..]) => Some(self.select(condition, no, yes)),
            Node::Literal(_) => Some(if self.constant(condition) == Some(0.0) { no } else { yes }),
            _ => None,
        }
    }

    fn simplify_power(&mut self, base: Id, exponent: Id) -> Option<Id> {
        match self.constant(exponent)? {
            0.0 => Some(Id::ONE),
            1.0 => Some(base),
            2.0 => Some(self.multiply(base, base)),
            0.5 => Some(self.unary(Operation::SquareRoot, base)),
            -1.0 => Some(self.divide(Id::ONE, base)),
            _ => None,
        }
    }

    /// `And` and `Or` with one fixed side.
    fn simplify_logic(&mut self, operation: Operation, a: Id, b: Id) -> Option<Id> {
        for (fixed, other) in [(a, b), (b, a)] {
            if !self.is_live(other) && self.constant(fixed).is_none() {
                continue;
            }
            let Some(truth) = self.decide(fixed) else { continue };
            return Some(match (operation, truth) {
                (Operation::And, false) => Id::ZERO,
                (Operation::Or, true) => Id::ONE,
                _ => self.truth(other),
            });
        }
        (a == b).then(|| self.truth(a))
    }

    /// 1 if the value is not zero, or else 0.
    pub(crate) fn truth(&mut self, id: Id) -> Id {
        match self.node(id) {
            Node::Apply(operation, _) if operation.is_truth() => id,
            _ => self.binary(Operation::NotEqual, id, Id::ZERO),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Source;
    use super::*;

    #[test]
    fn signs_move_outwards() {
        let mut graph = Graph::new(Vec::new());
        let (x, y) = (graph.live(Source::Axis(0)), graph.live(Source::Axis(1)));
        let (minus_x, minus_y) = (graph.negate(x), graph.negate(y));
        let product = graph.multiply(x, y);
        assert_eq!(graph.multiply(minus_x, minus_y), product);
        assert_eq!(graph.add(x, minus_y), graph.subtract(x, y));
        assert_eq!(graph.subtract(x, minus_y), graph.add(x, y));
        let sum = graph.add(x, y);
        assert_eq!(graph.subtract(minus_x, y), graph.negate(sum));
        let scaled = graph.binary(Operation::Scale, x, y);
        assert_eq!(graph.binary(Operation::Scale, minus_x, y), graph.negate(scaled));
        assert_eq!(graph.subtract(x, x), Id::ZERO);
        assert_eq!(graph.negate(minus_x), x);
    }

    #[test]
    fn logic_with_a_fixed_side_is_decided() {
        let mut graph = Graph::new(vec![0.0, 1.0]);
        let x = graph.live(Source::Time);
        let is_late = graph.binary(Operation::Less, Id::ONE, x);
        let (no, yes) = (graph.setting(0), graph.setting(1));
        assert_eq!(graph.binary(Operation::And, no, is_late), Id::ZERO);
        assert_eq!(graph.binary(Operation::And, yes, is_late), is_late);
        assert_eq!(graph.binary(Operation::Or, yes, is_late), Id::ONE);
        assert_eq!(graph.guards().len(), 2);
    }

    #[test]
    fn powers_with_simple_exponents_need_no_power() {
        let mut graph = Graph::new(Vec::new());
        let x = graph.live(Source::Axis(0));
        let two = graph.literal(2.0);
        assert_eq!(graph.binary(Operation::Power, x, two), graph.multiply(x, x));
        assert_eq!(graph.binary(Operation::Power, x, Id::ONE), x);
    }
}
