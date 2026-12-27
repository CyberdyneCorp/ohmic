//! What a program does for one value: an operation, or several at once.
//!
//! A product with a single use is calculated together with the sum it goes into. That
//! saves a step and a register, and the result is the same to the last bit, since both
//! operations still round.

use std::collections::{HashMap, HashSet};

use super::resolve;
use crate::graph::{Graph, Id, Node, Operation};

/// The most operands of an instruction.
pub(super) const OPERANDS: usize = 4;

/// What to calculate from up to four numbers `a`, `b`, `c` and `d`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Instruction {
    Plain(Operation),
    /// `a * b + c`
    ProductPlus,
    /// `a * b - c`
    ProductMinus,
    /// `c - a * b`
    MinusProduct,
    /// `a * b + c * d`
    ProductsSum,
    /// `a * b - c * d`
    ProductsDifference,
    /// `(a * b) * c`
    ProductTimes,
    /// `(c - a * b) * d`
    MinusProductTimes,
}

impl Instruction {
    /// How many operands it has.
    pub(super) const fn arity(self) -> usize {
        match self {
            Self::Plain(operation) => operation.arity(),
            Self::ProductPlus | Self::ProductMinus | Self::MinusProduct | Self::ProductTimes => 3,
            Self::ProductsSum | Self::ProductsDifference | Self::MinusProductTimes => 4,
        }
    }
}

/// Values that are calculated within the only one that uses them.
#[derive(Debug, Default)]
pub(super) struct Folded(HashSet<Id>);

impl Folded {
    /// Decides for the values that a program needs, given how often each is used.
    pub(super) fn new(graph: &Graph, uses: &HashMap<Id, usize>) -> Self {
        let mut folded = Self::default();
        // Users come after what they use, so each decides before its operands do.
        let mut order: Vec<Id> = uses.keys().copied().collect();
        order.sort_unstable();
        for id in order.into_iter().rev() {
            let Node::Apply(operation, operands) = graph.node(id) else { continue };
            let [a, b, _] = operands.map(|id| resolve(graph, id));
            let is_free = |inner: Id, wanted: Operation| {
                graph.is_live(inner)
                    && uses.get(&inner) == Some(&1)
                    && graph.region(inner) == graph.region(id)
                    && matches!(graph.node(inner), Node::Apply(found, _) if found == wanted)
            };
            let is_inside = folded.0.contains(&id);
            match operation {
                Operation::Add | Operation::Subtract if !is_inside => {
                    let products =
                        [a, b].into_iter().filter(|id| is_free(*id, Operation::Multiply));
                    folded.0.extend(products);
                }
                // `(c - a * b) * d` keeps its difference, whose product must be free.
                Operation::Multiply if !is_inside => {
                    let is_difference = |inner: Id| {
                        let Node::Apply(_, [_, product, _]) = graph.node(inner) else {
                            return false;
                        };
                        is_free(inner, Operation::Subtract)
                            && is_free(resolve(graph, product), Operation::Multiply)
                    };
                    let inner = [a, b].into_iter().find(|id| is_difference(*id));
                    let inner = inner.or_else(|| {
                        [a, b].into_iter().find(|id| is_free(*id, Operation::Multiply))
                    });
                    folded.0.extend(inner);
                }
                Operation::Subtract if is_free(b, Operation::Multiply) => {
                    folded.0.insert(b);
                }
                _ => {}
            }
        }
        folded
    }

    /// The operands of a product that is calculated within its user.
    fn product(&self, graph: &Graph, id: Id) -> Option<[Id; 2]> {
        match graph.node(id) {
            Node::Apply(Operation::Multiply, [a, b, _]) if self.0.contains(&id) => {
                Some([resolve(graph, a), resolve(graph, b)])
            }
            _ => None,
        }
    }

    /// The instruction for an operation, with its operands. Those beyond its arity
    /// repeat the first one.
    pub(super) fn instruction(
        &self,
        graph: &Graph,
        operation: Operation,
        operands: [Id; 3],
    ) -> (Instruction, [Id; OPERANDS]) {
        let [a, b, c] = operands.map(|id| resolve(graph, id));
        let products = [a, b].map(|id| self.product(graph, id));
        match (operation, products) {
            (Operation::Add, [Some([a, b]), Some([c, d])]) => {
                (Instruction::ProductsSum, [a, b, c, d])
            }
            (Operation::Add, [Some([x, y]), None]) => (Instruction::ProductPlus, [x, y, b, x]),
            (Operation::Add, [None, Some([x, y])]) => (Instruction::ProductPlus, [x, y, a, x]),
            (Operation::Subtract, [Some([a, b]), Some([c, d])]) => {
                (Instruction::ProductsDifference, [a, b, c, d])
            }
            (Operation::Subtract, [Some([x, y]), None]) => {
                (Instruction::ProductMinus, [x, y, b, x])
            }
            (Operation::Subtract, [None, Some([x, y])]) => {
                (Instruction::MinusProduct, [x, y, a, x])
            }
            (Operation::Multiply, [Some([x, y]), None]) => {
                (Instruction::ProductTimes, [x, y, b, x])
            }
            (Operation::Multiply, [None, Some([x, y])]) => {
                (Instruction::ProductTimes, [x, y, a, x])
            }
            (Operation::Multiply, _) => {
                for (inner, other) in [(a, b), (b, a)] {
                    if let Node::Apply(Operation::Subtract, [from, product, _]) = graph.node(inner)
                        && self.0.contains(&inner)
                        && let Some([x, y]) = self.product(graph, resolve(graph, product))
                    {
                        let from = resolve(graph, from);
                        return (Instruction::MinusProductTimes, [x, y, from, other]);
                    }
                }
                (Instruction::Plain(operation), [a, b, a, a])
            }
            _ => {
                let mut found = [a; OPERANDS];
                found[..operation.arity()].copy_from_slice(&[a, b, c][..operation.arity()]);
                (Instruction::Plain(operation), found)
            }
        }
    }
}
