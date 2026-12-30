//! What a model remembers from one point of an analysis to the next.
//!
//! The memory of a device is a list of numbers, the slots, which its equations read as
//! [`Source::Memory`]. While a point is calculated they stand still, so that a result
//! depends on the solution and on them alone. When the point is accepted, and only
//! then, they get new values from the results of the same graph: see
//! `crate::device::recall`. So neither an iteration nor a step that is repeated leaves a trace.

use std::collections::BTreeSet;

use super::{Cell, Event as Happening, Part, Tracer};
use crate::border::UNKNOWN;
use crate::form::{Event, ExprId, PrintKind, Side, Stmt, Target, Transition, Type, VariableId};
use crate::graph::{Id, Node, Operation, Source};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::structure::Extra;

/// Stands for a tolerance that the model leaves to the simulator.
pub(crate) const NO_TOLERANCE: f64 = -1.0;

/// A number that is replaced at every accepted point.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub(crate) slot: u32,
    /// Its value before the first point.
    pub(crate) initial: Id,
    /// Its value after a point.
    pub(crate) next: Id,
    /// The variable of the model, which changes by jumps, if it is one.
    pub(crate) variable: Option<VariableId>,
    /// It counts events for the digital half.
    pub(crate) is_counter: bool,
}

/// What an event waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WatchKind {
    /// The values are what crosses zero, the direction, the tolerances of time and value,
    /// and what enables it.
    Cross,
    /// The same.
    Above,
    /// The values are the start, the period, a tolerance, what enables it, and nothing.
    Timer,
    /// The value is a number from the digital half, whose change is the event.
    Change,
    /// The values are what moves, the distance, the tolerances of time and value, and what
    /// enables it. The side is the value at the last event.
    Moved,
}

/// How many values a [`Watch`] has.
pub(crate) const WATCHED: usize = 5;

/// An event that is looked for.
#[derive(Clone, Debug)]
pub(crate) struct Watch {
    pub(crate) kind: WatchKind,
    /// This slot is 1 while the event happens. The next one is for the simulator.
    pub(crate) slot: u32,
    pub(crate) values: [Id; WATCHED],
}

/// A `transition`. Its slot has the present value of the edges.
#[derive(Clone, Debug)]
pub(crate) struct Edges {
    pub(crate) slot: u32,
    /// The value that changes in steps, the delay, and the times of a rise and a fall.
    pub(crate) values: [Id; 4],
}

/// An `absdelay`.
///
/// Its input and output are unknowns, so that the output can follow from the input by a
/// factor for each frequency.
#[derive(Clone, Debug)]
pub(crate) struct Past {
    /// The first of [`PAST`] slots: a value and a factor of the delay, whose sum with the
    /// delay is the past value, then the value of the input at the last accepted point,
    /// and the delay at the first one.
    pub(crate) slot: u32,
    pub(crate) input: Id,
    pub(crate) delay: Id,
    /// The most that the delay can become, if that is the same at every point.
    pub(crate) longest: Option<Id>,
    /// The delay stays as it is at the first point.
    pub(crate) is_held: bool,
    /// The unknowns of input and output.
    pub(crate) extras: [u32; 2],
}

/// How many slots a [`Past`] has.
pub(crate) const PAST: u32 = 4;

/// Everything that a device remembers.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    /// How many slots there are.
    pub(crate) slots: u32,
    /// So many of the first ones belong to the digital half.
    pub(crate) outside: u32,
    /// The variables that both halves use, with the first slot of each.
    pub(crate) exchanged: Vec<(VariableId, u32)>,
    /// A slot that is 1 at the first point.
    pub(crate) first: Option<u32>,
    /// A slot with the time of the last accepted point.
    pub(crate) before: Option<u32>,
    pub(crate) kept: Vec<Kept>,
    /// Whether variables of the model are among these.
    pub(crate) keeps_variables: bool,
    pub(crate) watches: Vec<Watch>,
    pub(crate) edges: Vec<Edges>,
    pub(crate) pasts: Vec<Past>,
    /// Whether the model waits for something to cross zero.
    pub(crate) awaits_zero: bool,
    /// How many turns in a second what goes round takes.
    pub(crate) turning: Vec<Id>,
    /// What happens at events, with the condition of each.
    pub(crate) reactions: Vec<(Id, Happening)>,
}

impl Memory {
    pub(super) fn reserve(&mut self, count: u32) -> u32 {
        self.slots += count;
        self.slots - count
    }
}

