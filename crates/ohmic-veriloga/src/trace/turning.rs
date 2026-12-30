//! What goes round and round, such as the phase of an oscillator. A time step that takes a whole
//! turn comes back to where it began, and nothing at its ends shows that it missed something.

use std::collections::HashMap;
use std::f64::consts::TAU;

use super::{Event, Tracer};
use crate::graph::{Id, Node, Operation, Source};

/// The part of a turn that the next time step may take. With ten points in a turn, the parabola through
/// three of them shows a peak of a sine up to 0.99 of its height. With five that ends at 0.94.
pub(crate) const TURN: f64 = 0.1;
/// The most that a step may have taken when its end is known. Below one half, a sine around zero
/// crosses it once at most.
pub(crate) const MOST_TURN: f64 = 0.4;

impl Tracer<'_> {
    /// Lets time steps follow something that turns so many times in a second.
    pub(super) fn note_turning(&mut self, rate: Id) {
        let path = self.path;
        let graph = self.graph();
        let rate = graph.unary(Operation::Absolute, rate);
        let largest = graph.literal(f64::MAX);
        // What is infinite or no number limits nothing.
        let moves = graph.binary(Operation::Less, Id::ZERO, rate);
        let is_finite = graph.binary(Operation::LessEqual, rate, largest);
        let counts = graph.binary(Operation::And, moves, is_finite);
        let counts = graph.binary(Operation::And, path, counts);
        if counts == Id::ZERO {
            return;
        }
        let share = graph.literal(TURN);
        let step = graph.divide(share, rate);
        let rate = graph.select(counts, rate, Id::ZERO);
        self.out.events.push((counts, Event::BoundStep(step)));
        self.out.memory.turning.push(rate);
    }

    /// Follows the angle of each sine, cosine and tangent, as far as it moves with time or an integral,
    /// if the model waits for something to cross zero.
    pub(super) fn follow_angles(&mut self) {
        if !self.out.memory.awaits_zero {
            return;
        }
        let mut rates = HashMap::new();
        for index in 0..self.out.integrals.len() {
            let (extra, slope) = (self.out.integrals[index].extra, self.out.integrals[index].slope);
            let value = self.extra_axis(extra);
            if let Node::Live(Source::Axis(axis)) = self.graph().node(value) {
                rates.insert(axis, slope);
            }
        }
        let turn = self.graph().literal(TAU);
        for angle in self.out.graph.angles(self.out.results()) {
            let rate = self.graph().rate(angle, &rates);
            let turns = self.graph().divide(rate, turn);
            self.note_turning(turns);
        }
    }
}
