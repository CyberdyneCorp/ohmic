//! Which values are linear in the voltages and currents.

use super::{Graph, Id, Node, Operation, Source};

/// How a value depends on the axes. Later ones contain the ones before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Shape {
    /// It is zero.
    Zero,
    /// A sum of axes with fixed factors.
    Proportional,
    /// A sum of axes with fixed factors, and of something that may change with time but
    /// does not depend on the axes.
    Linear,
    /// Anything.
    Curved,
}

/// The part of a value that depends on axes, and whether there is another part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dependence {
    None,
    Some(Shape),
}

impl Graph {
    /// Finds the shapes of some values.
    pub(crate) fn shape(&self, ids: impl IntoIterator<Item = Id>) -> Shape {
        let mut known: Vec<Dependence> = Vec::with_capacity(self.len());
        for index in 0..self.len() {
            let found = self.dependence(Id::new(index), &known);
            known.push(found);
        }
        let shapes = ids.into_iter().map(|id| match known[id.index()] {
            _ if id == Id::ZERO => Shape::Zero,
            Dependence::None => Shape::Linear,
            Dependence::Some(shape) => shape,
        });
        shapes.max().unwrap_or(Shape::Zero)
    }

    fn dependence(&self, id: Id, known: &[Dependence]) -> Dependence {
        use Dependence::{None, Some};
        let (operation, operands) = match self.node(id) {
            Node::Live(Source::Axis(_)) => return Some(Shape::Proportional),
            Node::Live(Source::Last(_)) | Node::Limited(..) => return Some(Shape::Curved),
            Node::Carried(..) | Node::Final(..) => return Some(Shape::Curved),
            Node::Apply(operation, operands) => (operation, operands),
            _ => return None,
        };
        let used = &operands[..operation.arity()];
        let of = |id: &Id| known.get(id.index()).copied().unwrap_or(Some(Shape::Curved));
        if used.iter().all(|id| of(id) == None) {
            return None;
        }
        let [a, b, c] = operands;
        match operation {
            Operation::Add | Operation::Subtract => sum(&[(a, of(&a)), (b, of(&b))]),
            Operation::Negate => of(&a),
            Operation::Multiply if of(&b) == None => self.scaled(of(&a), b),
            Operation::Multiply if of(&a) == None => self.scaled(of(&b), a),
            Operation::Divide if of(&b) == None => self.scaled(of(&a), b),
            Operation::Select if !self.is_live(a) => match sum(&[(b, of(&b)), (c, of(&c))]) {
                Some(shape) => Some(shape.max(Shape::Linear)),
                None => None,
            },
            _ => Some(Shape::Curved),
        }
    }

    fn scaled(&self, value: Dependence, factor: Id) -> Dependence {
        match value {
            Dependence::Some(shape) if self.is_live(factor) => {
                // The engine expects derivatives that never change.
                Dependence::Some(shape.max(Shape::Curved))
            }
            _ => value,
        }
    }
}

fn sum(terms: &[(Id, Dependence)]) -> Dependence {
    let shapes = terms.iter().map(|(id, dependence)| match dependence {
        _ if *id == Id::ZERO => Shape::Zero,
        Dependence::None => Shape::Linear,
        Dependence::Some(shape) => *shape,
    });
    shapes.max().map_or(Dependence::None, Dependence::Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_is_not_linear_though_its_slope_is_zero() {
        let mut graph = Graph::new(vec![3.0]);
        let (x, y) = (graph.live(Source::Axis(0)), graph.live(Source::Axis(1)));
        let (time, fixed) = (graph.live(Source::Time), graph.setting(0));
        let scaled = graph.multiply(x, fixed);
        let both = graph.subtract(scaled, y);
        assert_eq!(graph.shape([both, scaled]), Shape::Proportional);
        let moving = graph.add(both, time);
        assert_eq!(graph.shape([moving]), Shape::Linear);
        let waving = graph.multiply(x, time);
        assert_eq!(graph.shape([waving]), Shape::Curved);
        // An integral has other equations at rest and in time.
        let starts = graph.live(Source::Starting);
        let changing = graph.select(starts, x, time);
        assert_eq!(graph.shape([changing]), Shape::Curved);
        let decided = graph.select(fixed, x, y);
        assert_eq!(graph.shape([decided]), Shape::Proportional);
        let square = graph.multiply(x, x);
        assert_eq!(graph.shape([square]), Shape::Curved);
        let jump = graph.binary(Operation::Less, x, y);
        assert_eq!(graph.shape([jump]), Shape::Curved);
        let chosen = graph.select(jump, time, fixed);
        assert_eq!(graph.shape([chosen]), Shape::Curved);
        assert_eq!(graph.shape([Id::ZERO]), Shape::Zero);
        assert_eq!(graph.shape([time]), Shape::Linear);
    }
}
