//! Loops whose end depends on the solution, which no graph can unroll.

use std::collections::HashMap;

use super::derive::By;
use super::{Axes, Graph, Id, Node, bit};

/// A loop in [`Graph::loops`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct LoopId(u32);

/// A loop: its condition and the variables that change from pass to pass.
#[derive(Clone, Debug, Default)]
pub(crate) struct Loop {
    /// Each variable: its value before the loop, and that at the end of a pass.
    pub(crate) carried: Vec<[Id; 2]>,
    /// Another pass follows while this is not zero.
    pub(crate) condition: Id,
    /// The loop around it.
    pub(crate) outer: Option<LoopId>,
    /// The first value that was made inside.
    begin: usize,
    extension: Option<Extension>,
}

/// A loop that calculates the same and the derivatives, and where these are: by the
/// position of the value and the axis.
type Extension = (LoopId, HashMap<(u32, u32), u32>);

impl Default for Id {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Graph {
    /// A loop by its number.
    pub(crate) fn find_loop(&self, which: LoopId) -> &Loop {
        &self.loops[which.0 as usize]
    }

    /// How many loops are around the inside of this one, itself included.
    fn depth(&self, region: Option<LoopId>) -> usize {
        std::iter::successors(region, |which| self.find_loop(*which).outer).count()
    }

    /// The inner one of two regions, one of which contains the other.
    pub(super) fn deeper(&self, a: Option<LoopId>, b: Option<LoopId>) -> Option<LoopId> {
        if a == b || self.depth(a) >= self.depth(b) { a } else { b }
    }

    /// Whether the region is this loop or lies inside it.
    pub(crate) fn is_inside(&self, region: Option<LoopId>, which: LoopId) -> bool {
        std::iter::successors(region, |inner| self.find_loop(*inner).outer).any(|one| one == which)
    }

    /// Begins a loop over variables with these values. Returns their values at the
    /// beginning of a pass.
    pub(crate) fn begin_loop(&mut self, first: &[Id]) -> (LoopId, Vec<Id>) {
        let which = LoopId(self.loops.len() as u32);
        let carried = first.iter().map(|id| [*id, Id::ZERO]).collect();
        let begin = self.entries.len();
        self.loops.push(Loop { carried, outer: self.inside, begin, ..Loop::default() });
        self.inside = Some(which);
        // What they depend on shows at the end; until then it is everything.
        let nodes = (0..first.len() as u32).map(|index| Node::Carried(which, index));
        (which, nodes.map(|node| self.enter(node, None, Axes::MAX, Some(which))).collect())
    }

    /// Ends the loop that began last. Returns the values after the last pass.
    pub(crate) fn end_loop(&mut self, which: LoopId, condition: Id, next: &[Id]) -> Vec<Id> {
        let entry = &mut self.loops[which.0 as usize];
        entry.condition = condition;
        for (carried, next) in entry.carried.iter_mut().zip(next) {
            carried[1] = *next;
        }
        self.inside = entry.outer;
        self.find_axes(which);
        let axes: Vec<Axes> =
            next.iter().enumerate().map(|(index, _)| self.carried_axes(which, index)).collect();
        let nodes = axes.into_iter().enumerate();
        nodes
            .map(|(index, axes)| {
                self.enter(Node::Final(which, index as u32), None, axes, self.inside)
            })
            .collect()
    }

    fn carried_axes(&self, which: LoopId, index: usize) -> Axes {
        let id = self.known.get(&Node::Carried(which, index as u32));
        id.map_or(0, |id| self.entries[id.index()].axes)
    }

    /// Finds the axes that the values in a loop depend on: the least sets for which
    /// each value has all axes of its operands.
    fn find_axes(&mut self, which: LoopId) {
        let begin = self.find_loop(which).begin;
        for at in begin..self.entries.len() {
            if matches!(
                self.entries[at].node,
                Node::Apply(..) | Node::Carried(..) | Node::Final(..)
            ) {
                self.entries[at].axes = 0;
            }
        }
        let mut has_changed = true;
        while has_changed {
            has_changed = false;
            for at in begin..self.entries.len() {
                let axes = match self.entries[at].node {
                    Node::Apply(operation, operands) => self.axes_of(operation, operands),
                    Node::Carried(which, index) => {
                        let ends = self.find_loop(which).carried[index as usize];
                        ends.iter().fold(0, |axes, id| axes | self.entries[id.index()].axes)
                    }
                    Node::Final(which, index) => self.carried_axes(which, index as usize),
                    _ => continue,
                };
                has_changed |= axes != self.entries[at].axes;
                self.entries[at].axes = axes;
            }
        }
    }

    /// The derivative of a variable after a loop.
    pub(super) fn derive_loop(&mut self, which: LoopId, index: u32, axis: u32) -> Id {
        if self.find_loop(which).extension.is_none() {
            let extension = self.extend(which);
            self.loops[which.0 as usize].extension = Some(extension);
        }
        let place = self.find_loop(which).extension.as_ref().and_then(|(extended, places)| {
            Some(Node::Final(*extended, *places.get(&(index, axis))?))
        });
        place.and_then(|node| self.known.get(&node).copied()).unwrap_or(Id::ZERO)
    }

