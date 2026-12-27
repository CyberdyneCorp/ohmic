//! Functions and tasks.
//!
//! A function is written out once and called. A task is written out wherever it is used, because it
//! can wait: each copy belongs to one process.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::declare::{PortType, Shape};
use super::real::Goal;
use super::scope::{Role, ScopeId, Symbol, View};
use super::{Elaborator, Leave, Routine as RoutineKind};
use crate::design::{Code, CodeId, ExprId, Function, FunctionId, Node, Op};
use crate::problem::Checked;
use crate::tree::{Declaration, Direction, Expr, Kind, Routine, Word};

/// What a call needs of the stack, in operators.
const CALL: u32 = 10;

impl Elaborator<'_> {
    /// The function behind a name, which is written out when it is first needed.
    pub(super) fn function(&mut self, scope: ScopeId, word: &Word) -> Checked<FunctionId> {
        let (home, symbol) = self.find_routine(scope, word)?;
        let routine = match symbol {
            Symbol::Function(_, Some(id)) => return Ok(id),
            Symbol::Function(routine, None) => routine,
            _ => return Err(Self::wrong_kind(word.place, &word.text, "a function")),
        };
        let outer_locals = std::mem::take(&mut self.locals);
        let result = self.deeper(word.place, |this| this.write_function(home, &routine));
        self.locals = outer_locals;
        result
    }

    fn write_function(&mut self, home: ScopeId, routine: &Arc<Routine>) -> Checked<FunctionId> {
        let place = routine.name.place;
        let first = self.design.signals.len() as u32;
        let scope = self.inner_scope(home, &routine.name.text, place)?;
        let formals = self.formals(scope, routine)?;
        if formals.iter().any(|(direction, _)| *direction != Direction::Input) || formals.is_empty()
        {
            let message = "a function has at least one input, and nothing but inputs";
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        let (signed, vector) = self.vector_of(scope, &routine.kind)?;
        let kind = if routine.kind.kind == Some(Kind::Real) { Kind::Real } else { Kind::Reg };
        let shape = Shape { kind, signed, vector, arrays: Vec::new() };
        let result = self.shaped(&shape, place)?;
        self.enter(scope, &routine.name, Symbol::Signal(result.clone()))?;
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
        // The body may call the function itself.
        self.scopes[home.0]
            .names
            .insert(routine.name.text.clone(), Symbol::Function(routine.clone(), Some(id)));
        let outer =
            (std::mem::take(&mut self.code), std::mem::take(&mut self.blocks), self.routine);
        self.routine = Some(RoutineKind::Function);
        let written = self.routine_body(scope, routine);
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

    /// Declares the arguments of a routine, in their order.
    fn formals(&mut self, scope: ScopeId, routine: &Routine) -> Checked<Vec<(Direction, View)>> {
        let ports = self.port_types(scope, routine.declarations.iter());
        let mut formals = Vec::new();
        for word in formal_names(routine) {
            let Some(PortType { direction, kind, signed, vector, .. }) =
                ports.get(&word.text).cloned()
            else {
                continue;
            };
            let kind = if matches!(kind, Kind::Net(_)) { Kind::Reg } else { kind };
            let shape = Shape { kind, signed, vector, arrays: Vec::new() };
            let view = self.shaped(&shape, word.place)?;
            self.enter(scope, word, Symbol::Signal(view.clone()))?;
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
        self.blocks.push(Leave { name: routine.name.text.clone(), jumps: Vec::new() });
        let result = routine.body.iter().try_for_each(|statement| self.statement(scope, statement));
        self.leave_block();
        result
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
                Declaration::Genvar(words) => {
                    let place = words.first().map_or(Place::START, |word| word.place);
                    let message = "a `genvar` cannot be declared inside a procedure";
                    return Err(Problem::error(code::NOT_HERE, place, message).into());
                }
            }
        }
        Ok(())
    }

    pub(super) fn call(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        let id = self.function(scope, word)?;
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
        self.deeper(word.place, |this| this.write_task(scope, home, &routine, shared, arguments))
    }

    fn write_task(
        &mut self,
        caller: ScopeId,
        home: ScopeId,
        routine: &Arc<Routine>,
        shared: Option<ScopeId>,
        arguments: &[Expr],
    ) -> Checked<()> {
        let scope = match shared {
            Some(scope) => scope,
            None => {
                let scope = self.inner_scope(home, &routine.name.text, routine.name.place)?;
                self.formals(scope, routine)?;
                self.local_variables(scope, &routine.declarations, routine.is_automatic)?;
                scope
            }
        };
        if !routine.is_automatic {
            let symbol = Symbol::Task(routine.clone(), Some(scope));
            self.scopes[home.0].names.insert(routine.name.text.clone(), symbol);
        }
        let ports: Vec<(Direction, &Word)> = formal_directions(routine).collect();
        let mut results = Vec::new();
        for ((direction, word), argument) in ports.into_iter().zip(arguments) {
            let view = self.view(scope, word)?;
            if direction != Direction::Output {
                let value = self.for_target(caller, argument, self.goal(&view))?;
                let target = Self::whole_target(&view);
                self.code.push(Op::Assign(Box::new(target), value), argument.place);
            }
            if direction != Direction::Input {
                results.push((view, argument));
            }
        }
        let outer = (std::mem::take(&mut self.blocks), self.routine);
        self.routine = Some(RoutineKind::Task);
        let written = self.routine_statements(scope, routine);
        (self.blocks, self.routine) = outer;
        written?;
        for (view, argument) in results {
            let target = self.target(caller, argument, Role::Variable)?;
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
}

fn formal_directions(routine: &Routine) -> impl Iterator<Item = (Direction, &Word)> {
    routine.declarations.iter().flat_map(|declaration| match declaration {
        Declaration::Signals { direction: Some(direction), names, .. } => {
            names.iter().map(|declared| (*direction, &declared.name)).collect()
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
