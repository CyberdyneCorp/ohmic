//! From the modules of a file to one [`Design`]: names get their meaning, parameters their
//! values, and the hierarchy is written out.
//!
//! - `scope` finds names, `path` those with points, and `declare` enters them.
//! - `module` goes through the items of a module and places the modules inside it, `array` has
//!   several at once.
//! - `drive` has what drives nets: assignments, gates and pins, and `primitive` those with tables.
//! - `expression`, `constant` and `location` turn expressions into nodes of the design.
//! - `analog`, `border`, `nets`, `meet` and `flat` have the analog half of a mixed module.
//! - `text` has strings, `list` queues and other arrays that change their size, and `search` the
//!   methods that go through all elements.
//! - `clock` has clocking blocks and programs, and `property` assertions about sequences in time.
//! - `object` has mailboxes, semaphores and the objects of processes.
//! - `wreal` joins ports and nets with real numbers.
//! - `statement`, `routine` and `system` turn procedures into steps, `process` has those that run
//!   beside each other, `hold` has `force`, `effect` system functions with files and random numbers, and `dump` finds
//!   the signals of `$dumpvars`.

mod analog;
mod array;
mod border;
mod claim;
mod clock;
mod comb;
mod constant;
mod control;
mod data;
mod declare;
mod drive;
mod dump;
mod effect;
mod expression;
mod flat;
mod foreach;
mod hold;
mod list;
mod location;
mod meet;
mod module;
mod nets;
mod object;
mod package;
mod path;
mod primitive;
mod process;
mod property;
mod real;
mod routine;
mod scope;
mod search;
mod select;
mod specify;
mod statement;
mod switch;
mod system;
mod text;
mod typed;
mod wreal;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::{CancelToken, Severity};
use ohmic_veriloga::text::Token;
use ohmic_veriloga::{Place, Problem, SourceFiles, Sources, code};

use crate::bits::Bits;
use crate::design::{
    Code, CodeId, Delays, Design, Expr, ExprId, Extent, Fill, FunctionId, Node, SignalId,
};
use crate::limits::{LEVELS, Limits};
use crate::machine::Evaluator;
use crate::problem::Checked;
use crate::tree::{Connect, Item, Module, NetKind, Primitive, Resolve, Special, Word};
use analog::Half;
use meet::Meeting;
use scope::{Scope, ScopeId, Symbol, View};

pub(crate) use constant::Value;
pub(crate) use data::Data;
pub(crate) use module::declarations;

/// Errors that are collected before the compiler gives up, and warnings that are kept.
const MOST_PROBLEMS: usize = 20;
/// Between so many parts the compiler looks whether it was stopped.
const PARTS_BETWEEN_LOOKS: usize = 1 << 12;

/// What the elaborator works with.
pub(crate) struct Surroundings<'a> {
    pub(crate) modules: &'a [Module],
    pub(crate) primitives: &'a [Primitive],
    /// Whether the file is written in Verilog-AMS.
    pub(crate) is_mixed: bool,
    /// Its natures and disciplines, and which of the disciplines are continuous.
    pub(crate) disciplines: &'a [Token],
    pub(crate) kinds: &'a HashMap<Arc<str>, bool>,
    pub(crate) has_rules: bool,
    pub(crate) connects: &'a [Connect],
    pub(crate) resolves: &'a [Resolve],
    /// The texts of the file.
    /// Whether the file is written in SystemVerilog.
    pub(crate) is_system: bool,
    pub(crate) sources: &'a Sources,
    /// What the analog compiler may do.
    pub(crate) models: &'a ohmic_veriloga::Limits,
    /// The name of the file with the modules.
    pub(crate) name: &'a str,
    /// The files that `$readmemh` can read.
    pub(crate) files: &'a dyn SourceFiles,
    pub(crate) limits: Limits,
    pub(crate) cancel: &'a CancelToken,
}

