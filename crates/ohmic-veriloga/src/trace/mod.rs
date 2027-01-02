//! Follows a model for one device and writes down everything it calculates.
//!
//! The parameters of the device are known, so that conditions on them are decided,
//! loops over them are unrolled and functions are written out. Where a condition
//! depends on the solution, both sides are followed, and what differs is chosen by
//! the condition. The result is a [`Graph`] with the value of everything that
//! matters at the end, without any order of statements.

mod arithmetic;
mod carried;
mod cell;
mod expression;
mod limit;
mod live;
mod memory;
mod parameter;
mod random;
mod repeat;
mod statement;
mod turning;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(crate) use carried::Keeping;
use carried::{Carried, Former, Reliance};
pub(crate) use cell::{Cell, Number};
pub(crate) use memory::{Memory, NO_TOLERANCE, PAST, WATCHED, Watch, WatchKind};
pub(crate) use statement::write;
pub(crate) use turning::{MOST_TURN, TURN};

use crate::form::{
    BranchId, ExprId, FunctionId, Limiting, Module, NodeId, NoiseId, ParameterId, PrintKind, Side,
    VariableId,
};
use crate::graph::{Graph, Id, Operation, Source};
use crate::limits::LEVELS;
use crate::print::Format;
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::structure::{Extra, Structure};

/// How many statements and expressions may be carried out for each allowed value.
const WORK: usize = 5;

/// The device that a model is followed for.
#[derive(Clone, Debug)]
pub(crate) struct Subject {
    /// Its fixed numbers: see [`crate::settings`].
    pub(crate) settings: Vec<f64>,
    /// The texts that the user gives, by parameter.
    pub(crate) texts: Vec<Option<Arc<str>>>,
    /// How many of the terminals are connected. These are the first ones.
    pub(crate) connected: usize,
    /// The most values that its graph may have.
    pub(crate) largest: usize,
}

/// A voltage or current that the model depends on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Axis {
    /// The value is that of the first unknown less that of the second one. Ground is
    /// nothing.
    pub(crate) ends: [Option<Unknown>; 2],
    /// The same as the model names them for `ddx`: joined nodes may still be two here.
    pub(crate) names: [Option<Unknown>; 2],
    /// The value without a limit and the limited one, if the model limits it.
    pub(crate) limit: Option<[Id; 2]>,
}

impl Axis {
    /// Whether it lies between joined nodes. Its value is zero and no equation has it,
    /// but `ddx` may ask how something would change with it.
    pub(crate) fn is_short(&self) -> bool {
        self.ends[0] == self.ends[1]
    }
}

/// An unknown of the equations of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Unknown {
    /// The potential of a node.
    Node(NodeId),
    /// An additional one, by its position in [`Structure::extras`].
    Extra(u32),
}

/// What is contributed to a branch.
#[derive(Clone, Debug)]
pub(crate) struct Drive {
    /// One of the constants in [`drive`].
    pub(crate) kind: Id,
    /// The sum of the flows.
    pub(crate) flow: Number,
    /// The sum of the potentials, or for a constraint what has to be zero.
    pub(crate) potential: Number,
}

/// Kinds of [`Drive`], as numbers in a graph.
pub(crate) mod drive {
    /// Nothing contributes to the branch.
    pub(crate) const NONE: f64 = 0.0;
    /// Its flow is given.
    pub(crate) const FLOW: f64 = 1.0;
    /// Its potential is given.
    pub(crate) const POTENTIAL: f64 = 2.0;
    /// An equation is given that holds for the right flow.
    pub(crate) const CONSTRAINT: f64 = 3.0;
}

/// A noise source at one place in the calculation.
#[derive(Clone, Debug)]
pub(crate) struct NoiseUse {
    /// The source, and how often it was used before.
    pub(crate) key: (NoiseId, u32),
    /// Power and exponent, or frequencies and powers in turn for a table.
    pub(crate) values: Vec<Id>,
}

