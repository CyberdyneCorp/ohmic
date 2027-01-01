//! A model for all devices that decide its conditions on parameters in one way.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_device::EvalContext;

use super::memory::MemoryPlan;
use crate::equations::{Entry, Equations, NoiseFlow};
use crate::form::{Module, NodeId, NoiseId, ParameterId, PrintKind, VariableId};
use crate::graph::{Id, Shape, Source};
use crate::problem::{Checked, Problem, code};
use crate::program::{FixedTable, Program, Setup};
use crate::source::Place;
use crate::structure::{Extra, Structure};
use crate::trace::{Event, Part, Subject, Unknown, drive};

/// Where the results of [`Variant::main`] go. Each list is a stretch of the results,
/// in the order of the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Order {
    /// Positions of equations.
    pub(super) f: Vec<usize>,
    /// Positions of entries.
    pub(super) g: Vec<usize>,
    /// For each limited axis the value without and with the limit.
    pub(super) limits: usize,
    /// Whether the model can say that a solution is none yet.
    pub(super) has_unsettled: bool,
    /// What follows from here on may be left out while charges rest.
    pub(super) q: Vec<usize>,
    /// Positions of entries.
    pub(super) c: Vec<usize>,
    /// For each charge how many derivatives follow it.
    pub(super) stored: Vec<usize>,
}

/// A noise source with the results of [`Variant::noise`]: a factor, then values.
#[derive(Clone, Debug)]
pub(super) struct NoisePart {
    pub(super) source: NoiseId,
    pub(super) ends: [Option<usize>; 2],
    pub(super) is_extra: bool,
    pub(super) values: usize,
}

/// Something that happens when the first of its results is not zero.
#[derive(Clone, Debug)]
pub(super) enum Occasion {
    /// The numbers in the text are results.
    Print(PrintKind, Vec<Part<usize>>),
    Finish,
    BoundStep(usize),
    Turn,
}

/// The programs of a device.
#[derive(Debug)]
pub(crate) struct Variant {
    /// What else decided besides numbers.
    texts: Vec<Option<Arc<str>>>,
    connected: usize,
    pub(super) structure: Structure,
    setup: Setup,
    /// Places of values in the table that tell if a parameter is allowed.
    checks: Vec<(ParameterId, usize)>,
    /// Places of the elements of every parameter in the table.
    pub(super) parameters: Vec<Vec<usize>>,
    /// The unknowns of the device in the order of its equations.
    pub(super) unknowns: Vec<Unknown>,
    /// How many values were made to find it.
    pub(super) work: usize,
    /// Rows and columns of all derivatives that it may have with other parameters.
    pub(super) pattern: Vec<(usize, usize)>,
    /// Which of these the results have, and whether the equation of each is that of a node.
    pub(super) entries: Vec<(usize, bool)>,
    /// How the equations depend on the unknowns.
    pub(super) shape: Shape,
    /// The ends of every axis, by the positions of unknowns.
    pub(super) axes: Vec<[Option<usize>; 2]>,
    /// The axes with limits. Each has a value to remember.
    pub(super) limited: Vec<u32>,
    /// For each reported charge the voltages it depends on.
    pub(super) stored: Vec<Vec<[Option<usize>; 2]>>,
    pub(super) rates: Vec<usize>,
    /// The branches whose flow is given and has an unknown of its own, by the position of that,
    /// and the positions of their nodes.
    pub(super) flows: Vec<(usize, [Option<usize>; 2])>,
    /// See [`DeviceModel::can_rest`](ohmic_device::DeviceModel::can_rest).
    pub(super) can_rest: bool,
    pub(super) order: Order,
    pub(super) main: Program,
    /// The same without charges.
    pub(super) resting: Program,
    pub(super) noise: Program,
    pub(super) noise_parts: Vec<NoisePart>,
    pub(super) outputs: Program,
    pub(super) output_names: Vec<VariableId>,
    pub(super) events: Program,
    /// Each with the position of its condition among the results.
    pub(super) occasions: Vec<(usize, Occasion)>,
    /// Nothing for a model that remembers nothing.
    pub(super) memory: Option<Box<MemoryPlan>>,
    /// Which of the outputs depend on what the device remembers.
    pub(super) recalling: Vec<bool>,
}