/// Writes out the module `index` with the values of some of its parameters.
pub(crate) fn elaborate(
    around: &Surroundings<'_>,
    index: usize,
    parameters: Vec<(String, Value)>,
) -> Result<(Design, Vec<Problem>), Vec<Problem>> {
    let module = &around.modules[index];
    let design = Design {
        name: module.name.text.to_string(),
        most_work: around.limits.work,
        ..Design::default()
    };
    let mut elaborator = Elaborator {
        around,
        design,
        scopes: Vec::new(),
        bodies: Vec::new(),
        overrides: Vec::new(),
        switches: Vec::new(),
        ties: Vec::new(),
        net_delays: Vec::new(),
        path_outputs: specify::PathOutputs::new(),
        problems: Vec::new(),
        is_stopped: false,
        parts: 0,
        bits: 0,
        depth: 0,
        level: 0,
        evaluator: Evaluator::new(around.cancel),
        exponent: module::finest(around.modules, index),
        code: Code::default(),
        present: 0,
        blocks: Vec::new(),
        extents: HashMap::new(),
        disables: Vec::new(),
        leaps: Vec::new(),
        seed: None,
        monitors: 0,
        outputs: HashMap::new(),
        routine: None,
        locals: Vec::new(),
        half: Half::default(),
        owned: HashMap::new(),
        probes: HashMap::new(),
        meetings: Vec::new(),
        disciplines: HashMap::new(),
        digital_disciplines: HashMap::new(),
        has_numbers: wreal::has_numbers(around.modules),
        numbers: HashMap::new(),
        has_open_numbers: false,
        dumps: Vec::new(),
        state: State::default(),
    };
    elaborator.design.precision = elaborator.exponent;
    let flat = flat_name(module, &parameters);
    elaborator.top(module, index, parameters);
    elaborator.join_halves();
    elaborator.finish_bodies();
    elaborator.finish_disables();
    elaborator.finish_frames();
    elaborator.finish_writes();
    let is_error = |problem: &Problem| problem.severity == Severity::Error;
    if !elaborator.problems.iter().any(is_error) {
        let result = elaborator.finish_switches().and_then(|()| elaborator.finish_delays());
        elaborator.check(result);
        elaborator.finish_nets();
        let result = elaborator.finish_dumps();
        elaborator.check(result);
        elaborator.finish_heard();
        elaborator.finish_half(&flat, module.name.place);
    }
    if elaborator.problems.iter().any(is_error) {
        return Err(elaborator.problems);
    }
    elaborator.design.bits = elaborator.bits;
    elaborator.design.parts = elaborator.parts;
    Ok((elaborator.design, elaborator.problems))
}

/// A name for the analog half that no other values of the parameters have.
fn flat_name(module: &Module, parameters: &[(String, Value)]) -> String {
    let values = parameters.iter().map(|(name, value)| match value {
        Value::Real(value) => format!("{name}={value:e}"),
        Value::Bits(bits, signed) => {
            format!("{name}={:e}", bits.to_f64(*signed).unwrap_or_default())
        }
        Value::Type(_) => name.clone(),
    });
    let values: Vec<String> = values.collect();
    format!("{} ({})", module.name.text, values.join(" "))
}

/// A block or task that `disable` can leave, with the jumps that wait for its end.
struct Leave {
    /// Where it is declared.
    home: ScopeId,
    name: Arc<str>,
    jumps: Vec<usize>,
}

/// What only the text of SystemVerilog needs.
#[derive(Default)]
struct State {
    /// The scope of what stands outside of modules, and those of packages.
    unit: Option<ScopeId>,
    package_scopes: HashMap<Arc<str>, ScopeId>,
    /// The scope of the package `std`.
    standard: Option<ScopeId>,
    /// Values for parameters that are declared among the other names.
    given_later: HashMap<ScopeId, module::Given>,
    /// The enumerations that have entered their names, by the place of their text.
    enums: HashMap<(ScopeId, Place), Arc<Data>>,
    /// The arguments and results of functions in SystemVerilog.
    function_kinds: HashMap<FunctionId, (Vec<View>, Arc<Data>)>,
    /// The scopes of blocks without names.
    unnamed: HashMap<(ScopeId, Place), ScopeId>,
    unnamed_blocks: usize,
    /// Variables of blocks and routines, which only one process sees at a time.
    private: HashSet<SignalId>,
    /// The signals of the present part of a `fork` that can run several times at once.
    frame: Option<Vec<SignalId>>,
    /// The frames of blocks.
    block_frames: HashMap<ScopeId, u32>,
    /// Events and the like that no variable of a frame can have.
    timeless: Vec<(Vec<SignalId>, &'static str, Place)>,
    /// The `ref` arguments so far, and how many of them stand outside of a `fork` that nobody waits
    /// for.
    references: Vec<(ScopeId, Arc<str>)>,
    outside: usize,
    /// The clocking blocks by their scopes, and those that are the default of a scope.
    clocks: HashMap<ScopeId, u32>,
    default_clocks: HashMap<ScopeId, u32>,
    default_disables: HashMap<ScopeId, crate::tree::Expr>,
    /// Functions without a result that are being written out, and those of them that call themselves.
    open: Vec<(ScopeId, Arc<str>)>,
    recursive: HashMap<(ScopeId, Arc<str>), FunctionId>,
    /// The clock of the present property.
    property: Option<u32>,
    /// The signals with values from earlier events of a clock.
    histories: HashSet<SignalId>,
    /// The skews of the outputs of clocking blocks.
    skews: HashMap<(ScopeId, Arc<str>), u64>,
    /// See [`Design::shadows`].
    shadows: HashMap<SignalId, SignalId>,
    /// The numbers of the programs, and that of the present process.
    programs: HashMap<ScopeId, u32>,
    program: Option<u32>,
    /// Variables declared with `const`.
    constants: HashSet<SignalId>,
    /// Variables that something drives continuously.
    driven: HashMap<SignalId, Word>,
    /// Variables with a value in their declaration.
    started: Vec<(SignalId, Word)>,
    /// All assignments in procedures.
    writes: Vec<comb::Write>,
    /// The process from time zero whose code is written, and what it is.
    owner: u32,
    special: Option<Special>,
    /// The scope of the present function or task, if that is automatic.
    automatic: Option<ScopeId>,
    /// The scope in which the present function or task is declared.
    home: Option<ScopeId>,
    /// The static variables of routines, which all copies of a routine share.
    kept: HashMap<(ScopeId, Place), Symbol>,
    /// The result of the present function.
    result: Option<View>,
    present_scope: ScopeId,
    /// Where the lists are in whose brackets the present expression stands.
    lasts: Vec<crate::design::Location>,
    /// The elements of the methods with `with`, and the types of the expressions there.
    iterators: HashMap<SignalId, search::Iterated>,
    with_kinds: HashMap<(ScopeId, Place), Arc<Data>>,
}

/// The function or task whose text is being read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Routine {
    Function,
    Task,
    /// A function that is written out where it is used, maybe inside of another one.
    Inlined {
        in_function: bool,
    },
    /// The code of a `final`, which cannot wait either.
    Final,
    /// What an assertion about a property does.
    Action,
}