/// The equation of an extra unknown whose value is an integral.
#[derive(Clone, Debug)]
pub(crate) struct Integral {
    /// The unknown.
    pub(crate) extra: u32,
    /// Its derivative by time.
    pub(crate) slope: Id,
    /// Its value at an operating point, if the model gives one.
    pub(crate) initial: Option<Id>,
}

/// Something that happens at a solution.
#[derive(Clone, Debug)]
pub(crate) enum Event {
    /// A text is written.
    Print(PrintKind, Vec<Part>),
    /// The simulation is asked to end.
    Finish,
    /// The next time step may not be longer than this.
    BoundStep(Id),
    /// A waveform has a corner.
    Turn,
}

/// A part of a text.
#[derive(Clone, Debug)]
pub(crate) enum Part<T = Id> {
    /// A text that is known.
    Text(String),
    /// A number, and whether it is a whole one.
    Number(T, Format, bool),
    /// The name of the device.
    InstanceName,
}

/// Everything that a model calculates for a device.
#[derive(Debug)]
pub(crate) struct Trace {
    pub(crate) graph: Graph,
    /// How many statements and expressions were carried out.
    pub(crate) steps: usize,
    pub(crate) axes: Vec<Axis>,
    pub(crate) extras: Vec<Extra>,
    pub(crate) drives: Vec<Drive>,
    pub(crate) noise: Vec<NoiseUse>,
    pub(crate) integrals: Vec<Integral>,
    /// Extra unknowns that are the derivative of a charge.
    pub(crate) rates: Vec<(u32, Id)>,
    /// Extra unknowns with equations of the form `still + d(charge)/dt = 0`.
    pub(crate) equations: Vec<(u32, [Id; 2])>,
    /// Events with the condition under which each happens.
    pub(crate) events: Vec<(Id, Event)>,
    /// Not zero while the model says that this is no solution yet.
    pub(crate) unsettled: Id,
    /// Output variables at the end.
    pub(crate) outputs: Vec<(VariableId, Id)>,
    /// Parameters with all elements, but none that are texts.
    pub(crate) parameters: Vec<Vec<Id>>,
    /// Parameters with what is not zero if their value is allowed.
    pub(crate) checks: Vec<(ParameterId, Id)>,
    pub(crate) memory: Memory,
    /// More variables have to be kept than the tracer was told.
    pub(crate) wants_memory: bool,
    /// Variables that rely on their value from the last point, and are not known yet.
    relied: BTreeMap<VariableId, Reliance>,
}

/// Follows a model.
pub(crate) struct Tracer<'a> {
    module: &'a Module,
    subject: &'a Subject,
    /// How the device is connected, once that is known.
    structure: Option<&'a Structure>,
    out: Trace,
    /// Variables with their elements, then three cells for each branch.
    cells: Vec<Cell>,
    /// Where each variable begins.
    starts: Vec<usize>,
    /// The variables of each function.
    locals: Vec<Vec<usize>>,
    /// For each open side of a condition: cells that have changed, as they were.
    journals: Vec<BTreeMap<usize, Former>>,
    /// Functions that are being followed.
    calls: Vec<FunctionId>,
    /// Not zero if this place is reached at the solution.
    path: Id,
    /// How many loops with an end that depends on the solution are around.
    live_loops: usize,
    /// Within `@(initial_step)` or `analog initial`.
    is_setup: bool,
    /// Within the body of an event that happens at some points only.
    at_event: bool,
    /// What earlier looks at the model have found.
    keeping: &'a Keeping,
    /// For each variable whether it keeps its value from point to point.
    kept: Vec<bool>,
    /// The cells of these variables.
    kept_cells: Vec<usize>,
    carried: Carried,
    /// A random number is drawn at every point.
    draws_always: bool,
    parameters: Vec<Vec<Cell>>,
    /// Axes by their names.
    axes: HashMap<[Option<Unknown>; 2], u32>,
    /// Nodes that keep their name although they are joined with others.
    named: Vec<bool>,
    limits: HashMap<(Id, Vec<Id>), (Limiting, Id)>,
    extras: HashMap<Extra, u32>,
    /// How often an expression or noise source has been used.
    uses: HashMap<Extra, u32>,
    /// The most steps.
    work: usize,
    /// How many statements, expressions and functions are around the present one.
    level: usize,
}

