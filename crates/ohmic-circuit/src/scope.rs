//! Names and their values: parameters, functions, models and subcircuits.
//!
//! As in ngspice, a parameter that a subcircuit does not define itself is
//! looked up in the circuit that uses the subcircuit. Definitions of
//! functions, models and subcircuits are looked up in the text that encloses
//! them.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Random, Span, Unknown};
use ohmic_device::{ModelCard, Options, SizeBin};
use ohmic_syntax::code as syntax;
use ohmic_syntax::{
    Command, Dialect, Distribution, Environment, Expr, Function, GrowingLoss, Subcircuit, Symbol,
    TextPart, TransferFunction, Value, Word,
};

use crate::changes::Changes;
use crate::chips::Chips;
use crate::code;
use crate::context::LoadContext;
use crate::detach::Port;
use crate::drawing;
use crate::draws::{DrawPlace, Drawn, Draws, Seed};
use crate::modules::Modules;
use crate::outside::OutsideModels;
use crate::report::Reports;
use crate::request::TEMPERATURE;
use crate::vendor_model::CardDefaults;

/// As many numbers of an element do not count as a table. The number of elements has a
/// limit of its own.
const SHORT_TABLE: usize = 100;

/// Index of a scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ScopeId(usize);

impl ScopeId {
    /// The main circuit, whose scope is the first.
    pub(crate) const MAIN: Self = Self(0);
}

/// What a parameter stands for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Constant {
    Number(f64),
    /// As in `table="0110"` of ngspice.
    Text(Arc<str>),
}

/// The value of a parameter.
#[derive(Clone, Debug)]
enum State {
    /// Given from outside, by an override or an instance. It cannot be redefined.
    Given(Constant),
    Pending,
    /// Being evaluated: meeting it again means that there is a circle.
    Active,
    Known(Constant),
    /// Its error was already reported.
    Failed,
}

#[derive(Clone, Debug)]
struct Parameter {
    state: State,
    /// What defines it. Absent while only an override exists.
    definition: Option<(Arc<Expr>, Span)>,
    /// Whether the definition itself calls a function such as `agauss`. Then
    /// every use of the parameter has a value of its own, as in ngspice.
    is_random: bool,
}

/// A `.model` statement and its evaluated card.
#[derive(Clone)]
pub(crate) struct Model {
    pub(crate) command: Arc<Command>,
    /// `Some(None)` after a failure that was reported.
    pub(crate) card: Option<Option<Arc<ModelCard>>>,
    /// The sizes it is for, as one bin of a model: `Some(None)` when it is not one.
    pub(crate) bin: Option<Option<Box<SizeBin>>>,
    /// The card with that bin, once an element took it.
    pub(crate) binned: Option<Arc<ModelCard>>,
}

/// The names of the main circuit or of one subcircuit instance.
#[derive(Default)]
pub(crate) struct Scope {
    /// Put before local names: empty, or like `x1.x2.`.
    pub(crate) path: String,
    /// The circuit that contains this instance.
    pub(crate) caller: Option<ScopeId>,
    /// The scope that contains the definition of this subcircuit.
    pub(crate) enclosing: Option<ScopeId>,
    pub(crate) ports: Ports,
    /// How many copies of the instance are connected in parallel.
    pub(crate) multiplier: f64,
    parameters: HashMap<String, Parameter>,
    functions: HashMap<String, Arc<Function>>,
    pub(crate) subcircuits: HashMap<String, Arc<Subcircuit>>,
    pub(crate) models: HashMap<String, Model>,
    /// The models `name.1`, `name.2` and so on by `name`, in the order written.
    pub(crate) bins: HashMap<String, Vec<String>>,
}

/// The outside nodes of a subcircuit instance by port name.
#[derive(Default)]
pub(crate) struct Ports {
    pub(crate) nodes: HashMap<String, Unknown>,
    /// The full names of digital supplies of `PSpice` that nothing had used when
    /// the instance was made. They only become nodes when something does.
    pub(crate) unused: HashMap<String, String>,
    /// The port of the main circuit behind each of these ports, if currents into
    /// terminals are wanted.
    pub(crate) origins: HashMap<String, Port>,
}

