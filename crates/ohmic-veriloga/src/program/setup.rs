//! The part of a calculation that is done once for each device.

use std::collections::HashMap;

use crate::graph::{Graph, Guard, Id, Node, Operation};

/// Collects the fixed values that programs and others need.
#[derive(Debug, Default)]
pub(crate) struct FixedTable {
    places: HashMap<Id, u32>,
    list: Vec<Id>,
}

impl FixedTable {
    /// The place of a value in the table of a device.
    pub(crate) fn place(&mut self, id: Id) -> u32 {
        let next = self.list.len() as u32;
        let place = *self.places.entry(id).or_insert(next);
        if place == next {
            self.list.push(id);
        }
        place
    }
}

/// Calculates the table of fixed values of a device from its settings.
#[derive(Clone, Debug)]
pub(crate) struct Setup {
    settings: usize,
    /// Follow the settings.
    literals: Vec<f64>,
    /// Follow the literals, one value each.
    steps: Vec<(Operation, [u32; 3])>,
    /// Which values the table has.
    table: Vec<u32>,
    truths: Vec<(u32, bool)>,
    numbers: Vec<(u32, f64)>,
}

impl Setup {
    /// Makes the calculation for the values in the table, for a device with so many
    /// settings.
    pub(crate) fn new(graph: &Graph, table: &FixedTable, settings: usize) -> Self {
        let mut needed = vec![false; graph.len()];
        for id in &table.list {
            needed[id.index()] = true;
        }
        for guard in graph.guards() {
            let (Guard::Truth(id, _) | Guard::Equals(id, _)) = guard;
            needed[id.index()] = true;
        }
        // Operands come before what uses them.
        for index in (0..graph.len()).rev().filter(|index| needed[*index]).collect::<Vec<_>>() {
            mark_operands(graph, Id::new(index), &mut needed);
        }
        let mut literals = Vec::new();
        let mut places = HashMap::new();
        for id in (0..graph.len()).map(Id::new).filter(|id| needed[id.index()]) {
            match graph.node(id) {
                Node::Setting(index) => {
                    places.insert(id, index);
                }
                Node::Literal(bits) => {
                    places.insert(id, (settings + literals.len()) as u32);
                    literals.push(f64::from_bits(bits));
                }
                _ => {}
            }
        }
        let mut steps = Vec::new();
        for id in (0..graph.len()).map(Id::new).filter(|id| needed[id.index()]) {
            if let Node::Apply(operation, operands) = graph.node(id) {
                places.insert(id, (settings + literals.len() + steps.len()) as u32);
                let first = places.get(&operands[0]).copied().unwrap_or(0);
                let mut found = [first; 3];
                for (found, id) in found.iter_mut().zip(&operands[..operation.arity()]) {
                    *found = places.get(id).copied().unwrap_or(0);
                }
                steps.push((operation, found));
            }
        }
        let place = |id: &Id| places.get(id).copied().unwrap_or(0);
        let mut setup = Self {
            settings,
            literals,
            steps,
            table: table.list.iter().map(place).collect(),
            truths: Vec::new(),
            numbers: Vec::new(),
        };
        for guard in graph.guards() {
            match guard {
                Guard::Truth(id, truth) => setup.truths.push((place(id), *truth)),
                Guard::Equals(id, number) => setup.numbers.push((place(id), *number)),
            }
        }
        setup
    }

    /// The table for a device, or nothing if the programs are not right for it.
    pub(crate) fn run(&self, settings: &[f64]) -> Option<Vec<f64>> {
        let mut values = Vec::with_capacity(self.settings + self.literals.len() + self.steps.len());
        values.extend_from_slice(settings);
        values.extend_from_slice(&self.literals);
        for (operation, operands) in &self.steps {
            values.push(operation.apply(operands.map(|at| values[at as usize])));
        }
        let holds = self.truths.iter().all(|(at, truth)| (values[*at as usize] != 0.0) == *truth);
        let equals = |(at, number): &(u32, f64)| {
            let value = values[*at as usize];
            value == *number || (value.is_nan() && number.is_nan())
        };
        if !holds || !self.numbers.iter().all(equals) {
            return None;
        }
        Some(self.table.iter().map(|at| values[*at as usize]).collect())
    }
}

fn mark_operands(graph: &Graph, id: Id, needed: &mut [bool]) {
    let mut waiting = vec![id];
    while let Some(id) = waiting.pop() {
        if let Node::Apply(operation, operands) = graph.node(id) {
            for operand in &operands[..operation.arity()] {
                if !std::mem::replace(&mut needed[operand.index()], true) {
                    waiting.push(*operand);
                }
            }
        }
    }
}