impl Trace {
    /// How many of the allowed values it takes: those in the graph, or as many as would
    /// have allowed its steps.
    pub(crate) fn cost(&self) -> usize {
        self.graph.len().max(self.steps / WORK)
    }
}

impl<'a> Tracer<'a> {
    pub(crate) fn new(
        module: &'a Module,
        subject: &'a Subject,
        structure: Option<&'a Structure>,
        (keeping, keeps_zeros): (&'a Keeping, bool),
    ) -> Self {
        let mut graph = Graph::new(subject.settings.clone());
        graph.keeps_zeros = keeps_zeros;
        let mut locals = vec![Vec::new(); module.functions.len()];
        for (index, variable) in module.variables.iter().enumerate() {
            if let Some(function) = variable.function {
                locals[function.index()].push(index);
            }
        }
        let extras = structure.map_or(Vec::new(), |structure| structure.extras.clone());
        Self {
            module,
            subject,
            structure,
            cells: Vec::new(),
            starts: Vec::new(),
            locals,
            journals: Vec::new(),
            calls: Vec::new(),
            path: Id::ONE,
            live_loops: 0,
            is_setup: false,
            at_event: false,
            keeping,
            kept: keeping
                .kept
                .iter()
                .zip(&module.variables)
                .map(|(kept, variable)| {
                    *kept || matches!(variable.border, Some(Side::Shared | Side::Counter))
                })
                .collect(),
            kept_cells: Vec::new(),
            carried: Carried::default(),
            draws_always: false,
            parameters: Vec::new(),
            axes: HashMap::new(),
            named: structure.map_or(Vec::new(), |structure| structure.named(module)),
            limits: HashMap::new(),
            extras: extras.iter().copied().zip(0..).collect(),
            uses: HashMap::new(),
            work: subject.largest.saturating_mul(WORK),
            level: 0,
            out: Trace {
                graph,
                steps: 0,
                axes: Vec::new(),
                extras,
                drives: Vec::new(),
                noise: Vec::new(),
                integrals: Vec::new(),
                rates: Vec::new(),
                equations: Vec::new(),
                events: Vec::new(),
                unsettled: Id::ZERO,
                outputs: Vec::new(),
                parameters: Vec::new(),
                checks: Vec::new(),
                memory: Memory::default(),
                wants_memory: false,
                relied: BTreeMap::new(),
            },
        }
    }

    /// Follows the whole model. Also returns which variables have to be kept.
    pub(crate) fn run(mut self) -> Checked<(Trace, Vec<bool>)> {
        self.set_parameters()?;
        self.set_variables()?;
        self.hear_variables();
        self.is_setup = true;
        self.statements(&self.module.initial)?;
        self.is_setup = false;
        self.keep_variables()?;
        self.carry_cells(self.cells.len() - 3 * self.module.branches.len());
        self.statements(&self.module.analog)?;
        self.finish_carried();
        self.finish_kept()?;
        let module = self.module;
        for (index, variable) in module.variables.iter().enumerate() {
            if !variable.is_output || variable.elements.is_some() {
                continue;
            }
            let value = match self.cells[self.starts[index]].clone() {
                Cell::Real(number) => self.plain(&number, None, variable.place)?,
                Cell::Whole(id) => id,
                Cell::Text(_) => continue,
            };
            self.out.outputs.push((VariableId::new(index), value));
        }
        for branch in 0..module.branches.len() {
            let [kind, flow, potential] =
                self.branch_cells(BranchId::new(branch)).map(|at| self.cells[at].clone());
            if let (Cell::Whole(kind), Cell::Real(flow), Cell::Real(potential)) =
                (kind, flow, potential)
            {
                self.out.drives.push(Drive { kind, flow, potential });
            }
        }
        let real = |cells: &Vec<Cell>| cells.iter().filter_map(Cell::id).collect();
        self.out.parameters = self.parameters.iter().map(real).collect();
        self.follow_angles();
        Ok((self.out, self.kept))
    }

    fn set_variables(&mut self) -> Checked<()> {
        let module = self.module;
        for variable in &module.variables {
            self.starts.push(self.cells.len());
            let count = variable.elements.map_or(1, |elements| elements.count);
            let end = self.cells.len() + count;
            for id in &variable.initial {
                let value = self.eval(*id)?;
                self.cells.push(value);
            }
            self.cells.resize(end, Cell::zero(variable.value_type));
        }
        for _ in &module.branches {
            let nothing = Cell::real(Id::ZERO);
            self.cells.extend([Cell::Whole(Id::ZERO), nothing.clone(), nothing]);
        }
        Ok(())
    }

    /// The cells of a branch: kind, flow and potential.
    fn branch_cells(&self, branch: BranchId) -> [usize; 3] {
        let start = self.cells.len() - 3 * (self.module.branches.len() - branch.index());
        [start, start + 1, start + 2]
    }

    /// Changes a cell. The open side of a condition remembers what it was.
    fn set(&mut self, at: usize, value: Cell) {
        let old = std::mem::replace(&mut self.cells[at], value);
        let origin = self.exchange_origin(at, None);
        if let Some(journal) = self.journals.last_mut() {
            journal.entry(at).or_insert((old, origin));
        }
    }

    /// Changes a cell to a value that in some cases is still the one of this origin.
    fn set_from(&mut self, at: usize, value: Cell, origin: Option<usize>) {
        self.set(at, value);
        self.exchange_origin(at, origin);
    }

    /// Follows both sides of a condition that depends on the solution, and joins the
    /// cells that differ afterwards. Returns the results of both sides.
    fn fork<T>(
        &mut self,
        condition: Id,
        place: Place,
        yes: impl FnOnce(&mut Self) -> Checked<T>,
        no: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<(T, T)> {
        let around = self.path;
        let condition = self.graph().truth(condition);
        let opposite = self.graph().unary(Operation::Not, condition);
        self.path = self.graph().binary(Operation::And, around, condition);
        let (first, changed) = self.one_side(|t| t.within((condition, true), yes))?;
        self.path = self.graph().binary(Operation::And, around, opposite);
        let (second, others) = self.one_side(|t| t.within((condition, false), no))?;
        self.path = around;
        let mut slots: Vec<usize> = changed.keys().chain(others.keys()).copied().collect();
        slots.sort_unstable();
        slots.dedup();
        slots.retain(|at| self.is_visible(*at));
        for at in slots {
            let now = (self.cells[at].clone(), self.origin(at));
            let sides = [changed.get(&at).unwrap_or(&now), others.get(&at).unwrap_or(&now)];
            let joined = sides[0].0.or(&mut self.out.graph, condition, &sides[1].0);
            let origin = sides[0].1.or(sides[1].1);
            let joined = joined.ok_or_else(|| {
                Problem::unsupported(place, "a text variable that depends on the solution")
            })?;
            self.set_from(at, joined, origin);
        }
        Ok((first, second))
    }

    /// Follows one side, and takes its changes back. Returns them.
    fn one_side<T>(
        &mut self,
        side: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<(T, BTreeMap<usize, Former>)> {
        self.journals.push(BTreeMap::new());
        let result = side(self)?;
        let mut journal = self.journals.pop().unwrap_or_default();
        for (at, (cell, origin)) in &mut journal {
            std::mem::swap(cell, &mut self.cells[*at]);
            *origin = self.exchange_origin(*at, *origin);
        }
        Ok((result, journal))
    }

    /// Whether anything can still read the cell: not if it belongs to a function
    /// that has returned.
    fn is_visible(&self, at: usize) -> bool {
        if at >= self.cells.len() - 3 * self.module.branches.len() {
            return true;
        }
        let variable = self.starts.partition_point(|start| *start <= at) - 1;
        let function = self.module.variables[variable].function;
        function.is_none_or(|function| self.calls.contains(&function))
    }

    fn graph(&mut self) -> &mut Graph {
        &mut self.out.graph
    }

    /// Counts a step, and refuses to go on if there are too many.
    fn count(&mut self, place: Place) -> Checked<()> {
        self.out.steps += 1;
        if self.out.steps >= self.work || self.out.graph.len() > self.subject.largest {
            let message = "the model takes too much work for these parameters";
            return Err(Box::new(Problem::error(code::TOO_LARGE, place, message)));
        }
        Ok(())
    }

    /// Follows a statement or an expression inside the present one.
    fn inside<T>(
        &mut self,
        place: Place,
        work: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<T> {
        if self.level >= LEVELS {
            let message = format!(
                "statements, expressions and the functions in them lie more than {LEVELS} deep in \
                 each other"
            );
            return Err(Box::new(Problem::error(code::TOO_LARGE, place, message)));
        }
        self.level += 1;
        let result = work(self);
        self.level -= 1;
        result
    }

    /// Reports a mistake that the device makes, unless a condition on the solution
    /// may keep it from happening. Then it ends the simulation when it does.
    fn fault(&mut self, place: Place, message: &str) -> Checked<()> {
        if self.path == Id::ONE {
            return Err(Box::new(Problem::error(code::BAD_VALUE, place, message)));
        }
        self.outside_live_loops(place, "a value that may be out of its range")?;
        let text = vec![Part::Text(message.to_owned())];
        self.event(Event::Print(PrintKind::Fatal, text));
        Ok(())
    }

    /// Ends the simulation if this place is reached while a condition holds.
    fn mistake(&mut self, condition: Id, place: Place, message: String) {
        let around = self.path;
        self.path = self.graph().binary(Operation::And, around, condition);
        let path = self.path;
        let known = if self.at_event { &self.out.memory.reactions } else { &self.out.events };
        // Two statements that read the same number would only say it twice.
        if path != Id::ZERO && !known.iter().any(|(known, _)| *known == path) {
            let sources = self.module.sources.as_ref();
            let start = sources.map_or(String::new(), |all| all.describe(place.span) + ": ");
            let text = vec![Part::Text(start + &message)];
            self.event(Event::Print(PrintKind::Fatal, text));
        }
        self.path = around;
    }

    /// Notes something that happens if this place is reached.
    fn event(&mut self, event: Event) {
        let path = if self.is_setup {
            let begins = self.graph().live(Source::Begin);
            let path = self.path;
            self.graph().binary(Operation::And, begins, path)
        } else {
            self.path
        };
        if self.at_event {
            self.out.memory.reactions.push((path, event));
        } else {
            self.out.events.push((path, event));
        }
    }

    /// The number of an extra unknown.
    fn extra(&mut self, extra: Extra, place: Place) -> Checked<u32> {
        if let Some(known) = self.extras.get(&extra) {
            return Ok(*known);
        }
        if self.structure.is_some() {
            let message = "the equations of the device change with the solution";
            return Err(Box::new(Problem::error(code::BAD_VALUE, place, message)));
        }
        let index = self.out.extras.len() as u32;
        self.out.extras.push(extra);
        self.extras.insert(extra, index);
        Ok(index)
    }

    /// How often something was used before.
    fn next_use(&mut self, what: Extra) -> u32 {
        let count = self.uses.entry(what).or_insert(0);
        *count += 1;
        *count - 1
    }

    /// Refuses something inside a loop whose end depends on the solution.
    fn outside_live_loops(&self, place: Place, what: &str) -> Checked<()> {
        if self.live_loops == 0 {
            return Ok(());
        }
        let what = format!("{what} in a loop whose end depends on the solution");
        Err(Box::new(Problem::unsupported(place, what)))
    }

    fn place(&self, id: ExprId) -> Place {
        self.module.expr(id).place
    }
}

impl Cell {
    /// The value unless it is a text.
    fn id(&self) -> Option<Id> {
        match self {
            Self::Real(number) => Some(number.still),
            Self::Whole(id) => Some(*id),
            Self::Text(_) => None,
        }
    }
}
