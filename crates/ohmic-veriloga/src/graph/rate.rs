//! How fast values change with time.

use std::collections::{BTreeSet, HashMap};

use super::{Graph, Id, Node, Operation, Source};

impl Graph {
    /// How fast a value changes with time, if the axes change as fast as `rates` says and all
    /// others stand still. A jump does not count.
    pub(crate) fn rate(&mut self, id: Id, rates: &HashMap<u32, Id>) -> Id {
        let mut found: HashMap<Id, Id> = HashMap::new();
        // In the order in which they were made, so that operands come first.
        for id in self.live_before([id]) {
            let rate = match self.node(id) {
                Node::Live(Source::Time) => Id::ONE,
                Node::Live(Source::Axis(axis)) | Node::Limited(axis, _) => {
                    rates.get(&axis).copied().unwrap_or(Id::ZERO)
                }
                Node::Apply(operation, operands) => {
                    let slopes = operands.map(|id| found.get(&id).copied().unwrap_or(Id::ZERO));
                    self.derive_operation(operation, id, operands, slopes)
                }
                _ => Id::ZERO,
            };
            found.insert(id, rate);
        }
        found.get(&id).copied().unwrap_or(Id::ZERO)
    }

    /// The angles whose sine, cosine or tangent these values are made from.
    pub(crate) fn angles(&self, ids: impl IntoIterator<Item = Id>) -> BTreeSet<Id> {
        let angle = |id: Id| match self.node(id) {
            Node::Apply(Operation::Sine | Operation::Cosine | Operation::Tangent, [angle, ..]) => {
                Some(angle)
            }
            _ => None,
        };
        self.live_before(ids).into_iter().filter_map(angle).collect()
    }

    /// The live ones of these values and of all that they are made from, but not the inside of loops.
    fn live_before(&self, ids: impl IntoIterator<Item = Id>) -> BTreeSet<Id> {
        let (mut waiting, mut found) = (Vec::from_iter(ids), BTreeSet::new());
        while let Some(id) = waiting.pop() {
            if !self.is_live(id) || !found.insert(id) {
                continue;
            }
            if let Node::Apply(operation, operands) = self.node(id) {
                waiting.extend(&operands[..operation.arity()]);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_follows_time_and_the_axes_that_move() {
        let mut graph = Graph::new(vec![3.0]);
        let (time, fixed) = (graph.live(Source::Time), graph.setting(0));
        let [moving, resting] = [0, 1].map(|axis| graph.live(Source::Axis(axis)));
        let speed = graph.literal(5.0);
        let rates = HashMap::from([(0, speed)]);
        // 3 t + 2 (x - floor(x)) + y
        let first = graph.multiply(fixed, time);
        let whole = graph.unary(Operation::Floor, moving);
        let wrapped = graph.subtract(moving, whole);
        let two = graph.literal(2.0);
        let second = graph.multiply(two, wrapped);
        let sum = graph.add(first, second);
        let angle = graph.add(sum, resting);
        let rate = graph.rate(angle, &rates);
        assert_eq!(graph.number(rate), Some(13.0));
        assert_eq!(graph.rate(resting, &rates), Id::ZERO);
        assert_eq!(graph.rate(fixed, &rates), Id::ZERO);
        let sine = graph.unary(Operation::Sine, angle);
        let result = graph.multiply(sine, resting);
        assert_eq!(graph.angles([result]), BTreeSet::from([angle]));
    }
}