impl Scope {
    /// The scope of the main circuit.
    pub(crate) fn main() -> Self {
        Self { multiplier: 1.0, ..Self::default() }
    }

    /// The scope of a subcircuit instance.
    pub(crate) fn instance(path: String, caller: ScopeId, enclosing: ScopeId) -> Self {
        Self { path, caller: Some(caller), enclosing: Some(enclosing), ..Self::main() }
    }
}

/// All scopes, and evaluation of expressions in them.
pub(crate) struct Scopes {
    list: Vec<Scope>,
    pub(crate) reports: Reports,
    /// Models from files.
    pub(crate) outside: OutsideModels,
    /// Modules of digital Verilog from files.
    pub(crate) modules: Modules,
    /// The IBIS files of buffers.
    pub(crate) chips: Chips,
    /// Circuit temperature in degrees Celsius, once it is known.
    pub(crate) temperature: Option<f64>,
    /// Whether an expression used the temperature as a constant.
    pub(crate) used_temperature: bool,
    /// The changes of a script that are still to be made.
    pub(crate) changes: Changes,
    /// What the present random functions belong to, if they are centred.
    pub(crate) owner: String,
    /// See [`Changeable::drawn`](crate::Changeable::drawn).
    pub(crate) drawn: Vec<Drawn>,
    drawn_places: HashSet<DrawPlace>,
    pub(crate) context: LoadContext,
    /// The folder of the main netlist.
    pub(crate) folder: PathBuf,
    pub(crate) dialect: Dialect,
    /// Whether ratings of devices count: `.option warn=1`.
    pub(crate) checks_ratings: bool,
    /// The share of them that may be used, if `.ratings` asks for a table.
    pub(crate) reported_ratings: Option<f64>,
    /// The option `gmin`, which expressions of `PSpice` can read.
    pub(crate) gmin: f64,
    /// What cards give to their elements, by the full name of the card.
    pub(crate) card_defaults: HashMap<String, CardDefaults>,
    /// The sizes of bins whose limits are plain numbers, by the address of the statement, which
    /// stays its own as long as this holds the statement.
    pub(crate) literal_bins: HashMap<*const Command, (Arc<Command>, SizeBin)>,
    /// The models being evaluated, to find one that is derived from itself.
    pub(crate) open_models: Vec<(ScopeId, String)>,
    /// What random functions start from.
    pub(crate) seed: Seed,
    /// Whether loading was cancelled and that was reported.
    stopped: bool,
    /// Numbers in the tables of all elements so far.
    table_values: usize,
}

impl std::ops::Index<ScopeId> for Scopes {
    type Output = Scope;

    fn index(&self, id: ScopeId) -> &Scope {
        &self.list[id.0]
    }
}

impl std::ops::IndexMut<ScopeId> for Scopes {
    fn index_mut(&mut self, id: ScopeId) -> &mut Scope {
        &mut self.list[id.0]
    }
}

impl Scopes {
    pub(crate) fn new(reports: Reports) -> Self {
        Self {
            list: Vec::new(),
            reports,
            outside: OutsideModels::default(),
            modules: Modules::default(),
            chips: Chips::default(),
            temperature: None,
            used_temperature: false,
            changes: Changes::default(),
            owner: String::new(),
            drawn: Vec::new(),
            drawn_places: HashSet::new(),
            context: LoadContext::default(),
            folder: PathBuf::new(),
            dialect: Dialect::default(),
            checks_ratings: false,
            reported_ratings: None,
            gmin: Options::default().gmin,
            card_defaults: HashMap::new(),
            literal_bins: HashMap::new(),
            open_models: Vec::new(),
            seed: Seed::default(),
            stopped: false,
            table_values: 0,
        }
    }