impl Variant {
    /// Follows a model for one device and makes programs from it.
    pub(crate) fn new(module: &Module, subject: &Subject) -> Checked<Self> {
        let equations = Equations::new(module, subject)?;
        let unknowns: Vec<Unknown> = equations.rows.iter().map(|row| row.unknown).collect();
        let position = |unknown: Option<Unknown>| unknowns.binary_search(&unknown?).ok();
        let mut table = FixedTable::default();
        let (roots, order, resting) = main_results(&equations);
        let trace = &equations.trace;
        let graph = &trace.graph;
        let main = Program::new(graph, &mut table, &roots);
        let resting = if resting == roots.len() {
            main.clone()
        } else {
            Program::new(graph, &mut table, &roots[..resting])
        };
        let (noise_roots, noise_parts) = noise_results(&equations.noise);
        let noise = Program::new(graph, &mut table, &noise_roots);
        let output_roots: Vec<Id> = trace.outputs.iter().map(|(_, id)| *id).collect();
        let outputs = Program::new(graph, &mut table, &output_roots);
        let (event_roots, occasions) = event_results(&trace.events);
        let events = Program::new(graph, &mut table, &event_roots);
        let (pattern, entries) = places(&equations);
        let memory = MemoryPlan::new(&equations, &pattern, &mut table).map(Box::new);
        let remembering = memory.iter().flat_map(|plan| [&plan.program, &plan.reactions]);
        let programs = [&main, &resting, &noise, &outputs, &events].into_iter();
        if programs.chain(remembering).any(Program::is_too_large) {
            let message = "the model calculates with too many values at a time";
            return Err(Box::new(Problem::error(code::TOO_LARGE, Place::START, message)));
        }
        // The search takes long for large models, most of which remember nothing.
        let recalls = |id| memory.is_some() && graph.recalls(id);
        let recalling = trace.outputs.iter().map(|(_, id)| recalls(*id)).collect();
        let unsettled = trace.unsettled;
        let rows = equations.rows.iter().flat_map(|row| [row.still, row.charge]);
        let shape = if unsettled == Id::ZERO { graph.shape(rows) } else { Shape::Curved };
        let limited = trace.axes.iter().enumerate().filter(|(_, axis)| axis.limit.is_some());
        let mut place = |id: Id| table.place(id) as usize;
        let checks = trace.checks.iter().map(|(id, value)| (*id, place(*value))).collect();
        let parameters = trace.parameters.iter();
        let parameters =
            parameters.map(|cells| cells.iter().map(|id| place(*id)).collect()).collect();
        let can_rest = memory.is_none() && can_rest(module, &equations, &main.inputs);
        Ok(Self {
            texts: subject.texts.clone(),
            connected: subject.connected,
            checks,
            parameters,
            work: equations.work,
            pattern,
            entries,
            shape,
            axes: trace.axes.iter().map(|axis| axis.ends.map(position)).collect(),
            limited: limited.map(|(index, _)| index as u32).collect(),
            stored: equations
                .stored
                .iter()
                .map(|stored| stored.slopes.iter().map(|(ends, _)| *ends).collect())
                .collect(),
            rates: equations.rates.clone(),
            flows: given_flows(module, &equations, &position),
            can_rest,
            order,
            main,
            resting,
            noise,
            noise_parts,
            outputs,
            output_names: trace.outputs.iter().map(|(name, _)| *name).collect(),
            events,
            occasions,
            memory,
            recalling,
            setup: Setup::new(graph, &table, subject.settings.len()),
            structure: equations.structure.clone(),
            unknowns,
        })
    }

    /// The program for the equations.
    pub(super) const fn equations(&self, cx: &EvalContext<'_>) -> &Program {
        if cx.at_rest { &self.resting } else { &self.main }
    }

    /// Whether an equation is that of a node, to which every parallel device adds.
    pub(super) fn is_node(&self, row: usize) -> bool {
        matches!(self.unknowns[row], Unknown::Node(_))
    }

    /// The table of fixed numbers for a device, if this variant is right for it.
    pub(crate) fn table(&self, subject: &Subject) -> Option<Vec<f64>> {
        let is_same = self.connected == subject.connected && self.texts == subject.texts;
        if is_same { self.setup.run(&subject.settings) } else { None }
    }

    /// The first parameter whose value is not allowed.
    pub(crate) fn refused(&self, table: &[f64]) -> Option<ParameterId> {
        self.checks.iter().find(|(_, place)| table[*place] == 0.0).map(|(id, _)| *id)
    }

    /// Whether a device made for `other` has the same unknowns and the same places for
    /// everything that this one gives.
    pub(super) fn fits(&self, other: &Self) -> bool {
        self.structure.roots == other.structure.roots
            && self.unknowns == other.unknowns
            && self.structure.extras == other.structure.extras
            && self.limited.len() == other.limited.len()
            && self.stored == other.stored
            && match (&self.memory, &other.memory) {
                (None, None) => true,
                (Some(own), Some(other)) => own.fits(other),
                _ => false,
            }
            && (self.pattern == other.pattern
                || self.pattern.iter().all(|place| other.pattern.contains(place)))
    }
}