impl Routine {
    /// Whether time can pass in it.
    const fn can_wait(self) -> bool {
        matches!(self, Self::Task)
    }

    /// Whether its code belongs to a function that is called while it runs.
    const fn is_in_function(self) -> bool {
        matches!(self, Self::Function | Self::Inlined { in_function: true })
    }
}

/// A parameter that `defparam` sets: the paths that it may mean, and whether one was found.
struct Override {
    paths: Vec<String>,
    value: Value,
    place: Place,
    is_used: bool,
}

struct Elaborator<'a> {
    around: &'a Surroundings<'a>,
    design: Design,
    scopes: Vec<Scope>,
    /// Bodies whose assignments and procedures come when the whole hierarchy is known.
    bodies: Vec<(ScopeId, &'a [Item])>,
    overrides: Vec<Override>,
    switches: Vec<switch::Switch>,
    ties: Vec<switch::Tie>,
    /// Nets with a delay of their own.
    net_delays: Vec<(SignalId, Delays, Place)>,
    path_outputs: specify::PathOutputs,
    problems: Vec<Problem>,
    /// Set when a limit is reached or somebody stopped the work.
    is_stopped: bool,
    parts: usize,
    bits: usize,
    /// How many instances, tasks and functions lie around the present place.
    depth: usize,
    /// How many statements and expressions lie around it, those that use the present function too.
    level: usize,
    evaluator: Evaluator,
    /// The precision of time, as a power of ten.
    exponent: i32,
    /// The steps of the present process.
    code: Code,
    /// The number of that process.
    present: u32,
    blocks: Vec<Leave>,
    /// The steps of all named blocks and tasks, by the scope that declares them.
    extents: HashMap<(ScopeId, Arc<str>), Vec<Extent>>,
    /// What every `disable` names that is no jump.
    disables: Vec<(ScopeId, Word)>,
    /// The jumps of each `disable` to the end of a block around it, with that block.
    leaps: Vec<(CodeId, usize, (ScopeId, Arc<str>))>,
    /// The seed of `$random` without one.
    seed: Option<SignalId>,
    /// How often `$monitor` stands in the text that is written out.
    monitors: u32,
    /// The outputs of tables without a state, by the address of the table.
    outputs: HashMap<usize, Arc<[u8]>>,
    routine: Option<Routine>,
    /// The signals that the present function has declared.
    locals: Vec<SignalId>,
    half: Half,
    /// The variables that analog code sets: their names there, and whether the indices fall.
    owned: HashMap<SignalId, (Arc<str>, bool)>,
    /// The signals with the values of probes and the counts of analog events.
    probes: HashMap<Arc<str>, SignalId>,
    /// Where analog and digital nets meet.
    meetings: Vec<Meeting>,
    /// The continuous discipline of a net in a module, if it has one.
    disciplines: HashMap<(usize, Arc<str>), Option<Arc<str>>>,
    /// The discipline of digital nets that name one.
    digital_disciplines: HashMap<SignalId, Arc<str>>,
    /// Whether the file has nets or ports with real numbers.
    has_numbers: bool,
    /// Whether a net in a module has a real number.
    numbers: HashMap<(usize, Arc<str>), bool>,
    /// Whether the module uses `` `wrealZState ``, so that drivers can take turns.
    has_open_numbers: bool,
    /// What the tasks `$dumpvars` ask for, by their numbers.
    dumps: Vec<dump::DumpRequest>,
    state: State,
}