    /// Whether to give up because loading was cancelled. Expressions are the
    /// one part of a netlist whose cost is not in proportion to its size.
    pub(crate) fn is_stopped(&mut self) -> bool {
        if !self.stopped && self.context.cancel.check().is_err() {
            self.stopped = true;
            let start = Span::new(ohmic_base::SourceId(0), 0, 0);
            self.error(code::LOADING_STOPPED, "loading the netlist was stopped", start);
        }
        self.stopped
    }

    /// Counts the numbers of an element or a model, if there are many. `None` means
    /// that all together have more than the limits allow, which is reported once.
    pub(crate) fn count_values(&mut self, count: usize, span: Span) -> Option<()> {
        let was_full = self.has_too_many_values();
        if count > SHORT_TABLE {
            self.table_values = self.table_values.saturating_add(count);
        }
        if !self.has_too_many_values() {
            return Some(());
        }
        if !was_full {
            let limit = self.context.limits.table_values;
            let message = format!("the tables of all elements have more than {limit} numbers");
            self.error(code::CIRCUIT_LIMIT, message, span);
        }
        None
    }

    pub(crate) const fn has_too_many_values(&self) -> bool {
        self.table_values > self.context.limits.table_values
    }

    pub(crate) fn add(&mut self, scope: Scope) -> ScopeId {
        self.list.push(scope);
        ScopeId(self.list.len() - 1)
    }