/// See [`Variant::flows`].
fn given_flows(
    module: &Module,
    equations: &Equations,
    position: &dyn Fn(Option<Unknown>) -> Option<usize>,
) -> Vec<(usize, [Option<usize>; 2])> {
    let Equations { structure, trace, rows, .. } = equations;
    let ends_of = |unknown: Unknown| {
        let Unknown::Extra(index) = unknown else { return None };
        let Extra::Flow(branch) = structure.extras[index as usize] else { return None };
        let is_given = trace.graph.constant(trace.drives[branch.index()].kind) == Some(drive::FLOW);
        let branch = module.branches.get(branch.index()).filter(|_| is_given)?;
        let root = |node: Option<NodeId>| structure.roots[node?.index()].map(Unknown::Node);
        Some([branch.high, branch.low].map(|node| position(root(node))))
    };
    let rows = rows.iter().enumerate();
    rows.filter_map(|(at, row)| Some((at, ends_of(row.unknown)?))).collect()
}

/// Matrix entries by the positions of the equation and the unknown.
type Pattern = Vec<(usize, usize)>;

/// The matrix entries of a device, and which of them each derivative belongs to; see
/// [`Variant::entries`].
fn places(equations: &Equations) -> (Pattern, Vec<(usize, bool)>) {
    let mut pattern = equations.pattern.clone();
    let mut known: HashMap<_, _> = pattern.iter().copied().zip(0..).collect();
    let entries = equations.entries.iter().map(|one| {
        let place = (one.row, one.column);
        let index = *known.entry(place).or_insert_with(|| {
            pattern.push(place);
            pattern.len() - 1
        });
        (index, matches!(equations.rows[one.row].unknown, Unknown::Node(_)))
    });
    let entries = entries.collect();
    (pattern, entries)
}

/// Whether an equation of the device itself has this unknown alone, which then never changes.
/// Models add up noise in such currents, and multiply them by functions of the voltages.
fn is_fixed(equations: &Equations, unknown: Unknown) -> bool {
    let graph = &equations.trace.graph;
    let is_own = |row: usize| matches!(equations.rows[row].unknown, Unknown::Extra(_));
    let has_fixed_slope = |entry: &Entry| {
        let slope = graph.number(entry.still);
        entry.charge == Id::ZERO && slope.is_some_and(|slope| slope != 0.0)
    };
    let entries = &equations.entries;
    let mut own = entries.iter().filter(|entry| is_own(entry.row) && has_fixed_slope(entry));
    own.any(|own| {
        let is_alone = entries.iter().filter(|entry| entry.row == own.row).count() == 1;
        is_alone && equations.rows[own.column].unknown == unknown
    })
}

/// Whether the last evaluation of a device goes on along its derivatives while the unknowns
/// hardly change; see [`DeviceModel::can_rest`](ohmic_device::DeviceModel::can_rest).
///
/// The engine watches the unknowns by which there are derivatives, so the program may read
/// nothing else that changes in a time step. It allows a change that is small for a voltage or a
/// temperature. Other unknowns, such as the current of a short circuit, have to be linear terms or constant.
fn can_rest(module: &Module, equations: &Equations, inputs: &[Source]) -> bool {
    let trace = &equations.trace;
    let is_small = |unknown: Unknown| {
        let Unknown::Node(node) = unknown else { return false };
        let discipline = module.nodes[node.index()].discipline;
        let nature = module.disciplines[discipline.index()].potential.as_ref();
        nature.is_some_and(|nature| nature.units == "V" || nature.name == "Temperature")
    };
    let is_watched = |unknown: Unknown| {
        let mut slopes = equations
            .entries
            .iter()
            .filter(|entry| equations.rows[entry.column].unknown == unknown);
        let is_linear =
            |entry: &Entry| ![entry.still, entry.charge].iter().any(|id| trace.graph.is_live(*id));
        slopes.clone().next().is_some()
            && (is_small(unknown) || slopes.all(is_linear) || is_fixed(equations, unknown))
    };
    inputs.iter().all(|source| match source {
        Source::Axis(axis) => trace.axes[*axis as usize].ends.into_iter().flatten().all(is_watched),
        // What `$limit` remembers is the value of an axis once nothing is limited.
        Source::Last(_)
        | Source::Limiting
        | Source::First
        | Source::Gmin
        | Source::Begin
        | Source::Starting
        | Source::Analysis(_) => true,
        Source::Time | Source::Ramp | Source::Moving | Source::Memory(_) => false,
    })
}

