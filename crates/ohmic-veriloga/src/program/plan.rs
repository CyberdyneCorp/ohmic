//! The order of calculation.
//!
//! What only one side of a choice needs is put into a block that is skipped when no
//! device takes that side. A value belongs into the block of a condition if every use
//! of it does. Blocks for the same condition are joined where possible.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::instruction::{Folded, Instruction};
use super::{arrange, resolve};
use crate::graph::{Graph, Id, LoopId, Node, Operation};

/// Blocks with less work than this are not worth a branch. An addition counts 1. A block has steps
/// of its own, and each step costs as much as several additions: with 16 here, the program of a
/// PSP103 transistor has 70 % more steps than with 64.
const LEAST_WORK: usize = 64;
/// The work of an exponential and the like.
const SLOW_WORK: usize = 16;

/// What to do, in order.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    /// Calculate a value.
    Value(Id),
    /// Do the rest only if the truth of the value is this for some device.
    Block(Id, bool, Vec<Action>),
    /// Repeat: first the test, then, while the condition holds, the body. Only these
    /// variables of the loop matter.
    Loop(LoopId, Vec<u32>, [Vec<Action>; 2]),
}

/// Plans the calculation of some values. Also tells which are part of others.
pub(super) fn plan(graph: &Graph, roots: &[Id]) -> (Vec<Action>, Folded) {
    let folded = Folded::default();
    let mut planner = Planner { graph, folded, needed: HashSet::new(), loops: HashMap::new() };
    let uses = planner.find_needed(roots);
    planner.folded = Folded::new(graph, &uses);
    // With these values gone, their users need other ones.
    planner.needed.clear();
    planner.loops.clear();
    planner.find_needed(roots);
    let actions = planner.region(None, roots, None, &HashSet::new());
    (actions, planner.folded)
}

/// Something in one region: a value, or a whole loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Item {
    Value(Id),
    Loop(LoopId),
}

pub(super) struct Planner<'a> {
    pub(super) graph: &'a Graph,
    folded: Folded,
    /// Live values that the results depend on.
    needed: HashSet<Id>,
    /// For each loop in use, needed values that it uses from outside or has inside.
    loops: HashMap<LoopId, BTreeSet<Id>>,
}