impl Elaborator<'_> {
    /// Keeps a problem and goes on with the next item.
    fn report(&mut self, problem: Problem) {
        let is_known = self
            .problems
            .iter()
            .any(|known| known.message == problem.message && known.place == problem.place);
        if is_known {
            return;
        }
        if self.problems.len() < MOST_PROBLEMS || self.is_stopped {
            self.is_stopped |=
                self.problems.len() + 1 >= MOST_PROBLEMS && problem.severity == Severity::Error;
            self.problems.push(problem);
        }
    }

    fn check(&mut self, result: Checked<()>) {
        if let Err(problem) = result {
            self.report(*problem);
        }
    }

    fn warn(&mut self, place: Place, message: impl Into<String>) {
        self.report(Problem::warning(code::NO_EFFECT, place, message));
    }

    /// Counts a part of the design, and fails when there are too many.
    fn count(&mut self, parts: usize, place: Place) -> Checked<()> {
        let looks = self.parts / PARTS_BETWEEN_LOOKS;
        self.parts = self.parts.saturating_add(parts);
        if self.parts / PARTS_BETWEEN_LOOKS > looks && self.around.cancel.check().is_err() {
            self.is_stopped = true;
            return Err(Problem::error(code::TOO_LARGE, place, "the loading was stopped").into());
        }
        if self.parts <= self.around.limits.parts {
            return Ok(());
        }
        self.is_stopped = true;
        let message = format!(
            "the module grows beyond {} statements, operators and instances",
            self.around.limits.parts
        );
        Err(Problem::error(code::TOO_LARGE, place, message).into())
    }

    /// Counts a text that the design keeps, or a name in the hierarchy. The source has it once, but
    /// what is generated may have it many times.
    fn count_text(&mut self, length: usize, place: Place) -> Checked<()> {
        self.count(length / 64, place)
    }

    /// Adds a signal of `width` bits.
    fn signal(
        &mut self,
        width: u64,
        fill: Fill,
        net: Option<NetKind>,
        place: Place,
    ) -> Checked<SignalId> {
        self.count(1, place)?;
        let most = self.around.limits.bits;
        let total = usize::try_from(width).unwrap_or(usize::MAX).saturating_add(self.bits);
        let width = u32::try_from(width).ok().filter(|_| total <= most);
        let Some(width) = width else {
            let message =
                format!("the signals and memories of the module have more than {most} bits");
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        };
        self.bits = total;
        let id = self.design.add_signal(width, fill, net);
        self.locals.push(id);
        self.state.frame.iter_mut().for_each(|frame| frame.push(id));
        Ok(id)
    }

    /// Adds an expression.
    fn node(&mut self, node: Node, width: u32, signed: bool, place: Place) -> Checked<ExprId> {
        self.count(1, place)?;
        let height = self.design.height_of(&node);
        self.design.exprs.push(Expr { node, width, signed, height, is_text: false });
        Ok(ExprId(self.design.exprs.len() as u32 - 1))
    }

    fn constant(&mut self, bits: Bits, signed: bool, place: Place) -> Checked<ExprId> {
        let width = bits.width();
        // A wide one takes as much memory as several other parts.
        self.count(width as usize / 256, place)?;
        self.node(Node::Constant(bits), width, signed, place)
    }

    fn known(&self, id: ExprId) -> Option<&Bits> {
        match &self.design.expr(id).node {
            Node::Constant(bits) => Some(bits),
            _ => None,
        }
    }

    /// Runs `work` for a statement or expression inside the present one.
    fn inside<T>(
        &mut self,
        place: Place,
        work: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<T> {
        if self.level >= LEVELS {
            let message = "statements, expressions and the functions and tasks in them lie too deep in \
                           each other";
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        self.level += 1;
        let result = work(self);
        self.level -= 1;
        result
    }

    /// Runs `work` one level deeper in the hierarchy.
    fn deeper<T>(
        &mut self,
        place: Place,
        work: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<T> {
        if self.depth >= crate::limits::HIERARCHY {
            let message = format!(
                "modules, tasks and functions lie more than {} deep in each other; does one contain \
                 itself?",
                crate::limits::HIERARCHY
            );
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        self.depth += 1;
        let result = work(self);
        self.depth -= 1;
        result
    }
}