    /// Every scope made so far.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Scope> {
        self.list.iter()
    }

    pub(crate) fn error(&mut self, code: &'static str, message: impl Into<String>, span: Span) {
        self.reports.push(Diagnostic::error(code, message, span));
    }

    /// Reports an error with what helps against it, if anything is known.
    pub(crate) fn error_with_help(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        span: Span,
        help: Option<String>,
    ) {
        let error = Diagnostic::error(code, message, span);
        self.reports.push(match help {
            Some(help) => error.with_help(help),
            None => error,
        });
    }

    /// Reports a model type that nothing offers, unless a file that could not
    /// be loaded may have it.
    pub(crate) fn missing_model(&mut self, message: impl Into<String>, span: Span) {
        if !self.reports.ignore_missing_names {
            self.error(code::WRONG_MODEL, message, span);
        }
    }

    pub(crate) fn warn(&mut self, code: &'static str, message: impl Into<String>, span: Span) {
        self.reports.push(Diagnostic::warning(code, message, span));
    }

    /// Fixes a parameter from outside.
    pub(crate) fn give(&mut self, scope: ScopeId, name: &str, value: Constant) {
        let parameter =
            Parameter { state: State::Given(value), definition: None, is_random: false };
        self[scope].parameters.insert(name.to_owned(), parameter);
    }

    /// Does something in a scope inside `scope` that has only these parameters.
    pub(crate) fn with_names<T>(
        &mut self,
        scope: ScopeId,
        names: Vec<(String, Constant)>,
        work: impl FnOnce(&mut Self, ScopeId) -> T,
    ) -> T {
        if names.is_empty() {
            return work(self, scope);
        }
        let count = self.list.len();
        let inner = self.add(Scope::instance(self[scope].path.clone(), scope, scope));
        names.into_iter().for_each(|(name, value)| self.give(inner, &name, value));
        let result = work(self, inner);
        self.list.truncate(count);
        result
    }

    /// Removes the parameters that a circuit around this instance has as well,
    /// so that their names mean those.
    pub(crate) fn follow_callers(&mut self, scope: ScopeId) {
        let Some(caller) = self[scope].caller else { return };
        let mut own = std::mem::take(&mut self[scope].parameters);
        own.retain(|name, _| !self.has_parameter(caller, name));
        self[scope].parameters = own;
    }

    /// Adds a `.param` definition, or the default of a subcircuit parameter.
    pub(crate) fn define(&mut self, scope: ScopeId, name: &Word, expr: &Arc<Expr>) {
        if matches!(name.text.as_str(), "time" | TEMPERATURE | "hertz") {
            let message = format!("`{}` is a simulation variable, not a parameter", name.text);
            return self.error(code::RESERVED_NAME, message, name.span);
        }
        if name.text == "temp" && scope == ScopeId::MAIN && self.dialect.reads_pspice_models() {
            let message = "`temp` is the temperature of the circuit; set it with `.temp`";
            return self.error(code::RESERVED_NAME, message, name.span);
        }
        let definition = Some((expr.clone(), name.span));
        let is_random = expr.draws();
        let Some(parameter) = self[scope].parameters.get_mut(&name.text) else {
            let parameter = Parameter { state: State::Pending, definition, is_random };
            self[scope].parameters.insert(name.text.clone(), parameter);
            return;
        };
        let given = matches!(parameter.state, State::Given(_));
        // Including the same file twice repeats its definitions; that is harmless.
        let replaced = parameter.definition.as_ref().is_some_and(|(_, span)| *span != name.span);
        (parameter.definition, parameter.is_random) = (definition, is_random);
        if !given {
            parameter.state = State::Pending;
        }
        // A block of `.alter` is there to replace.
        if replaced && self.changes.alteration == 0 {
            let message = if given {
                format!("this definition of `{}` has no effect; its value is given", name.text)
            } else {
                format!("this replaces an earlier definition of `{}`", name.text)
            };
            self.warn(code::PARAMETER_REPLACED, message, name.span);
        }
    }

    /// Adds a `.func` definition.
    pub(crate) fn define_function(&mut self, scope: ScopeId, function: &Arc<Function>) {
        let old = self[scope].functions.insert(function.name.clone(), function.clone());
        let old = old.filter(|_| self.changes.alteration == 0);
        self.check_duplicate(old.map(|old| old.span), "function", &function.name, function.span);
    }

    /// Reports a second definition, unless it is the same text included twice.
    pub(crate) fn check_duplicate(
        &mut self,
        old: Option<Span>,
        what: &str,
        name: &str,
        span: Span,
    ) {
        if old.is_some_and(|old| old != span) {
            let message = format!("the {what} `{name}` is already defined");
            self.error(code::DUPLICATE_DEFINITION, message, span);
        }
    }

    /// Names that were given but never defined.
    pub(crate) fn undefined(&self, scope: ScopeId) -> Vec<String> {
        let parameters = self[scope].parameters.iter();
        let mut names: Vec<String> = parameters
            .filter(|(_, parameter)| parameter.definition.is_none())
            .map(|(name, _)| name.clone())
            .collect();
        names.sort_unstable();
        names
    }

    /// Whether `name` is a parameter in this scope or its callers.
    pub(crate) fn has_parameter(&self, scope: ScopeId, name: &str) -> bool {
        self.find_parameter(scope, name).is_some()
    }

    /// Whether `name` is a parameter defined in this very scope.
    pub(crate) fn defines(&self, scope: ScopeId, name: &str) -> bool {
        self[scope].parameters.contains_key(name)
    }

    /// Whether this very scope says what `name` is, and not only an override.
    pub(crate) fn has_definition(&self, scope: ScopeId, name: &str) -> bool {
        self[scope].parameters.get(name).is_some_and(|parameter| parameter.definition.is_some())
    }

    /// Forgets evaluated parameters, after a definition or the temperature changed.
    pub(crate) fn forget_values(&mut self, scope: ScopeId) {
        for parameter in self[scope].parameters.values_mut() {
            if !matches!(parameter.state, State::Given(_)) {
                parameter.state = State::Pending;
            }
        }
    }

    /// Evaluates every parameter of the scope, so that mistakes in unused ones
    /// are reported too, and returns the values.
    pub(crate) fn evaluate_all(&mut self, scope: ScopeId) -> HashMap<String, f64> {
        let mut names: Vec<_> = self[scope]
            .parameters
            .iter()
            .map(|(name, parameter)| {
                (parameter.definition.as_ref().map(|(_, span)| (span.source, span.start)), name)
            })
            .collect();
        // Source order keeps chains short and messages stable.
        names.sort_unstable();
        let names: Vec<String> = names.into_iter().map(|(_, name)| name.clone()).collect();
        let mut values = HashMap::new();
        for name in names {
            self.settle(scope, &name);
            let state = self.find_parameter(scope, &name).map(|(_, parameter)| &parameter.state);
            if let Some(
                State::Known(Constant::Number(value)) | State::Given(Constant::Number(value)),
            ) = state
            {
                values.insert(name, *value);
            }
        }
        values
    }

    /// Evaluates a constant expression. `None` means that the reason why it has
    /// no value was reported.
    pub(crate) fn eval(&mut self, scope: ScopeId, expr: &Expr) -> Option<f64> {
        self.prepare(scope, expr);
        self.eval_prepared(scope, expr)
    }

    /// Evaluates an expression whose only variable is `s`. `None` means that the
    /// reason why it is no transfer function was reported.
    pub(crate) fn transfer_function(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
    ) -> Option<TransferFunction> {
        self.prepare(scope, expr);
        self.with_constants(scope, expr, |expr, constants| expr.transfer_function(constants))
    }

    /// Evaluates a loss of a line that depends on `s`. `None` means that the reason
    /// why it is not supported was reported.
    pub(crate) fn growing_loss(&mut self, scope: ScopeId, expr: &Expr) -> Option<GrowingLoss> {
        self.prepare(scope, expr);
        self.with_constants(scope, expr, |expr, constants| expr.growing_loss(constants))
    }

    /// Whether `expr` depends on voltages, currents or time, itself or through
    /// the functions it calls.
    pub(crate) fn varies(&self, scope: ScopeId, expr: &Expr) -> bool {
        let direct = |expr: &Expr| {
            expr.has_probes()
                || expr.names().any(|name| matches!(name, "time" | "hertz"))
                || expr.calls().any(|name| matches!(name, "idt" | "sdt"))
        };
        let mut waiting: Vec<String> = expr.calls().map(str::to_owned).collect();
        let mut seen: Vec<String> = Vec::new();
        let mut varies = direct(expr);
        while let Some(call) = waiting.pop().filter(|_| !varies) {
            if !seen.contains(&call)
                && let Some(function) = self.function(scope, &call)
            {
                varies = direct(&function.body);
                waiting.extend(function.body.calls().map(str::to_owned));
            }
            seen.push(call);
        }
        varies
    }

    /// Whether the ratings on models mean anything.
    pub(crate) const fn reads_ratings(&self) -> bool {
        self.checks_ratings || self.reported_ratings.is_some()
    }

    /// Evaluates one value of a statement, which must be a number.
    pub(crate) fn number(&mut self, scope: ScopeId, value: &Value) -> Option<f64> {
        let mut help = None;
        let (code, message) = match value {
            Value::Expr(expr) => return self.eval(scope, expr),
            Value::Word(word) => {
                if let Some(number) = self.dialect.parse_number(&word.text) {
                    return Some(number);
                }
                if self.has_parameter(scope, &word.text) {
                    self.settle(scope, &word.text);
                    let mut draws = self.draws(scope, word.span);
                    let value = self.known(scope, &word.text, &mut draws);
                    self.finish_draws(draws);
                    return value;
                }
                let message = format!("`{}` is neither a number nor a parameter", word.text);
                let is_name = word.text.starts_with(|c: char| c.is_alphabetic() || c == '_');
                help = drawing::help_for_value(&word.text).filter(|_| !is_name);
                (if is_name { syntax::UNKNOWN_NAME } else { syntax::BAD_NUMBER }, message)
            }
            Value::Text(text, _) => {
                (code::BAD_VALUE, format!("`{text}` is text, but a number is needed"))
            }
        };
        self.error_with_help(code, message, value.span(), help);
        None
    }

    /// Whether `value` looks like a number rather than a name.
    pub(crate) fn is_numeric(&self, scope: ScopeId, value: &Value) -> bool {
        match value {
            Value::Expr(_) => true,
            Value::Word(word) => {
                let is_number = |text: &str| self.dialect.parse_number(text).is_some();
                is_number(&word.text)
                    || self.has_parameter(scope, &word.text)
                        && self.text_of(scope, &word.text).is_none_or(|text| is_number(&text))
            }
            Value::Text(..) => false,
        }
    }

    /// Evaluates the parameters that `expr` needs.
    pub(crate) fn prepare(&mut self, scope: ScopeId, expr: &Expr) {
        for name in self.dependencies(scope, expr) {
            self.settle(scope, &name);
        }
    }

    /// The value of a parameter that was settled. One that is random gets a
    /// new value, unless it was given from outside.
    pub(crate) fn known(&self, scope: ScopeId, name: &str, draws: &mut Draws) -> Option<f64> {
        let (home, parameter) = self.find_parameter(scope, name)?;
        match (&parameter.state, &parameter.definition) {
            (State::Known(_), Some((expr, _))) if parameter.is_random => {
                draws.again(expr, |draws| self.drawn(home, expr, draws))
            }
            (State::Known(Constant::Number(value)) | State::Given(Constant::Number(value)), _) => {
                Some(*value)
            }
            (
                State::Known(Constant::Text(text)) | State::Given(Constant::Text(text)),
                definition,
            ) => {
                // ngspice puts the text in the place of the name.
                let number = self.dialect.parse_number(text);
                if number.is_none() {
                    let message = format!("`{name}` is the text `{text}`, but a number is needed");
                    let start = Span::new(ohmic_base::SourceId(0), 0, 0);
                    let span = definition.as_ref().map_or(start, |(_, span)| *span);
                    draws.errors.push(Diagnostic::error(code::BAD_VALUE, message, span));
                }
                number
            }
            _ => None,
        }
    }

    /// Evaluates the definition of a random parameter, whose first value has
    /// been computed before.
    fn drawn(&self, scope: ScopeId, expr: &Expr, draws: &mut Draws) -> Option<f64> {
        let mut constants =
            Constants { scopes: self, scope, failed: false, used_temperature: false, draws };
        let result = expr.eval_in(&mut constants);
        let failed = constants.failed;
        match result {
            _ if failed => None,
            Ok(value) => Some(value),
            Err(error) => {
                draws.errors.push(error);
                None
            }
        }
    }

    /// The random numbers for the expression at `span`.
    pub(crate) fn draws(&self, scope: ScopeId, span: Span) -> Draws {
        self.seed.draws(&self[scope].path, span, self.changes.centred.as_ref())
    }

    /// Reports what went wrong, and notes the random functions if somebody asks for them.
    pub(crate) fn finish_draws(&mut self, draws: Draws) {
        draws.errors.into_iter().for_each(|error| self.reports.push(error));
        for (place, distribution) in draws.found {
            // Some expressions are evaluated more than once.
            if self.drawn_places.insert(place.clone()) {
                let owner = self.owner.clone();
                self.drawn.push(Drawn { place, owner, distribution });
            }
        }
    }

    /// Does something for what has this name, to which the random functions in it then belong.
    pub(crate) fn owned_by<T>(
        &mut self,
        name: impl FnOnce(&Self) -> String,
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        if self.changes.centred.is_none() {
            return work(self);
        }
        let name = name(self);
        let before = std::mem::replace(&mut self.owner, name);
        let result = work(self);
        self.owner = before;
        result
    }

    pub(crate) fn function(&self, scope: ScopeId, name: &str) -> Option<Arc<Function>> {
        self.enclosing(scope).find_map(|id| self[id].functions.get(name).cloned())
    }

    /// The scope and all that enclose it, innermost first.
    pub(crate) fn enclosing(&self, scope: ScopeId) -> impl Iterator<Item = ScopeId> {
        std::iter::successors(Some(scope), |id| self[*id].enclosing)
    }

    fn find_parameter(&self, scope: ScopeId, name: &str) -> Option<(ScopeId, &Parameter)> {
        std::iter::successors(Some(scope), |id| self[*id].caller)
            .find_map(|id| self[id].parameters.get(name).map(|parameter| (id, parameter)))
    }

    /// Gives a parameter its value or marks it as failed.
    ///
    /// The search keeps its own stack, so chains of any length are safe.
    /// Parameters of callers were all evaluated before this scope was made.
    fn settle(&mut self, scope: ScopeId, name: &str) {
        let mut stack = vec![name.to_owned()];
        while let Some(name) = stack.last().cloned() {
            if self.is_stopped() {
                return;
            }
            let Some(parameter) = self[scope].parameters.get_mut(&name) else {
                stack.pop();
                continue;
            };
            let Some((expr, _)) = parameter.definition.clone() else {
                stack.pop();
                continue;
            };
            match parameter.state {
                State::Pending => {
                    parameter.state = State::Active;
                    for needed in self.dependencies(scope, &expr) {
                        match self[scope].parameters.get(&needed).map(|found| &found.state) {
                            Some(State::Pending) => stack.push(needed),
                            Some(State::Active) => self.report_cycle(scope, &stack, &needed),
                            _ => {}
                        }
                    }
                }
                State::Active => {
                    // Everything it needs is settled by now.
                    let value = self.owned_by(
                        |scopes| format!("{}{name}", scopes[scope].path),
                        |scopes| scopes.constant(scope, &expr),
                    );
                    let state = value.map_or(State::Failed, State::Known);
                    if let Some(parameter) = self[scope].parameters.get_mut(&name) {
                        parameter.state = state;
                    }
                    stack.pop();
                }
                State::Given(_) | State::Known(_) | State::Failed => {
                    stack.pop();
                }
            }
        }
    }

    /// The value or the text of a definition whose names are settled.
    fn constant(&mut self, scope: ScopeId, expr: &Expr) -> Option<Constant> {
        let Some(parts) = self.texts(scope, expr) else {
            return self.eval_prepared(scope, expr).map(Constant::Number);
        };
        match parts {
            Ok(text) => Some(Constant::Text(text.into())),
            Err(name) => {
                let message = format!("`{name}` has no text to join");
                self.error(code::BAD_VALUE, message, expr.span());
                None
            }
        }
    }

    /// The joined parts of a text, or the name that has no text. `None` means that
    /// `expr` is no text.
    fn texts(&self, scope: ScopeId, expr: &Expr) -> Option<Result<String, String>> {
        let parts = expr.text_parts()?;
        let mut text = String::new();
        for part in &parts {
            match part {
                TextPart::Literal(literal) => text.push_str(literal),
                TextPart::Parameter(name) => match self.text_of(scope, name) {
                    Some(found) => text.push_str(&found),
                    None if parts.len() == 1 => return None,
                    None => return Some(Err((*name).to_owned())),
                },
            }
        }
        Some(Ok(text))
    }

    /// The text of a parameter that was settled, if it is one.
    pub(crate) fn text_of(&self, scope: ScopeId, name: &str) -> Option<Arc<str>> {
        match &self.find_parameter(scope, name)?.1.state {
            State::Known(Constant::Text(text)) | State::Given(Constant::Text(text)) => {
                Some(Arc::clone(text))
            }
            _ => None,
        }
    }

    /// The text that a value of a statement is or names.
    pub(crate) fn text(&mut self, scope: ScopeId, value: &Value) -> Option<Arc<str>> {
        match value {
            Value::Text(text, _) => Some(text.as_str().into()),
            Value::Word(word) => {
                self.settle(scope, &word.text);
                self.text_of(scope, &word.text)
            }
            Value::Expr(expr) => {
                let name = expr.text_parts().and_then(|parts| match parts[..] {
                    [TextPart::Parameter(name)] => Some(name),
                    _ => None,
                })?;
                self.settle(scope, name);
                self.text_of(scope, name)
            }
        }
    }

    fn eval_prepared(&mut self, scope: ScopeId, expr: &Expr) -> Option<f64> {
        self.with_constants(scope, expr, |expr, constants| expr.eval_in(constants))
    }

    /// Evaluates `expr` with the parameters of `scope` and reports what is wrong.
    fn with_constants<T>(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        evaluate: impl FnOnce(&Expr, &mut dyn Environment) -> Result<T, Diagnostic>,
    ) -> Option<T> {
        let mut draws = self.draws(scope, expr.span());
        let mut constants = Constants {
            scopes: self,
            scope,
            failed: false,
            used_temperature: false,
            draws: &mut draws,
        };
        let result = evaluate(expr, &mut constants);
        let (failed, used_temperature) = (constants.failed, constants.used_temperature);
        self.used_temperature |= used_temperature;
        self.finish_draws(draws);
        match result {
            _ if failed => None,
            Ok(value) => Some(value),
            Err(error) => {
                self.reports.push(error);
                None
            }
        }
    }

    /// Reports the circle that closes when `name` is needed again.
    fn report_cycle(&mut self, scope: ScopeId, stack: &[String], name: &str) {
        let is_active = |name: &&String| {
            let parameter = self[scope].parameters.get(*name);
            parameter.is_some_and(|parameter| matches!(parameter.state, State::Active))
        };
        let active: Vec<&String> = stack.iter().filter(is_active).collect();
        let start = active.iter().position(|active| *active == name).unwrap_or(0);
        let mut chain: Vec<&str> = active[start..].iter().map(|name| name.as_str()).collect();
        chain.push(name);
        let message = format!("parameters depend on each other: {}", chain.join(" -> "));
        let Some(parameter) = self[scope].parameters.get_mut(name) else { return };
        parameter.state = State::Failed;
        let span = parameter.definition.as_ref().map(|(_, span)| *span);
        if let Some(span) = span {
            self.error(code::PARAMETER_CYCLE, message, span);
        }
    }

    /// The functions of the main circuit.
    pub(crate) fn functions(&self) -> HashMap<String, Arc<Function>> {
        self[ScopeId::MAIN].functions.clone()
    }

    /// The names an expression reads, those in the functions it calls included.
    fn dependencies(&self, scope: ScopeId, expr: &Expr) -> Vec<String> {
        let mut names: Vec<String> = expr.names().map(str::to_owned).collect();
        let mut waiting: Vec<String> = expr.calls().map(str::to_owned).collect();
        let mut seen: Vec<String> = Vec::new();
        while let Some(call) = waiting.pop() {
            if seen.contains(&call) {
                continue;
            }
            if let Some(function) = self.function(scope, &call) {
                let is_argument = |name: &&str| function.arguments.iter().any(|arg| arg == name);
                names.extend(
                    function.body.names().filter(|name| !is_argument(name)).map(str::to_owned),
                );
                waiting.extend(function.body.calls().map(str::to_owned));
            }
            seen.push(call);
        }
        names
    }
}