    /// The value to calculate in the place of another one: a limited voltage is just
    /// its value, and of a loop with derivatives only the one with them is run.
    pub(crate) fn replaced(&self, id: Id) -> Id {
        let mut id = id;
        loop {
            id = match self.node(id) {
                Node::Limited(_, value) => value,
                Node::Final(which, index) => match &self.find_loop(which).extension {
                    Some((extended, _)) => match self.find(Node::Final(*extended, index)) {
                        Some(id) => id,
                        None => return id,
                    },
                    None => return id,
                },
                _ => return id,
            }
        }
    }

    /// Makes a loop with the variables of another one and all their derivatives.
    fn extend(&mut self, which: LoopId) -> (LoopId, HashMap<(u32, u32), u32>) {
        let original = self.find_loop(which).clone();
        let count = original.carried.len();
        let mut pairs = Vec::new();
        for index in 0..count {
            let axes = self.carried_axes(which, index);
            pairs.extend((0..self.axes).filter(|k| axes & bit(*k) != 0).map(|k| (index as u32, k)));
        }
        let mut first: Vec<Id> = original.carried.iter().map(|[first, _]| *first).collect();
        for (index, axis) in &pairs {
            let slope = self.derive(original.carried[*index as usize][0], *axis);
            first.push(slope);
        }
        let around = std::mem::replace(&mut self.inside, original.outer);
        let (extended, carried) = self.begin_loop(&first);
        for (index, id) in carried.iter().enumerate().take(count) {
            self.entries[id.index()].axes = self.carried_axes(which, index);
        }
        for ((index, axis), slope) in pairs.iter().zip(&carried[count..]) {
            self.slopes.insert((carried[*index as usize], By::Axis(*axis)), *slope);
        }
        let mut copies = HashMap::new();
        self.replace_carried(which, &carried, &mut copies);
        let condition = self.copy(original.condition, which, &mut copies);
        let mut next: Vec<Id> = Vec::new();
        for [_, end] in &original.carried {
            let end = self.copy(*end, which, &mut copies);
            next.push(end);
        }
        for (index, axis) in &pairs {
            let slope = self.derive(next[*index as usize], *axis);
            next.push(slope);
        }
        self.end_loop(extended, condition, &next);
        self.inside = around;
        let places = pairs.into_iter().zip(count as u32..).collect();
        (extended, places)
    }

    fn replace_carried(&self, which: LoopId, by: &[Id], copies: &mut HashMap<Id, Id>) {
        let count = self.find_loop(which).carried.len();
        for (index, id) in by.iter().enumerate().take(count) {
            if let Some(old) = self.known.get(&Node::Carried(which, index as u32)) {
                copies.insert(*old, *id);
            }
        }
    }

    /// Repeats a value of the inside of a loop with other operands.
    fn copy(&mut self, id: Id, inside: LoopId, copies: &mut HashMap<Id, Id>) -> Id {
        let mut waiting = vec![id];
        while let Some(&next) = waiting.last() {
            if copies.contains_key(&next) || !self.is_inside(self.region(next), inside) {
                waiting.pop();
                continue;
            }
            let copy = match self.node(next) {
                Node::Apply(operation, operands) => {
                    let missing = |id: &Id| {
                        !copies.contains_key(id) && self.is_inside(self.region(*id), inside)
                    };
                    let before = waiting.len();
                    waiting.extend(operands.iter().copied().filter(missing));
                    if waiting.len() > before {
                        continue;
                    }
                    let operands = operands.map(|id| copies.get(&id).copied().unwrap_or(id));
                    self.apply(operation, operands)
                }
                Node::Final(which, index) => {
                    let finals = self.copy_loop(which, inside, copies);
                    finals.get(index as usize).copied().unwrap_or(next)
                }
                _ => next,
            };
            copies.insert(next, copy);
            waiting.pop();
        }
        copies.get(&id).copied().unwrap_or(id)
    }

    /// Repeats a loop that lies inside another one.
    fn copy_loop(
        &mut self,
        which: LoopId,
        inside: LoopId,
        copies: &mut HashMap<Id, Id>,
    ) -> Vec<Id> {
        let original = self.find_loop(which).clone();
        let mut first = Vec::new();
        for [begin, _] in &original.carried {
            let begin = self.copy(*begin, inside, copies);
            first.push(begin);
        }
        let (copied, carried) = self.begin_loop(&first);
        self.replace_carried(which, &carried, copies);
        let condition = self.copy(original.condition, inside, copies);
        let mut next = Vec::new();
        for [_, end] in &original.carried {
            let end = self.copy(*end, inside, copies);
            next.push(end);
        }
        self.end_loop(copied, condition, &next)
    }
}