impl Planner<'_> {
    /// All live values that a value needs, those of the last pass of a loop included.
    pub(super) fn operands(&self, id: Id) -> Vec<Id> {
        let operands = match self.graph.node(id) {
            Node::Apply(operation, operands) => {
                let (instruction, operands) =
                    self.folded.instruction(self.graph, operation, operands);
                operands[..instruction.arity()].to_vec()
            }
            Node::Carried(which, index) => {
                self.graph.find_loop(which).carried[index as usize].to_vec()
            }
            Node::Final(which, index) => {
                let found = self.graph.find_loop(which);
                let [first, next] = found.carried[index as usize];
                vec![first, next, found.condition]
            }
            _ => Vec::new(),
        };
        operands
            .into_iter()
            .map(|id| resolve(self.graph, id))
            .filter(|id| self.graph.is_live(*id))
            .collect()
    }

    /// Finds what the results depend on, and how often each value is used.
    fn find_needed(&mut self, roots: &[Id]) -> HashMap<Id, usize> {
        let mut uses: HashMap<Id, usize> = HashMap::new();
        let mut waiting: Vec<Id> = roots
            .iter()
            .map(|id| resolve(self.graph, *id))
            .filter(|id| self.graph.is_live(*id))
            .collect();
        waiting.iter().for_each(|id| *uses.entry(*id).or_default() += 1);
        while let Some(id) = waiting.pop() {
            if self.needed.insert(id) {
                let operands = self.operands(id);
                operands.iter().for_each(|id| *uses.entry(*id).or_default() += 1);
                self.note_loops(id, &operands);
                waiting.extend(operands);
            }
        }
        uses
    }

    /// Remembers for every loop around a value what the value uses.
    fn note_loops(&mut self, id: Id, operands: &[Id]) {
        let own = match self.graph.node(id) {
            Node::Final(which, _) => Some(which),
            _ => self.graph.region(id),
        };
        let mut region = own;
        while let Some(which) = region {
            let used = self.loops.entry(which).or_default();
            used.extend(operands);
            region = self.graph.find_loop(which).outer;
        }
    }

    /// Plans what changes in a loop but in none inside it, for some results. The
    /// test of a loop has no blocks, since its body may use everything from there.
    fn region(
        &self,
        region: Option<LoopId>,
        roots: &[Id],
        test: Option<&mut HashSet<Item>>,
        done: &HashSet<Item>,
    ) -> Vec<Action> {
        let mut items = self.order(region, roots, done);
        items.find_blocks(self.graph, test.is_none());
        let is_done = vec![false; items.list.len()];
        let mut writer = Writer { planner: self, items, is_done };
        let mut out = Vec::new();
        let all: Vec<usize> = (0..writer.items.list.len()).collect();
        writer.write(&all, 0, Allowed::All(&all), &mut out);
        let out = arrange::arrange(self, out);
        if let Some(test) = test {
            test.extend(writer.items.list.iter().copied());
        }
        out
    }

    /// The item that calculates a value, if this region does it.
    fn item(&self, region: Option<LoopId>, id: Id) -> Option<Item> {
        if self.graph.region(id) != region {
            return None;
        }
        match self.graph.node(id) {
            Node::Final(which, _) => Some(Item::Loop(which)),
            Node::Carried(..) | Node::Live(_) => None,
            _ => Some(Item::Value(id)),
        }
    }

    fn dependences(&self, region: Option<LoopId>, item: Item) -> Vec<Item> {
        let used: Vec<Id> = match item {
            Item::Value(id) => self.operands(id),
            Item::Loop(which) => self.loops.get(&which).into_iter().flatten().copied().collect(),
        };
        used.into_iter()
            .filter_map(|id| self.item(region, id))
            .filter(|other| *other != item)
            .collect()
    }

    /// Lists what the roots need, operands first.
    fn order(&self, region: Option<LoopId>, roots: &[Id], done: &HashSet<Item>) -> Items {
        let mut items = Items::default();
        let mut opened = HashSet::new();
        for root in roots {
            let root = resolve(self.graph, *root);
            let mut waiting: Vec<Item> = self.item(region, root).into_iter().collect();
            if !self.graph.is_live(root) {
                continue;
            }
            while let Some(&item) = waiting.last() {
                if items.places.contains_key(&item) || done.contains(&item) {
                    waiting.pop();
                } else if opened.insert(item) {
                    waiting.extend(self.dependences(region, item).into_iter().rev());
                } else {
                    waiting.pop();
                    items.places.insert(item, items.list.len());
                    items.list.push(item);
                }
            }
            if let Some(place) = self.item(region, root).and_then(|item| items.places.get(&item)) {
                items.roots.insert(*place);
            }
        }
        items.uses = items
            .list
            .iter()
            .map(|item| {
                let used = self.dependences(region, *item).into_iter();
                used.filter_map(|item| items.places.get(&item).copied()).collect()
            })
            .collect();
        items
    }
}

/// A condition around items, inside another one.
#[derive(Clone, Copy, Debug)]
struct Guard {
    parent: usize,
    depth: usize,
    condition: Id,
    expected: bool,
}

#[derive(Debug, Default)]
struct Items {
    list: Vec<Item>,
    places: HashMap<Item, usize>,
    /// What each one uses, by place. These are always before it.
    uses: Vec<Vec<usize>>,
    roots: HashSet<usize>,
    /// The first one stands for no condition.
    guards: Vec<Guard>,
    /// The guard of each item.
    inside: Vec<usize>,
}

impl Items {
    /// Finds the innermost condition under which each item is used.
    fn find_blocks(&mut self, graph: &Graph, may_skip: bool) {
        self.guards = vec![Guard { parent: 0, depth: 0, condition: Id::ZERO, expected: true }];
        self.inside = vec![0; self.list.len()];
        if !may_skip {
            return;
        }
        let mut known = HashMap::new();
        let mut inside: Vec<Option<usize>> = vec![None; self.list.len()];
        for place in (0..self.list.len()).rev() {
            let own = if self.roots.contains(&place) { 0 } else { inside[place].unwrap_or(0) };
            inside[place] = Some(own);
            for (used, condition) in self.uses_with_conditions(graph, place) {
                let guard = match condition {
                    Some(condition) => *known.entry((own, condition)).or_insert_with(|| {
                        let depth = self.guards[own].depth + 1;
                        let (condition, expected) = condition;
                        self.guards.push(Guard { parent: own, depth, condition, expected });
                        self.guards.len() - 1
                    }),
                    None => own,
                };
                inside[used] = Some(inside[used].map_or(guard, |other| self.common(guard, other)));
            }
        }
        self.inside = inside.into_iter().map(|guard| guard.unwrap_or(0)).collect();
        self.drop_small(graph);
    }