/// The environment of constant expressions.
struct Constants<'a> {
    scopes: &'a Scopes,
    scope: ScopeId,
    /// Whether a parameter without a value was used.
    failed: bool,
    used_temperature: bool,
    draws: &'a mut Draws,
}

impl Environment for Constants<'_> {
    fn name(&mut self, name: &str) -> Option<Symbol> {
        if name == TEMPERATURE
            && let Some(temperature) = self.scopes.temperature
        {
            self.used_temperature = true;
            return Some(Symbol::Constant(temperature));
        }
        if !self.scopes.has_parameter(self.scope, name) {
            let is_option = name == "gmin" && self.scopes.dialect == Dialect::Pspice;
            return is_option.then_some(Symbol::Constant(self.scopes.gmin));
        }
        let value = self.scopes.known(self.scope, name, self.draws);
        self.failed |= value.is_none();
        Some(Symbol::Constant(value.unwrap_or(f64::NAN)))
    }

    fn function(&mut self, name: &str) -> Option<Arc<Function>> {
        self.scopes.function(self.scope, name)
    }

    fn is_parameter(&self) -> bool {
        true
    }

    fn random(&mut self) -> Option<&mut Random> {
        Some(&mut self.draws.random)
    }

    fn chosen(&mut self, distribution: &Distribution) -> Option<f64> {
        self.draws.chosen(distribution)
    }
}