/// The values of all equations, and how many of them do not belong to charges.
fn main_results(equations: &Equations) -> (Vec<Id>, Order, usize) {
    let mut order = Order::default();
    let mut roots = Vec::new();
    let list = |values: &mut dyn Iterator<Item = Id>, roots: &mut Vec<Id>| {
        let mut places = Vec::new();
        for (index, id) in values.enumerate().filter(|(_, id)| *id != Id::ZERO) {
            places.push(index);
            roots.push(id);
        }
        places
    };
    order.f = list(&mut equations.rows.iter().map(|row| row.still), &mut roots);
    order.g = list(&mut equations.entries.iter().map(|entry| entry.still), &mut roots);
    for [plain, limited] in equations.trace.axes.iter().filter_map(|axis| axis.limit) {
        order.limits += 1;
        roots.extend([plain, limited]);
    }
    if equations.trace.unsettled != Id::ZERO {
        order.has_unsettled = true;
        roots.push(equations.trace.unsettled);
    }
    let resting = roots.len();
    order.q = list(&mut equations.rows.iter().map(|row| row.charge), &mut roots);
    order.c = list(&mut equations.entries.iter().map(|entry| entry.charge), &mut roots);
    for stored in &equations.stored {
        order.stored.push(stored.slopes.len());
        roots.push(stored.charge);
        roots.extend(stored.slopes.iter().map(|(_, slope)| *slope));
    }
    (roots, order, resting)
}

fn noise_results(flows: &[NoiseFlow]) -> (Vec<Id>, Vec<NoisePart>) {
    let mut roots = Vec::new();
    let mut parts = Vec::new();
    for NoiseFlow { source, ends, is_extra, factor, values } in flows {
        roots.push(*factor);
        roots.extend(values);
        parts.push(NoisePart {
            source: *source,
            ends: *ends,
            is_extra: *is_extra,
            values: values.len(),
        });
    }
    (roots, parts)
}

pub(super) fn event_results(events: &[(Id, Event)]) -> (Vec<Id>, Vec<(usize, Occasion)>) {
    let mut roots = Vec::new();
    let mut occasions = Vec::new();
    for (condition, event) in events {
        let first = roots.len();
        roots.push(*condition);
        let mut place = |id: Id| {
            roots.push(id);
            roots.len() - 1
        };
        let occasion = match event {
            Event::Print(kind, parts) => {
                let parts = parts.iter().map(|part| match part {
                    Part::Text(text) => Part::Text(text.clone()),
                    Part::Number(id, format, is_whole) => {
                        Part::Number(place(*id), *format, *is_whole)
                    }
                    Part::InstanceName => Part::InstanceName,
                });
                Occasion::Print(*kind, parts.collect())
            }
            Event::Finish => Occasion::Finish,
            Event::Turn => Occasion::Turn,
            Event::BoundStep(id) => Occasion::BoundStep(place(*id)),
        };
        occasions.push((first, occasion));
    }
    (roots, occasions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Given;
    use crate::{NoFiles, Options, compile};

    fn may_rest(body: &str) -> bool {
        let text = format!(
            "`include \"disciplines.vams\"\nmodule test(a, c);\ninout a, c;\n\
             electrical a, c, n;\nkinematic x;\nbranch (a, c) short;\nbranch (n) sum;\n\
             real kept;\nanalog begin\n{body}\nend\nendmodule\n"
        );
        let library = compile("test.va", &text, &NoFiles, &Options::default()).unwrap();
        let module = &library.modules[0];
        let fixed = [300.15, 1.0, 27.0, 1e-3, 1e-6, 1e-12];
        let subject = Given::new(module).subject(fixed, module.terminals, usize::MAX);
        Variant::new(module, &subject).unwrap().can_rest
    }

    #[test]
    fn devices_rest_only_if_the_engine_sees_all_that_moves_them() {
        assert!(may_rest("I(a, c) <+ 1p * (limexp(V(a, c) / $vt) - 1) + ddt(1p * V(a, c));"));
        // Nothing but the derivatives tells the engine which voltages matter.
        assert!(!may_rest("I(a, c) <+ 1m * floor(V(a, c));"));
        assert!(!may_rest("I(a, c) <+ 1m * sin(1M * $abstime) * V(a, c);"));
        assert!(!may_rest("@(cross(V(a, c))) kept = $abstime; I(a, c) <+ kept * V(a, c);"));
    }

    #[test]
    fn unknowns_other_than_voltages_and_temperatures_have_to_be_linear() {
        assert!(may_rest("V(short) <+ 5 * I(short); I(a) <+ 1m * tanh(V(a));"));
        assert!(!may_rest("V(short) <+ 5 * I(short) * I(short);"));
        assert!(!may_rest("F(x) <+ Pos(x) - 1u; I(a, c) <+ tanh(Pos(x)) * V(a, c);"));
        // The current of the noise is zero, whatever it is multiplied by.
        let noise = "I(sum) <+ white_noise(1p); I(n) <+ V(n); I(a, c) <+ tanh(V(a)) * I(sum);";
        assert!(may_rest(noise));
    }
}