    fn uses_with_conditions(
        &self,
        graph: &Graph,
        place: usize,
    ) -> Vec<(usize, Option<(Id, bool)>)> {
        if let Item::Value(id) = self.list[place]
            && let Node::Apply(Operation::Select, operands) = graph.node(id)
        {
            let [condition, yes, no] = operands.map(|id| resolve(graph, id));
            let place_of = |id: Id| {
                let item = match graph.node(id) {
                    Node::Final(which, _) => Item::Loop(which),
                    _ => Item::Value(id),
                };
                self.places.get(&item).copied()
            };
            let sides =
                [(condition, None), (yes, Some((condition, true))), (no, Some((condition, false)))];
            return sides
                .into_iter()
                .filter_map(|(id, side)| Some((place_of(id)?, side)))
                .collect();
        }
        self.uses[place].iter().map(|used| (*used, None)).collect()
    }

    /// The innermost guard around two others.
    fn common(&self, mut a: usize, mut b: usize) -> usize {
        while a != b {
            if self.guards[a].depth >= self.guards[b].depth {
                a = self.guards[a].parent;
            } else {
                b = self.guards[b].parent;
            }
        }
        a
    }

    /// Joins blocks that take little work with what is around them.
    fn drop_small(&mut self, graph: &Graph) {
        let mut work = vec![0; self.guards.len()];
        for (item, guard) in self.list.iter().zip(&self.inside) {
            work[*guard] += match item {
                Item::Loop(_) => LEAST_WORK,
                Item::Value(id) => match graph.node(*id) {
                    Node::Apply(operation, _) if operation.is_slow() => SLOW_WORK,
                    _ => 1,
                },
            };
        }
        // Guards come after those around them.
        for guard in (1..self.guards.len()).rev() {
            work[self.guards[guard].parent] += work[guard];
        }
        let mut kept: Vec<usize> = (0..self.guards.len()).collect();
        for guard in 1..self.guards.len() {
            let parent = kept[self.guards[guard].parent];
            self.guards[guard].parent = parent;
            self.guards[guard].depth = self.guards[parent].depth + 1;
            if work[guard] < LEAST_WORK {
                kept[guard] = parent;
            }
        }
        self.inside.iter_mut().for_each(|guard| *guard = kept[*guard]);
    }

    fn is_inside(&self, place: usize, guard: usize) -> bool {
        self.common(self.inside[place], guard) == guard
    }
}

struct Writer<'a> {
    planner: &'a Planner<'a>,
    items: Items,
    is_done: Vec<bool>,
}

/// Which items a block may have.
#[derive(Clone, Copy)]
enum Allowed<'a> {
    /// All of these.
    All(&'a [usize]),
    /// Those of the present list that come before the item that needs the block. Then
    /// everything they need is written already.
    Earlier,
}

