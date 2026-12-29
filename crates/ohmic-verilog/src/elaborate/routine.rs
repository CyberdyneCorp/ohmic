//! Functions and tasks.
//!
//! A function is written out once and called. A task is written out wherever it is used, because it
//! can wait: each copy belongs to one process.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::declare::{PortType, Shape};
use super::real::Goal;
use super::scope::{Role, ScopeId, Symbol, View};
use super::wreal::NUMBER;
use super::{Elaborator, Routine as RoutineKind};
use crate::design::{Code, CodeId, ExprId, Fill, Function, FunctionId, Node, Op};
use crate::limits::WIDEST;
use crate::problem::Checked;
use crate::tree::{
    Declaration, Declared, Direction, Expr, ExprKind, Kind, Routine, Statement, Type, Word,
};

/// What a call needs of the stack, in operators.
pub(super) const CALL: u32 = 10;

impl Elaborator<'_> {
    /// The function behind a name, which is written out when it is first needed.
    pub(super) fn function(&mut self, scope: ScopeId, word: &Word) -> Checked<FunctionId> {
        let (home, symbol) = self.find_routine(scope, word)?;
        let routine = match symbol {
            Symbol::Function(_, Some(id)) => return Ok(id),
            Symbol::Function(routine, None) => routine,
            _ => return Err(Self::wrong_kind(word.place, &word.text, "a function")),
        };
        self.separate(word.place, |this| this.write_function(home, &routine))
    }

    /// Writes something out whose variables do not belong to what is around its use.
    fn separate<T>(
        &mut self,
        place: Place,
        write: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<T> {
        let outer_locals = std::mem::take(&mut self.locals);
        let result = self.apart(|this| this.deeper(place, write));
        self.locals = outer_locals;
        result
    }

    fn write_function(&mut self, home: ScopeId, routine: &Arc<Routine>) -> Checked<FunctionId> {
        let place = routine.name.place;
        let first = self.design.signals.len() as u32;
        let scope = self.inner_scope(home, &routine.name.text, place)?;
        let formals = self.formals(scope, routine)?;
        if self.around.is_system && has_results(routine) {
            let what = "a function with `output`, `inout` or `ref` arguments inside an expression";
            return Err(Problem::unsupported(place, what)
                .with_help("give its result to a variable: `result = function(...);`")
                .into());
        }
        let is_empty = formals.is_empty() && !self.around.is_system;
        if is_empty || formals.iter().any(|(direction, _)| *direction != Direction::Input) {
            let message = "a function has at least one input, and nothing but inputs";
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        let result = self.result_of(scope, routine)?;
        let signed = result.signed;
        self.design.codes.push(Code::default());
        let code = CodeId(self.design.codes.len() as u32 - 1);
        self.design.functions.push(Function {
            arguments: formals.iter().map(|(_, view)| view.signal).collect(),
            result: result.signal,
            signed,
            locals: None,
            code,
            height: CALL,
            varies: true,
        });
        let id = FunctionId(self.design.functions.len() as u32 - 1);
        if self.around.is_system {
            let views = formals.into_iter().map(|(_, view)| view).collect();
            self.state.function_kinds.insert(id, (views, self.data_of_view(&result)));
        }
        // The body may call the function itself.
        let name = routine.name.text.clone();
        let mut wanted = Some(result);
        if matches!(self.scope(home).names.get(&name), Some(Symbol::Task(..))) {
            self.state.recursive.insert((home, name), id);
            wanted = None;
        } else {
            let symbol = Symbol::Function(routine.clone(), Some(id));
            self.scopes[home.0].names.insert(name, symbol);
        }
        let outer =
            (std::mem::take(&mut self.code), std::mem::take(&mut self.blocks), self.routine);
        self.routine = Some(RoutineKind::Function);
        let automatic = routine.is_automatic.then_some(scope);
        let outer_result = std::mem::replace(&mut self.state.result, wanted);
        let outer_scope = std::mem::replace(&mut self.state.automatic, automatic);
        let outer_home = self.state.home.replace(home);
        let written = self.routine_body(scope, routine);
        (self.state.result, self.state.automatic) = (outer_result, outer_scope);
        self.state.home = outer_home;
        self.code.push(Op::End, place);
        let body = std::mem::replace(&mut self.code, outer.0);
        (self.blocks, self.routine) = (outer.1, outer.2);
        written?;
        let mut varies = false;
        for op in &body.ops {
            let inside = Some((id, first));
            op.for_each_expr(|expr| varies = varies || self.design.varies(expr, inside));
        }
        let height = self.design.height_of_code(&body) + CALL;
        let function = &mut self.design.functions[id.index()];
        function.locals = routine.is_automatic.then(|| std::mem::take(&mut self.locals));
        (function.height, function.varies) = (height, varies);
        self.design.codes[code.index()] = body;
        Ok(id)
    }

    /// Declares the result of a function under the name of the function.
    fn result_of(&mut self, scope: ScopeId, routine: &Routine) -> Checked<View> {
        let typed = self.typed(scope, &routine.kind)?;
        let (signed, vector, arrays, data) = (typed.signed, typed.vector, typed.arrays, typed.data);
        let kind = if typed.kind == Some(Kind::Real) { Kind::Real } else { Kind::Reg };
        let shape = Shape { kind, signed, vector, arrays, data };
        let result = self.shaped(&shape, routine.name.place)?;
        self.state.private.insert(result.signal);
        self.enter(scope, &routine.name, Symbol::Signal(result.clone()))?;
        Ok(result)
    }

    /// Declares the arguments of a routine, in their order.
    fn formals(&mut self, scope: ScopeId, routine: &Routine) -> Checked<Vec<(Direction, View)>> {
        let ports = self.port_types(scope, routine.declarations.iter());
        let mut formals = Vec::new();
        for word in formal_names(routine) {
            let Some(PortType { direction, kind, signed, vector, arrays, data, .. }) =
                ports.get(&word.text).cloned()
            else {
                continue;
            };
            let is_net = matches!(kind, Kind::Net(_)) && kind != NUMBER;
            let kind = if is_net { Kind::Reg } else { kind };
            let kind = if self.around.is_system && kind == NUMBER { Kind::Real } else { kind };
            let shape = Shape { kind, signed, vector, arrays, data };
            let view = self.shaped(&shape, word.place)?;
            self.state.private.insert(view.signal);
            self.enter(scope, word, Symbol::Signal(view.clone()))?;
            if direction == Direction::Input && routine.references.contains(&word.text) {
                self.state.constants.insert(view.signal);
            }
            formals.push((direction, view));
        }
        Ok(formals)
    }

    /// The declarations and statements of a routine whose arguments exist.
    fn routine_body(&mut self, scope: ScopeId, routine: &Routine) -> Checked<()> {
        self.local_variables(scope, &routine.declarations, routine.is_automatic)?;
        self.routine_statements(scope, routine)
    }

    fn routine_statements(&mut self, scope: ScopeId, routine: &Routine) -> Checked<()> {
        let home = self.scope(scope).parent.unwrap_or(scope);
        self.in_block(home, &routine.name.text, |this| {
            routine.body.iter().try_for_each(|statement| this.statement(scope, statement))
        })
    }

    /// Variables and parameters at the start of a block or routine. Arguments exist already.
    pub(super) fn local_variables(
        &mut self,
        scope: ScopeId,
        declarations: &[Declaration],
        is_automatic: bool,
    ) -> Checked<()> {
        for declaration in declarations {
            match declaration {
                Declaration::Parameters { kind, values, .. } => {
                    self.parameters(scope, kind, values, |_| None)?;
                }
                Declaration::Signals { direction: None, kind, names, .. } => {
                    if let Some(Kind::Net(_)) = kind.kind {
                        let place =
                            names.first().map_or(Place::START, |declared| declared.name.place);
                        let message = "a net cannot be declared inside a procedure";
                        return Err(Problem::error(code::NOT_HERE, place, message).into());
                    }
                    for declared in names {
                        if self.scope(scope).names.contains_key(&declared.name.text) {
                            // An argument with its type, unless it is a mistake.
                            if is_formal(declarations, &declared.name) {
                                continue;
                            }
                        }
                        if self.around.is_system {
                            self.system_variable(scope, kind, declared)?;
                            continue;
                        }
                        let view = self.declare(scope, kind, declared)?;
                        if is_automatic && declared.value.is_some() {
                            let what = "a value in the declaration of an automatic variable";
                            return Err(Problem::unsupported(declared.name.place, what).into());
                        }
                        if let Some(view) = view {
                            self.initial_value(scope, &view, declared)?;
                        }
                    }
                }
                Declaration::Signals { .. } => {}
                Declaration::Named(kind, declared) => self.name_type(scope, kind, declared)?,
                Declaration::Types { values, .. } => {
                    self.type_parameters(scope, values, |_| None)?;
                }
                Declaration::Import(list) => self.import(scope, list)?,
                Declaration::Genvar(words) => {
                    let place = words.first().map_or(Place::START, |word| word.place);
                    let message = "a `genvar` cannot be declared inside a procedure";
                    return Err(Problem::error(code::NOT_HERE, place, message).into());
                }
            }
        }
        Ok(())
    }

    /// A variable of a block or routine in SystemVerilog, automatic or static.
    fn system_variable(&mut self, scope: ScopeId, kind: &Type, declared: &Declared) -> Checked<()> {
        let name = &declared.name;
        if kind.is_automatic.unwrap_or(self.state.automatic.is_some()) {
            let Some(view) = self.declare(scope, kind, declared)? else { return Ok(()) };
            self.state.private.insert(view.signal);
            return self.begin_variable(scope, &view, declared);
        }
        let key = self.state.home.map(|home| (home, name.place));
        if let Some(known) = key.and_then(|key| self.state.kept.get(&key)).cloned() {
            return self.enter(scope, name, known);
        }
        let view = self.apart(|this| this.declare(scope, kind, declared))?;
        let Some(view) = view else { return Ok(()) };
        self.state.private.insert(view.signal);
        // Calls of an automatic function do not begin it anew.
        self.locals.retain(|local| *local != view.signal);
        if let (Some(key), Some(symbol)) = (key, self.scope(scope).names.get(&name.text)) {
            let symbol = symbol.clone();
            self.state.kept.insert(key, symbol);
        }
        if kind.is_automatic.is_none() && declared.value.is_some() {
            let message = format!("`{}` gets this value once, before the simulation", name.text);
            let help = "write `static`, or `automatic` for a value at each start of the block";
            self.report(Problem::warning(code::NO_EFFECT, name.place, message).with_help(help));
        }
        self.initial_value(scope, &view, declared)
    }

    /// Gives an automatic variable the value that it has at the start of its block.
    fn begin_variable(&mut self, scope: ScopeId, view: &View, declared: &Declared) -> Checked<()> {
        let place = declared.name.place;
        let data = self.data_of_view(view);
        let value = match &declared.value {
            Some(value) => self.for_data(scope, value, &data)?,
            // A function clears its own variables.
            None if self.routine == Some(RoutineKind::Function)
                && self.state.automatic == Some(scope)
                && !data.has_own_start() =>
            {
                return Ok(());
            }
            None if data.width() > u64::from(WIDEST) => {
                let what = "an automatic variable with so many bits";
                return Err(Problem::unsupported(place, what)
                    .with_help("declare it as `static`")
                    .into());
            }
            None => self.constant(data.first_bits(), data.signed(), place)?,
        };
        self.push(Op::Assign(Box::new(Self::whole_target(view)), value), place).map(drop)
    }

    /// Begins a block whose variables exist already.
    pub(super) fn enter_again(
        &mut self,
        scope: ScopeId,
        declarations: &[Declaration],
    ) -> Checked<()> {
        if let Some(frame) = self.state.block_frames.get(&scope) {
            self.push(Op::Enter(*frame), Place::START)?;
        }
        for declaration in declarations {
            let Declaration::Signals { kind, names, .. } = declaration else { continue };
            let is_automatic = kind.is_automatic.unwrap_or(self.state.automatic.is_some());
            for declared in names.iter().filter(|_| is_automatic) {
                let view = self.view(scope, &declared.name)?;
                self.begin_variable(scope, &view, declared)?;
            }
        }
        Ok(())
    }

    /// Writes out a function with results in its arguments before the assignment that uses it.
    pub(super) fn called_first(&mut self, scope: ScopeId, value: &Expr) -> Checked<Option<View>> {
        if !self.around.is_system {
            return Ok(None);
        }
        let call = self.scoped_call(scope, value)?;
        let ExprKind::Call(word, arguments) = &call.as_ref().unwrap_or(value).kind else {
            return Ok(None);
        };
        let Ok((home, Symbol::Function(routine, _))) = self.find_routine(scope, word) else {
            return Ok(None);
        };
        if !has_results(&routine) {
            return Ok(None);
        }
        let given = arranged(&routine, word, arguments)?;
        self.deeper(word.place, |this| this.write_task(scope, home, &routine, None, &given))
    }

    /// The call of a function whose arguments have types.
    fn typed_call(
        &mut self,
        scope: ScopeId,
        (word, id): (&Word, FunctionId),
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        let (home, symbol) = self.find_routine(scope, word)?;
        let Symbol::Function(routine, _) = symbol else {
            return Err(Self::wrong_kind(word.place, &word.text, "a function"));
        };
        self.called(scope, (home, id), &arranged(&routine, word, arguments)?, place)
    }

    fn called(
        &mut self,
        scope: ScopeId,
        (home, id): (ScopeId, FunctionId),
        arguments: &[Given<'_>],
        place: Place,
    ) -> Checked<ExprId> {
        let (views, result) = self
            .state
            .function_kinds
            .get(&id)
            .cloned()
            .unwrap_or_else(|| (Vec::new(), Arc::new(super::data::Data::BIT)));
        let mut values = Vec::new();
        for (view, given) in views.iter().zip(arguments) {
            let from = if given.is_usual { home } else { scope };
            values.push(self.for_data(from, given.value, &self.data_of_view(view))?);
        }
        let width = result.width() as u32;
        self.node(Node::Call(id, values.into()), width, result.signed(), place)
    }

    pub(super) fn call(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        if let Some(id) = self.own_process(word, arguments)? {
            return Ok(id);
        }
        let id = self.function(scope, word)?;
        if self.around.is_system {
            return self.typed_call(scope, (word, id), arguments, place);
        }
        let function = self.design.functions[id.index()].clone();
        if function.arguments.len() != arguments.len() {
            return Err(Self::wrong_count(word, function.arguments.len(), arguments.len()));
        }
        let mut values = Vec::new();
        for (signal, argument) in function.arguments.iter().zip(arguments) {
            let signal = self.design.signal(*signal);
            let goal = Goal { width: signal.width, is_real: signal.is_real };
            values.push(self.for_target(scope, argument, goal)?);
        }
        let width = self.design.signal(function.result).width;
        self.node(Node::Call(id, values.into()), width, function.signed, place)
    }

    fn wrong_count(word: &Word, wanted: usize, found: usize) -> Box<Problem> {
        let message = format!("`{}` takes {wanted} arguments, not {found}", word.text);
        Problem::error(code::BAD_ARGUMENTS, word.place, message).into()
    }

    /// Writes out a task: the arguments go in, its statements follow, and results come out.
    pub(super) fn task(&mut self, scope: ScopeId, word: &Word, arguments: &[Expr]) -> Checked<()> {
        if self.around.is_system {
            return self.system_call(scope, (word, arguments), false);
        }
        if self.routine == Some(RoutineKind::Function) {
            let message = "a function cannot use a task";
            return Err(Problem::error(code::NOT_HERE, word.place, message).into());
        }
        let (home, symbol) = self.find_routine(scope, word)?;
        let Symbol::Task(routine, shared) = symbol else {
            return Err(Self::wrong_kind(word.place, &word.text, "a task"));
        };
        let count = formal_names(&routine).count();
        if count != arguments.len() {
            return Err(Self::wrong_count(word, count, arguments.len()));
        }
        let given: Vec<Given<'_>> =
            arguments.iter().map(|value| Given { value, is_usual: false }).collect();
        self.deeper(word.place, |this| this.write_task(scope, home, &routine, shared, &given))
            .map(drop)
    }

    /// A task or function of SystemVerilog as a statement. The result of a function is lost.
    pub(super) fn system_call(
        &mut self,
        scope: ScopeId,
        (word, arguments): (&Word, &[Expr]),
        is_wanted: bool,
    ) -> Checked<()> {
        let place = word.place;
        let (home, symbol) = self.find_routine(scope, word)?;
        let (routine, shared) = match symbol {
            Symbol::Task(routine, shared) => (routine, shared),
            Symbol::Function(routine, _) if has_results(&routine) => (routine, None),
            _ => {
                let id = self.function(scope, word)?;
                if !is_wanted {
                    let message = format!("the result of `{}` is lost", word.text);
                    self.report(
                        Problem::warning(code::NO_EFFECT, place, message)
                            .with_help("`void'(function(...));` says that this is intended"),
                    );
                }
                let value = self.typed_call(scope, (word, id), arguments, place)?;
                let width = self.design.expr(value).width;
                let lost = self.signal(u64::from(width), Fill::Unknown, None, place)?;
                let target = Box::new(super::statement::whole(lost, width));
                return self.push(Op::Assign(target, value), place).map(drop);
            }
        };
        let is_timeless = self.routine.is_some_and(|routine| !routine.can_wait());
        if is_timeless && !routine.is_function {
            let message = "a function cannot use a task";
            return Err(Problem::error(code::NOT_HERE, place, message).into());
        }
        let given = arranged(&routine, word, arguments)?;
        let name = (home, routine.name.text.clone());
        if self.state.open.contains(&name) || self.state.recursive.contains_key(&name) {
            return self.recursive_call(scope, (name, &routine), &given, place);
        }
        self.state.open.push(name);
        let written =
            self.deeper(place, |this| this.write_task(scope, home, &routine, shared, &given));
        self.state.open.pop();
        written.map(drop)
    }

    /// A function without a result that calls itself is called like those with one.
    fn recursive_call(
        &mut self,
        scope: ScopeId,
        (name, routine): ((ScopeId, Arc<str>), &Arc<Routine>),
        given: &[Given<'_>],
        place: Place,
    ) -> Checked<()> {
        let problem = |what: &str| {
            Err(Problem::unsupported(place, what)
                .with_help("an `automatic` function that only has inputs can call itself")
                .into())
        };
        if !routine.is_function {
            return problem("a task that calls itself");
        }
        if !routine.is_automatic || has_results(routine) || !routine.references.is_empty() {
            return problem(
                "a function that calls itself, and is static or gives something back by its arguments",
            );
        }
        let home = name.0;
        let id = match self.state.recursive.get(&name) {
            Some(id) => *id,
            None => self.separate(place, |this| this.write_function(home, routine))?,
        };
        let value = self.called(scope, (home, id), given, place)?;
        let lost = self.signal(1, Fill::Unknown, None, place)?;
        self.push(Op::Assign(Box::new(super::statement::whole(lost, 1)), value), place).map(drop)
    }

    /// Lets an argument be another name for a variable of the caller.
    fn refer(
        &mut self,
        (caller, scope): (ScopeId, ScopeId),
        routine: &Routine,
        word: &Word,
        argument: &Expr,
    ) -> Checked<()> {
        if !routine.is_automatic {
            let message = "a `ref` belongs to an `automatic` function or task";
            return Err(Problem::error(code::NOT_HERE, word.place, message).into());
        }
        let own = self.data_of_view(&self.view(scope, word)?);
        let other = self.named(caller, argument)?;
        let argument = other.as_ref().unwrap_or(argument);
        let ExprKind::Name(name, choices) = &argument.kind else {
            let message = format!("the argument `{}` needs a variable", word.text);
            return Err(Problem::error(code::WRONG_KIND, argument.place, message).into());
        };
        let view = self.view(caller, name)?;
        if view.role != Role::Variable {
            return Err(Self::wrong_kind(argument.place, &name.text, "a variable"));
        }
        let picked = self.pick(caller, &view, name, choices)?;
        if *picked.data != *own && !picked.data.fits(&own) {
            return Err(Self::wrong_type(argument.place, &picked.data, &own));
        }
        let Some(start) = picked.location.fixed() else {
            let what = "a `ref` argument whose place depends on a value";
            return Err(Problem::unsupported(argument.place, what)
                .with_help("use `inout`, which copies the value")
                .into());
        };
        let is_constant = formal_directions(routine)
            .any(|(way, name)| name.text == word.text && way == Direction::Input);
        let role = if is_constant { Role::ReadOnly } else { Role::Variable };
        let alias = Self::view_as(view.signal, start, &picked.data, role);
        self.scopes[scope.0].names.insert(word.text.clone(), Symbol::Signal(alias));
        self.state.references.push((scope, word.text.clone()));
        Ok(())
    }

    /// Refuses a `ref` argument in a `fork` whose parts can run when the task has ended (9.3.2).
    pub(super) fn can_refer(&self, scope: ScopeId, word: &Word) -> Checked<()> {
        let mut outside = self.state.references.iter().take(self.state.outside);
        if !outside.any(|(own, name)| *own == scope && *name == word.text) {
            return Ok(());
        }
        let message = format!("`{}` is a `ref`, and this process can live longer", word.text);
        Err(Problem::error(code::NOT_HERE, word.place, message)
            .with_help("give its value to a variable at the start of the `fork`")
            .into())
    }

    /// The scope of a new use of a task, with its arguments, and their frame if they need one.
    fn task_scope(&mut self, home: ScopeId, routine: &Routine) -> Checked<(ScopeId, Option<u32>)> {
        let is_system = self.around.is_system;
        let place = routine.name.place;
        let scope = self.inner_scope(home, &routine.name.text, place)?;
        let formals = |this: &mut Self| this.formals(scope, routine).map(drop);
        let frame = if routine.is_automatic {
            let is_shared = is_system && routine.body.iter().any(Statement::has_loose_fork);
            self.framed(is_shared, place, formals)?
        } else {
            self.apart(formals)?;
            None
        };
        if !is_system {
            self.local_variables(scope, &routine.declarations, routine.is_automatic)?;
        }
        Ok((scope, frame))
    }

    fn write_task(
        &mut self,
        caller: ScopeId,
        home: ScopeId,
        routine: &Arc<Routine>,
        shared: Option<ScopeId>,
        arguments: &[Given<'_>],
    ) -> Checked<Option<View>> {
        let is_system = self.around.is_system;
        // A void function is a task without a result.
        let has_result =
            matches!(self.scope(home).names.get(&routine.name.text), Some(Symbol::Function(..)));
        let (scope, frame) = match shared {
            Some(scope) => (scope, None),
            None => self.task_scope(home, routine)?,
        };
        let result = if !has_result {
            None
        } else if routine.is_automatic {
            Some(self.result_of(scope, routine)?)
        } else {
            Some(self.apart(|this| this.result_of(scope, routine))?)
        };
        if !routine.is_automatic && !has_result {
            let symbol = Symbol::Task(routine.clone(), Some(scope));
            self.scopes[home.0].names.insert(routine.name.text.clone(), symbol);
        }
        let ports: Vec<(Direction, &Word)> = formal_directions(routine).collect();
        let mut results = Vec::new();
        for ((direction, word), given) in ports.into_iter().zip(arguments) {
            let (argument, from) = (given.value, if given.is_usual { home } else { caller });
            // A copy does the same for a `const ref` where no time passes.
            let is_same = direction == Direction::Input && routine.is_function;
            if routine.references.contains(&word.text) && !is_same {
                self.refer((caller, scope), routine, word, argument)?;
                continue;
            }
            let view = self.view(scope, word)?;
            if direction != Direction::Output {
                let value = if is_system {
                    self.for_data(from, argument, &self.data_of_view(&view))?
                } else {
                    self.for_target(from, argument, self.goal(&view))?
                };
                let target = Self::whole_target(&view);
                self.code.push(Op::Assign(Box::new(target), value), argument.place);
            }
            if direction != Direction::Input {
                results.push((view, argument));
            }
        }
        let outer = (std::mem::take(&mut self.blocks), self.routine);
        self.routine = Some(if is_system && routine.is_function {
            let in_function = outer.1.is_some_and(RoutineKind::is_in_function);
            RoutineKind::Inlined { in_function }
        } else {
            RoutineKind::Task
        });
        let outer_result = std::mem::replace(&mut self.state.result, result.clone());
        let automatic = routine.is_automatic.then_some(scope);
        let outer_scope = std::mem::replace(&mut self.state.automatic, automatic);
        let outer_home = self.state.home.replace(home);
        let written = self.inlined(scope, routine, (shared.is_some(), frame));
        (self.state.result, self.state.automatic) = (outer_result, outer_scope);
        self.state.home = outer_home;
        (self.blocks, self.routine) = outer;
        written?;
        self.results(caller, results)?;
        Ok(result)
    }

    /// Copies what a routine gives back to the variables of its caller.
    fn results(&mut self, caller: ScopeId, results: Vec<(View, &Expr)>) -> Checked<()> {
        for (view, argument) in results {
            let target = self.target(caller, argument, Role::Variable)?;
            if self.around.is_system {
                let value = self.out_of(caller, &view, argument, &target)?;
                self.push(Op::Assign(Box::new(target), value), argument.place)?;
                continue;
            }
            let goal = self.goal_of(&target, argument.place)?;
            if goal.is_real != self.is_real(view.signal) {
                let what = "a result of a task that changes between real and whole numbers";
                return Err(Problem::unsupported(argument.place, what).into());
            }
            let node = Node::Signal(view.signal);
            let value = self.node(node, view.width(), view.signed, argument.place)?;
            let value = self.resized(value, target.width, view.signed, argument.place)?;
            self.code.push(Op::Assign(Box::new(target), value), argument.place);
        }
        Ok(())
    }

    /// The variables and statements of a routine that is written out where it is used.
    fn inlined(
        &mut self,
        scope: ScopeId,
        routine: &Routine,
        (is_known, frame): (bool, Option<u32>),
    ) -> Checked<()> {
        let declarations = &routine.declarations;
        if !self.around.is_system {
            // They came with the arguments.
        } else if is_known {
            self.enter_again(scope, declarations)?;
        } else if let Some(frame) = frame {
            let own = self.collected(|this| this.local_variables(scope, declarations, true))?.1;
            self.design.frames[frame as usize].extend(own);
        } else if routine.is_automatic {
            self.local_variables(scope, declarations, true)?;
        } else {
            let is_shared = routine.body.iter().any(Statement::has_loose_fork);
            self.block_variables(scope, declarations, is_shared)?;
        }
        self.routine_statements(scope, routine)
    }
}

/// An argument for a routine.
struct Given<'e> {
    value: &'e Expr,
    /// Whether it is the value in the declaration.
    is_usual: bool,
}

/// Whether a routine gives something back by its arguments.
fn has_results(routine: &Routine) -> bool {
    formal_directions(routine).any(|(direction, _)| direction != Direction::Input)
}

/// The arguments in the order of the declarations, with those that are left out.
fn arranged<'e>(
    routine: &'e Routine,
    word: &Word,
    arguments: &'e [Expr],
) -> Checked<Vec<Given<'e>>> {
    let formals: Vec<&Declared> =
        formal_declarations(routine).map(|(_, declared)| declared).collect();
    let wrong = |place: Place, message: String| -> Box<Problem> {
        Problem::error(code::BAD_ARGUMENTS, place, message).into()
    };
    if arguments.len() > formals.len() {
        return Err(Elaborator::wrong_count(word, formals.len(), arguments.len()));
    }
    let mut values: Vec<Option<&Expr>> = vec![None; formals.len()];
    let mut has_names = false;
    for (at, argument) in arguments.iter().enumerate() {
        let (at, value) = match &argument.kind {
            ExprKind::Argument(None, _) => continue,
            ExprKind::Argument(Some(name), value) => {
                has_names = true;
                let at = formals.iter().position(|formal| formal.name.text == name.text);
                let Some(at) = at else {
                    let message = format!("`{}` has no argument `{}`", word.text, name.text);
                    return Err(wrong(name.place, message));
                };
                (at, value.as_deref())
            }
            _ if has_names => {
                let message = "an argument without a name comes before those with one";
                return Err(wrong(argument.place, message.to_owned()));
            }
            _ => (at, Some(argument)),
        };
        if values[at].is_some() {
            let message = format!("the argument `{}` is given twice", formals[at].name.text);
            return Err(wrong(argument.place, message));
        }
        values[at] = value;
    }
    let pairs = formals.iter().zip(values);
    pairs
        .map(|(formal, value)| match (value, &formal.value) {
            (Some(value), _) => Ok(Given { value, is_usual: false }),
            (None, Some(value)) => Ok(Given { value, is_usual: true }),
            (None, None) => {
                let message = format!("`{}` needs its argument `{}`", word.text, formal.name.text);
                Err(wrong(word.place, message))
            }
        })
        .collect()
}

fn formal_directions(routine: &Routine) -> impl Iterator<Item = (Direction, &Word)> {
    formal_declarations(routine).map(|(direction, declared)| (direction, &declared.name))
}

fn formal_declarations(routine: &Routine) -> impl Iterator<Item = (Direction, &Declared)> {
    routine.declarations.iter().flat_map(|declaration| match declaration {
        Declaration::Signals { direction: Some(direction), names, .. } => {
            names.iter().map(|declared| (*direction, declared)).collect()
        }
        _ => Vec::new(),
    })
}

fn formal_names(routine: &Routine) -> impl Iterator<Item = &Word> {
    formal_directions(routine).map(|(_, word)| word)
}

fn is_formal(declarations: &[Declaration], word: &Word) -> bool {
    declarations.iter().any(|declaration| match declaration {
        Declaration::Signals { direction: Some(_), names, .. } => {
            names.iter().any(|declared| declared.name.text == word.text)
        }
        _ => false,
    })
}