impl Tracer<'_> {
    pub(super) fn slot(&mut self, slot: u32) -> Id {
        self.graph().live(Source::Memory(slot))
    }

    /// 1 at the first point of an analysis.
    fn first(&mut self) -> Id {
        let memory = &mut self.out.memory;
        let known = memory.first;
        let slot = known.unwrap_or_else(|| memory.reserve(1));
        memory.first = Some(slot);
        self.slot(slot)
    }

    /// The time of the last accepted point.
    fn before(&mut self) -> Id {
        let memory = &mut self.out.memory;
        let known = memory.before;
        let slot = known.unwrap_or_else(|| memory.reserve(1));
        memory.before = Some(slot);
        self.slot(slot)
    }

    /// Reserves slots for the variables that the digital half sets, before all others.
    pub(super) fn hear_variables(&mut self) {
        for (index, variable) in self.module.variables.iter().enumerate() {
            if variable.border != Some(Side::Outside) {
                continue;
            }
            let id = VariableId::new(index);
            let slot = self.out.memory.reserve(self.cells_of_variable(id).len() as u32);
            self.out.memory.exchanged.push((id, slot));
            self.out.memory.outside = self.out.memory.slots;
        }
    }

    /// The number of the digital half that is read here, if it is one. The simulation ends if
    /// the number is not known.
    pub(super) fn outside_number(&mut self, target: Target, place: Place) -> Checked<Option<Cell>> {
        let known = &self.module.variables[target.variable.index()];
        if known.border != Some(Side::Outside) {
            return Ok(None);
        }
        let slots = &self.out.memory.exchanged;
        let first = slots.iter().find(|(variable, _)| *variable == target.variable);
        let Some((_, first)) = first.copied() else { return Ok(None) };
        let raw = if let (Some(item), Some(elements)) = (target.item, known.elements) {
            let slots = first..first + elements.count as u32;
            let numbers: Vec<Cell> = slots.map(|slot| Cell::Whole(self.slot(slot))).collect();
            let number =
                self.element(item, elements, Type::Integer, |_, at| numbers[at].clone())?;
            let Cell::Whole(number) = number else { return Ok(None) };
            number
        } else {
            self.slot(first)
        };
        let mark = self.graph().literal(UNKNOWN);
        let is_unknown = self.graph().binary(Operation::Equal, raw, mark);
        let name = known.name.trim_end_matches("[]");
        let message = if known.value_type == Type::Integer {
            format!("`{name}` has bits here that are `x` or `z`")
        } else {
            format!("`{name}` is `wrealZState`, `wrealXState` or no number here")
        };
        self.mistake(is_unknown, place, message);
        let value = self.graph().select(is_unknown, Id::ZERO, raw);
        Ok(Some(if known.value_type == Type::Integer {
            Cell::Whole(value)
        } else {
            Cell::real(value)
        }))
    }

    /// Lets the variables that are kept begin with what they had at the last point.
    pub(super) fn keep_variables(&mut self) -> Checked<()> {
        let module = self.module;
        for (index, variable) in module.variables.iter().enumerate() {
            if self.kept[index] {
                let id = VariableId::new(index);
                if variable.border.is_some() {
                    let next = self.out.memory.slots;
                    self.out.memory.exchanged.push((id, next));
                }
                self.keep_cells(id, variable.place)?;
            }
        }
        Ok(())
    }

    fn keep_cells(&mut self, variable: VariableId, place: Place) -> Checked<()> {
        let is_counter = self.module.variables[variable.index()].border == Some(Side::Counter);
        for at in self.cells_of_variable(variable) {
            let initial = match self.cells[at].clone() {
                Cell::Real(number) => self.plain(&number, None, place)?,
                Cell::Whole(id) => id,
                Cell::Text(_) => continue,
            };
            let slot = self.out.memory.reserve(1);
            let value = self.slot(slot);
            self.cells[at] = match self.cells[at] {
                Cell::Whole(_) => Cell::Whole(value),
                _ => Cell::real(value),
            };
            self.kept_cells.push(at);
            self.out.memory.keeps_variables = true;
            self.out.memory.kept.push(Kept {
                slot,
                initial,
                next: value,
                variable: Some(variable),
                is_counter,
            });
        }
        Ok(())
    }

    /// Notes what the kept cells have at the end.
    pub(super) fn finish_kept(&mut self) -> Checked<()> {
        for (index, at) in self.kept_cells.clone().into_iter().enumerate() {
            let next = match self.cells[at].clone() {
                Cell::Real(number) => {
                    let variable = self.starts.partition_point(|start| *start <= at) - 1;
                    let place = self.module.variables[variable].place;
                    self.plain(&number, None, place)?
                }
                Cell::Whole(id) => id,
                Cell::Text(_) => continue,
            };
            let next = self.at_rest_without_draws(next);
            self.out.memory.kept[index].next = next;
        }
        Ok(())
    }

    /// The body of an event. Whatever it sets has to be kept, because it runs at some
    /// points only.
    ///
    /// The exception is `initial_step` alone. It is done every time, as most of it calculates
    /// the same at every point. Only variables that change otherwise are kept: those that
    /// depend on the solution, and those that other statements change, see `super::carried`.
    pub(super) fn at(&mut self, events: &[Event], body: &[Stmt], place: Place) -> Checked<()> {
        let mut begins = Id::ZERO;
        let mut fires = Id::ZERO;
        for event in events {
            let flag = match event {
                Event::FinalStep(_) => continue,
                Event::InitialStep(analyses) => {
                    let flag = if analyses.is_empty() { Id::ONE } else { self.any_of(analyses) };
                    begins = self.graph().binary(Operation::Or, begins, flag);
                    continue;
                }
                event => self.watch(event, place)?,
            };
            fires = self.graph().binary(Operation::Or, fires, flag);
        }
        let changed = self.changed_variables(body);
        if !events.iter().any(Event::is_monitored) {
            return self.set_up(begins, body, &changed, place);
        }
        self.keep(&changed);
        self.keep(&self.recalled_variables());
        if begins != Id::ZERO {
            let first = self.first();
            let begins = self.graph().binary(Operation::And, first, begins);
            fires = self.graph().binary(Operation::Or, fires, begins);
        }
        let around = std::mem::replace(&mut self.at_event, true);
        let result = self.fork(fires, place, |t| t.statements(body), |_| Ok(()));
        self.at_event = around;
        result.map(|_| ())
    }

    fn set_up(
        &mut self,
        runs: Id,
        body: &[Stmt],
        changed: &BTreeSet<VariableId>,
        place: Place,
    ) -> Checked<()> {
        if runs == Id::ZERO {
            return Ok(());
        }
        let around = std::mem::replace(&mut self.is_setup, true);
        let kept: Vec<usize> = (changed.iter().filter(|variable| self.kept[variable.index()]))
            .flat_map(|variable| self.cells_of_variable(*variable))
            .collect();
        let before: Vec<Cell> = kept.iter().map(|at| self.cells[*at].clone()).collect();
        let result = if self.graph().decide(runs) == Some(true) {
            self.statements(body)
        } else {
            self.fork(runs, place, |t| t.statements(body), |_| Ok(())).map(|_| ())
        };
        self.is_setup = around;
        result?;
        self.hold(&kept, before)?;
        let moving = |variable: &&VariableId| {
            let cells = self.cells_of_variable(**variable);
            self.moves(cells.filter_map(|at| self.cells[at].id()).collect())
        };
        let moving = changed.iter().filter(moving).copied().collect();
        self.keep(&moving);
        self.carry_variables(changed);
        Ok(())
    }

    /// Lets the first point only change these cells.
    fn hold(&mut self, cells: &[usize], before: Vec<Cell>) -> Checked<()> {
        for (at, old) in cells.iter().zip(before) {
            let first = self.first();
            if let Some(joined) = self.cells[*at].clone().or(self.graph(), first, &old) {
                self.set(*at, joined);
            }
        }
        Ok(())
    }

    /// Asks for another look at the model, in which these variables are kept.
    pub(super) fn keep(&mut self, variables: &BTreeSet<VariableId>) {
        for variable in variables {
            let is_text = self.module.variables[variable.index()].value_type == Type::Text;
            if !is_text && !self.kept[variable.index()] {
                self.kept[variable.index()] = true;
                self.out.wants_memory = true;
            }
        }
    }

    /// Those that an event reads before the text sets them.
    fn recalled_variables(&self) -> BTreeSet<VariableId> {
        let variables = self.module.variables.iter().enumerate();
        let recalled = variables.filter(|(_, variable)| variable.is_recalled);
        recalled.map(|(index, _)| VariableId::new(index)).collect()
    }

    pub(super) fn cells_of_variable(&self, variable: VariableId) -> std::ops::Range<usize> {
        let start = self.starts[variable.index()];
        let elements = self.module.variables[variable.index()].elements;
        start..start + elements.map_or(1, |elements| elements.count)
    }

    /// Whether one of these values depends on the solution or on time. What an analysis
    /// is, or how its solution is found, does not count.
    fn moves(&self, ids: Vec<Id>) -> bool {
        let graph = &self.out.graph;
        let (mut waiting, mut known) = (ids, BTreeSet::new());
        while let Some(id) = waiting.pop() {
            if !graph.is_live(id) || !known.insert(id) {
                continue;
            }
            match graph.node(id) {
                Node::Live(
                    Source::Axis(_)
                    | Source::Last(_)
                    | Source::Time
                    | Source::Memory(_)
                    | Source::Moving,
                )
                | Node::Limited(..)
                | Node::Carried(..)
                | Node::Final(..) => return true,
                Node::Apply(operation, operands) => {
                    waiting.extend(&operands[..operation.arity()]);
                }
                _ => {}
            }
        }
        false
    }

    /// Refuses something with a memory where it would not run at every point.
    fn always(&self, place: Place, what: &str) -> Checked<()> {
        self.outside_live_loops(place, what)?;
        if self.path == Id::ONE {
            return Ok(());
        }
        let what = format!("{what} behind a condition that depends on the solution");
        Err(Box::new(Problem::unsupported(place, what)))
    }

    /// Ends the simulation where a condition does not hold, or refuses the device if it
    /// never does.
    fn require(&mut self, condition: Id, place: Place, message: &str) -> Checked<()> {
        match self.graph().decide(condition) {
            Some(true) => {}
            Some(false) => return Err(Box::new(Problem::error(code::BAD_VALUE, place, message))),
            None => {
                let fails = self.graph().unary(Operation::Not, condition);
                let text = vec![Part::Text(message.to_owned())];
                self.out.events.push((fails, Happening::Print(PrintKind::Fatal, text)));
            }
        }
        Ok(())
    }

    fn require_not_negative(&mut self, value: Id, place: Place, message: &str) -> Checked<()> {
        let is_right = self.graph().binary(Operation::LessEqual, Id::ZERO, value);
        self.require(is_right, place, message)
    }

    fn number_or(&mut self, value: Option<ExprId>, otherwise: f64) -> Checked<Id> {
        match value {
            Some(value) => self.real_number(value),
            None => Ok(self.graph().literal(otherwise)),
        }
    }

    fn tolerance(&mut self, value: Option<ExprId>) -> Checked<Id> {
        let Some(id) = value else { return Ok(self.graph().literal(NO_TOLERANCE)) };
        let value = self.real_number(id)?;
        self.require_not_negative(value, self.place(id), "a tolerance is negative")?;
        Ok(value)
    }

    /// 1 while the event happens.
    fn watch(&mut self, event: &Event, place: Place) -> Checked<Id> {
        self.always(place, "an event")?;
        self.out.memory.awaits_zero |= matches!(event, Event::Cross { .. } | Event::Above { .. });
        let (kind, values) = match event {
            Event::Cross { value, direction, tolerances, enable } => (
                WatchKind::Cross,
                [
                    self.real_number(*value)?,
                    self.number_or(*direction, 0.0)?,
                    self.tolerance(tolerances.time)?,
                    self.tolerance(tolerances.value)?,
                    self.number_or(*enable, 1.0)?,
                ],
            ),
            Event::Above { value, tolerances, enable } => (
                WatchKind::Above,
                [
                    self.real_number(*value)?,
                    Id::ONE,
                    self.tolerance(tolerances.time)?,
                    self.tolerance(tolerances.value)?,
                    self.number_or(*enable, 1.0)?,
                ],
            ),
            Event::Moved { value, delta, tolerances, enable } => {
                let distance = self.real_number(*delta)?;
                let message = "the distance of `absdelta` is negative";
                self.require_not_negative(distance, self.place(*delta), message)?;
                let values = [
                    self.real_number(*value)?,
                    distance,
                    self.tolerance(tolerances.time)?,
                    self.tolerance(tolerances.value)?,
                    self.number_or(*enable, 1.0)?,
                ];
                (WatchKind::Moved, values)
            }
            Event::Timer { start, period, tolerance, enable } => (
                WatchKind::Timer,
                [
                    self.real_number(*start)?,
                    self.number_or(*period, 0.0)?,
                    self.tolerance(*tolerance)?,
                    self.number_or(*enable, 1.0)?,
                    Id::ZERO,
                ],
            ),
            Event::Change(value) => {
                let value = self.real_number(*value)?;
                (WatchKind::Change, [value, Id::ZERO, Id::ZERO, Id::ZERO, Id::ZERO])
            }
            Event::InitialStep(_) | Event::FinalStep(_) => return Ok(Id::ZERO),
        };
        let slot = self.out.memory.reserve(2);
        self.out.memory.watches.push(Watch { kind, slot, values });
        Ok(self.slot(slot))
    }

    /// The value itself where nothing moves, and the edges in time.
    pub(super) fn transition(&mut self, transition: &Transition, place: Place) -> Checked<Id> {
        self.always(place, "`transition`")?;
        let value = self.real_number(transition.value)?;
        let delay = self.number_or(transition.delay, 0.0)?;
        let rise = self.number_or(transition.rise, 0.0)?;
        let fall = transition.fall.map_or(Ok(rise), |fall| self.real_number(fall))?;
        // Points lie exactly on the corners, so any tolerance is kept.
        self.tolerance(transition.tolerance)?;
        for time in [delay, rise, fall] {
            self.require_not_negative(time, place, "a time of `transition` is negative")?;
        }
        let slot = self.out.memory.reserve(1);
        self.out.memory.edges.push(Edges { slot, values: [value, delay, rise, fall] });
        let edges = self.slot(slot);
        Ok(self.in_time(edges, value))
    }

    /// The first value at a point after another one in time, or else the second.
    fn in_time(&mut self, moving: Id, resting: Id) -> Id {
        let moves = self.graph().live(Source::Moving);
        self.graph().select(moves, moving, resting)
    }

    /// The value, but no further from the last one than the rates allow.
    pub(super) fn slew(
        &mut self,
        value: ExprId,
        [rise, fall]: [Option<ExprId>; 2],
        place: Place,
    ) -> Checked<Id> {
        self.always(place, "`slew`")?;
        let value = self.real_number(value)?;
        let rise = rise.map(|rise| self.real_number(rise)).transpose()?;
        let fall = match (fall, rise) {
            (Some(fall), _) => Some(self.real_number(fall)?),
            (None, Some(rise)) => Some(self.graph().negate(rise)),
            (None, None) => None,
        };
        if let Some(rise) = rise {
            let is_right = self.graph().binary(Operation::Less, Id::ZERO, rise);
            self.require(is_right, place, "the first rate of `slew` must be above zero")?;
        }
        if let Some(fall) = fall {
            let is_right = self.graph().binary(Operation::Less, fall, Id::ZERO);
            self.require(is_right, place, "the second rate of `slew` must be below zero")?;
        }
        if rise.is_none() && fall.is_none() {
            return Ok(value);
        }
        let slot = self.out.memory.reserve(1);
        let last = self.slot(slot);
        let (now, before) = (self.graph().live(Source::Time), self.before());
        let passed = self.graph().subtract(now, before);
        let mut limited = value;
        for (rate, is_rise) in [(rise, true), (fall, false)] {
            let Some(rate) = rate else { continue };
            let graph = self.graph();
            let change = graph.multiply(rate, passed);
            let furthest = graph.add(last, change);
            let (operation, distance) = if is_rise {
                (Operation::Minimum, graph.subtract(value, furthest))
            } else {
                (Operation::Maximum, graph.subtract(furthest, value))
            };
            limited = graph.binary(operation, limited, furthest);
            self.watch_end(distance);
        }
        let result = self.in_time(limited, value);
        self.out.memory.kept.push(Kept {
            slot,
            initial: Id::ZERO,
            next: result,
            variable: None,
            is_counter: false,
        });
        Ok(result)
    }

    /// Looks for the corner at which a limited slope arrives.
    fn watch_end(&mut self, distance: Id) {
        let [down, usual] = [-1.0, NO_TOLERANCE].map(|value| self.graph().literal(value));
        let slot = self.out.memory.reserve(2);
        let values = [distance, down, usual, usual, Id::ONE];
        self.out.memory.watches.push(Watch { kind: WatchKind::Cross, slot, values });
    }

    /// The value some time ago, as an unknown.
    pub(super) fn delay(
        &mut self,
        id: ExprId,
        value: ExprId,
        delay: ExprId,
        longest: Option<ExprId>,
    ) -> Checked<Id> {
        let place = self.place(id);
        self.always(place, "`absdelay`")?;
        let input = self.real_number(value)?;
        let mut delay = self.real_number(delay)?;
        self.require_not_negative(delay, place, "the delay of `absdelay` is negative")?;
        let longest = longest.map(|longest| self.real_number(longest)).transpose()?;
        if let Some(longest) = longest {
            let message = "the longest delay of `absdelay` is negative";
            self.require_not_negative(longest, place, message)?;
            delay = self.graph().binary(Operation::Minimum, delay, longest);
        }
        let is_held = longest.is_none() && self.out.graph.is_live(delay);
        let longest = longest.filter(|longest| !self.out.graph.is_live(*longest));
        let count = self.next_use(Extra::Delay(id, 0, 0));
        let extras = [
            self.extra(Extra::Delay(id, count, 0), place)?,
            self.extra(Extra::Delay(id, count, 1), place)?,
        ];
        let [own, output] = extras.map(|extra| self.extra_axis(extra));
        let slot = self.out.memory.reserve(PAST);
        let used = if is_held { self.slot(slot + 3) } else { delay };
        let known = self.past_value(slot, own, used);
        let known = self.in_time(known, own);
        let own_equation = self.graph().subtract(own, input);
        let equation = self.graph().subtract(output, known);
        self.out.equations.push((extras[0], [own_equation, Id::ZERO]));
        self.out.equations.push((extras[1], [equation, Id::ZERO]));
        self.out.memory.pasts.push(Past { slot, input, delay, longest, is_held, extras });
        Ok(output)
    }

    /// The value of `input` some time ago. If that lies within the present step, it is on
    /// the straight line from the last point to this one.
    fn past_value(&mut self, slot: u32, input: Id, delay: Id) -> Id {
        let [known, factor, last] = [0, 1, 2].map(|at| self.slot(slot + at));
        let (now, before) = (self.graph().live(Source::Time), self.before());
        let graph = self.graph();
        let then = graph.subtract(now, delay);
        let is_inside = graph.binary(Operation::Less, before, then);
        let (done, whole) = (graph.subtract(then, before), graph.subtract(now, before));
        let share = graph.divide(done, whole);
        let share = graph.select(is_inside, share, Id::ZERO);
        let change = graph.subtract(input, last);
        let change = graph.multiply(change, share);
        let inside = graph.add(last, change);
        let correction = graph.multiply(factor, delay);
        let outside = graph.add(known, correction);
        graph.select(is_inside, inside, outside)
    }

    /// When a value was zero last, on a straight line between two points.
    pub(super) fn last_crossing(
        &mut self,
        value: ExprId,
        direction: Option<ExprId>,
        place: Place,
    ) -> Checked<Id> {
        self.always(place, "`last_crossing`")?;
        self.out.memory.awaits_zero = true;
        let value = self.real_number(value)?;
        let direction = self.number_or(direction, 0.0)?;
        let slots = self.out.memory.reserve(2);
        let [last, old] = [slots, slots + 1].map(|slot| self.slot(slot));
        let (now, before) = (self.graph().live(Source::Time), self.before());
        let graph = self.graph();
        let was_below = graph.binary(Operation::Less, old, Id::ZERO);
        let was_above = graph.binary(Operation::Less, Id::ZERO, old);
        let is_not_below = graph.binary(Operation::LessEqual, Id::ZERO, value);
        let is_not_above = graph.binary(Operation::LessEqual, value, Id::ZERO);
        // A direction of zero is right for both.
        let may_rise = graph.binary(Operation::LessEqual, Id::ZERO, direction);
        let may_fall = graph.binary(Operation::LessEqual, direction, Id::ZERO);
        let rises = graph.binary(Operation::And, was_below, is_not_below);
        let rises = graph.binary(Operation::And, rises, may_rise);
        let falls = graph.binary(Operation::And, was_above, is_not_above);
        let falls = graph.binary(Operation::And, falls, may_fall);
        let crosses = graph.binary(Operation::Or, rises, falls);
        let change = graph.subtract(old, value);
        let change = graph.select(crosses, change, Id::ONE);
        let share = graph.divide(old, change);
        let step = graph.subtract(now, before);
        let passed = graph.multiply(share, step);
        let time = graph.add(before, passed);
        let found = graph.select(crosses, time, last);
        let result = self.in_time(found, last);
        let never = self.graph().literal(-1.0);
        let memory = &mut self.out.memory;
        memory.kept.push(Kept {
            slot: slots,
            initial: never,
            next: result,
            variable: None,
            is_counter: false,
        });
        memory.kept.push(Kept {
            slot: slots + 1,
            initial: Id::ZERO,
            next: value,
            variable: None,
            is_counter: false,
        });
        Ok(result)
    }
}