impl Writer<'_> {
    /// Writes those of the items that belong to this guard and to none inside it.
    /// The places are in order.
    fn write(&mut self, places: &[usize], guard: usize, allowed: Allowed, out: &mut Vec<Action>) {
        for &place in places {
            if self.is_done[place] || self.items.inside[place] != guard {
                continue;
            }
            let allowed = match allowed {
                Allowed::All(list) => list,
                Allowed::Earlier => &places[..places.partition_point(|other| *other < place)],
            };
            for used in self.items.uses[place].clone() {
                while !self.is_done[used] {
                    self.open(used, guard, allowed, out);
                }
            }
            self.is_done[place] = true;
            out.push(match self.items.list[place] {
                Item::Value(id) => Action::Value(id),
                Item::Loop(which) => self.write_loop(which),
            });
        }
    }

    fn write_loop(&self, which: LoopId) -> Action {
        let planner = self.planner;
        let found = planner.graph.find_loop(which);
        let mut done = HashSet::new();
        let nothing = HashSet::new();
        let test = planner.region(Some(which), &[found.condition], Some(&mut done), &nothing);
        let used: Vec<u32> = (0..found.carried.len() as u32)
            .filter(|index| planner.carries(which, *index))
            .collect();
        let next: Vec<Id> = used.iter().map(|index| found.carried[*index as usize][1]).collect();
        let body = planner.region(Some(which), &next, None, &done);
        Action::Loop(which, used, [test, body])
    }

    /// Writes a block with the item `wanted`, which lies inside `around`, and as many
    /// others as possible. If the item needs something that needs a part of the block,
    /// it comes in the next one.
    fn open(&mut self, wanted: usize, around: usize, allowed: &[usize], out: &mut Vec<Action>) {
        let mut guard = self.items.inside[wanted];
        while guard != 0 && self.items.guards[guard].parent != around {
            guard = self.items.guards[guard].parent;
        }
        let is_mine = |place: &usize| !self.is_done[*place] && self.items.is_inside(*place, guard);
        let members: Vec<usize> = allowed.iter().copied().filter(is_mine).collect();
        let involved = self.involved(&members);
        let is_member: HashSet<usize> = members.iter().copied().collect();
        // Members can be written now if nothing outside that they need has to wait for
        // another member.
        let mut is_ready: HashMap<usize, bool> = HashMap::new();
        for place in &involved {
            let inside = self.items.is_inside(*place, guard);
            let mut ready = !inside || is_member.contains(place);
            for used in self.items.uses[*place].iter().filter(|used| !self.is_done[**used]) {
                let is_other = !inside && self.items.is_inside(*used, guard);
                ready &= !is_other && is_ready.get(used).copied().unwrap_or(false);
            }
            is_ready.insert(*place, ready);
        }
        let ready: Vec<usize> = members.iter().copied().filter(|place| is_ready[place]).collect();
        if ready.is_empty() {
            // This cannot happen; without a block it would still be right.
            debug_assert!(false, "a block that waits for itself");
            let needed = self.involved(&[wanted]);
            needed.iter().for_each(|place| self.items.inside[*place] = around);
            return self.write(&needed, around, Allowed::Earlier, out);
        }
        let before = self.involved(&ready);
        self.write(&before, around, Allowed::Earlier, out);
        let mut block = Vec::new();
        self.write(&ready, guard, Allowed::All(&ready), &mut block);
        let Guard { condition, expected, .. } = self.items.guards[guard];
        out.push(Action::Block(condition, expected, block));
    }

    /// The items and everything that they need and that is not written yet, in order.
    fn involved(&self, places: &[usize]) -> Vec<usize> {
        let mut found: BTreeSet<usize> = BTreeSet::new();
        let mut waiting = places.to_vec();
        while let Some(place) = waiting.pop() {
            if !self.is_done[place] && found.insert(place) {
                waiting.extend(&self.items.uses[place]);
            }
        }
        found.into_iter().collect()
    }
}

/// What the arrangement of actions needs to know.
impl Planner<'_> {
    /// What an action does, if it calculates a single value.
    pub(super) fn instruction(&self, action: &Action) -> Option<Instruction> {
        let Action::Value(id) = action else { return None };
        let Node::Apply(operation, operands) = self.graph.node(*id) else { return None };
        Some(self.folded.instruction(self.graph, operation, operands).0)
    }

    /// Names everything that an action makes for others.
    pub(super) fn made(&self, action: &Action, take: &mut dyn FnMut(Item)) {
        match action {
            Action::Value(id) => take(Item::Value(*id)),
            Action::Block(_, _, inside) => inside.iter().for_each(|one| self.made(one, take)),
            Action::Loop(which, ..) => take(Item::Loop(*which)),
        }
    }

    /// Names everything that an action uses, also what it makes itself.
    pub(super) fn used(&self, action: &Action, take: &mut dyn FnMut(Item)) {
        let mut name = |id: Id| {
            let id = resolve(self.graph, id);
            match self.graph.node(id) {
                Node::Final(which, _) => take(Item::Loop(which)),
                _ => take(Item::Value(id)),
            }
        };
        match action {
            Action::Value(id) => self.operands(*id).into_iter().for_each(name),
            Action::Block(condition, _, inside) => {
                name(*condition);
                inside.iter().for_each(|one| self.used(one, take));
            }
            Action::Loop(which, ..) => {
                self.loops.get(which).into_iter().flatten().for_each(|id| name(*id));
            }
        }
    }

    /// Whether a variable of a loop has any use.
    fn carries(&self, which: LoopId, index: u32) -> bool {
        let nodes = [Node::Carried(which, index), Node::Final(which, index)];
        nodes.iter().any(|node| self.graph.find(*node).is_some_and(|id| self.needed.contains(&id)))
    }
}
