//! Mailboxes, semaphores and processes as objects, IEEE 1800-2017, chapter 15 and 9.7.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::data::Data;
use super::scope::{Role, ScopeId, Symbol};
use super::{Elaborator, Value};
use crate::bits::Bits;
use crate::design::{Effect, ExprId, Fill, Node, Op};
use crate::number::INTEGER;
use crate::objects::{Class, Fetch, Inquiry, Letter, Request};
use crate::pooled::NUMBER_WIDTH;
use crate::problem::Checked;
use crate::tree::{Binary, Expr, ExprKind, Module, Word};

/// The names of `process::state`, in the order of their values.
const STATES: [&str; 5] = ["FINISHED", "RUNNING", "WAITING", "SUSPENDED", "KILLED"];

/// Whether a name is `process::self`.
fn is_self(word: &Word) -> bool {
    &*word.text == "process::self"
}

/// What a class can do, for messages.
const fn methods(class: &Class) -> &'static str {
    match class {
        Class::Mailbox(_) => {
            "a mailbox has `num`, `put`, `get`, `peek`, `try_put`, `try_get` and `try_peek`"
        }
        Class::Semaphore => "a semaphore has `put`, `get` and `try_get`",
        Class::Process => {
            "a process has `status`, `kill`, `await`, `suspend` and `resume`, and `process::self()` \
             gives the present one"
        }
    }
}

impl<'a> Elaborator<'a> {
    /// The names of the package `std`, which every file sees (26.7).
    pub(super) fn standard_package(&mut self, module: &'a Module) {
        let names = STATES.iter().enumerate();
        let states = Arc::new(Data::names(names.map(|(value, name)| (*name, value as u64))));
        let process = self.module_scope(module, "process".to_owned());
        for (value, name) in STATES.into_iter().enumerate() {
            let value = Value::Bits(Bits::number(INTEGER, value as u64), true);
            let own = &mut self.scopes[process.0];
            own.names.insert(name.into(), Symbol::Parameter(value));
            own.kinds.insert(name.into(), states.clone());
        }
        self.scopes[process.0].names.insert("state".into(), Symbol::Type(states));
        let standard = self.module_scope(module, "std".to_owned());
        let classes = [
            ("mailbox", Class::Mailbox(None)),
            ("semaphore", Class::Semaphore),
            ("process", Class::Process),
        ];
        for (name, class) in classes {
            let data = Arc::new(Data::Handle(class));
            self.scopes[standard.0].names.insert(name.into(), Symbol::Type(data));
        }
        self.state.package_scopes.insert("process".into(), process);
        self.state.package_scopes.insert("std".into(), standard);
        self.state.standard = Some(standard);
    }

    /// The type of `process::self()`.
    pub(super) fn kind_of_call(word: &Word) -> Option<Arc<Data>> {
        is_self(word).then(|| Arc::new(Data::Handle(Class::Process)))
    }

    fn inquiry(
        &mut self,
        inquiry: Inquiry,
        (width, signed): (u32, bool),
        place: Place,
    ) -> Checked<ExprId> {
        if self.design.pulse.is_none() {
            let pulse = self.apart(|this| this.signal(1, Fill::Zero, None, place))?;
            self.design.pulse = Some(pulse);
        }
        self.node(Node::Effect(Arc::new(Effect::Inquire(inquiry))), width, signed, place)
    }

    /// `process::self()`, if a call is that.
    pub(super) fn own_process(
        &mut self,
        word: &Word,
        arguments: &[Expr],
    ) -> Checked<Option<ExprId>> {
        if !is_self(word) || !self.around.is_system {
            return Ok(None);
        }
        Self::takes_up_to(word, arguments, 0)?;
        self.inquiry(Inquiry::Own, (NUMBER_WIDTH, false), word.place).map(Some)
    }

    /// The value of an expression as an object of a class.
    pub(super) fn handle(&mut self, scope: ScopeId, expr: &Expr, class: &Class) -> Checked<ExprId> {
        let place = expr.place;
        match &expr.kind {
            ExprKind::Null => {
                return self.constant(Bits::zero(NUMBER_WIDTH), false, place);
            }
            ExprKind::Create(arguments) => return self.created(scope, arguments, class, place),
            _ => {}
        }
        match self.kind_of(scope, expr)?.as_deref() {
            Some(Data::Handle(own)) if own == class => self.raw(scope, expr),
            Some(own) => Err(Self::wrong_type(place, own, &Data::Handle(class.clone()))),
            None => {
                let message = format!("{} or `null` belongs here", class.name());
                Err(Problem::error(code::WRONG_TYPE, place, message).into())
            }
        }
    }

    /// `new(...)`
    fn created(
        &mut self,
        scope: ScopeId,
        arguments: &[Expr],
        class: &Class,
        place: Place,
    ) -> Checked<ExprId> {
        let word = Word { text: "new".into(), place };
        Self::takes_up_to(&word, arguments, 1)?;
        let count = match arguments.first() {
            Some(count) => Some(self.alone(scope, count)?),
            None => None,
        };
        let inquiry = match class {
            Class::Mailbox(_) => Inquiry::NewMailbox(count),
            Class::Semaphore => Inquiry::NewSemaphore(count),
            Class::Process => {
                let message = "`new` makes no process";
                return Err(Problem::error(code::NOT_HERE, place, message)
                    .with_help("`fork` starts one, and `process::self()` gives the present one")
                    .into());
            }
        };
        self.inquiry(inquiry, (NUMBER_WIDTH, false), place)
    }

    /// `a == b` for two objects, or one and `null`.
    pub(super) fn object_comparison(
        &mut self,
        scope: ScopeId,
        operator: Binary,
        operands: &[Expr; 2],
        place: Place,
    ) -> Checked<Option<ExprId>> {
        if !self.around.is_system {
            return Ok(None);
        }
        let mut class = None;
        for operand in operands {
            if let Some(Data::Handle(own)) = self.kind_of(scope, operand)?.as_deref() {
                class = class.or(Some(own.clone()));
            }
        }
        let has_null = operands.iter().any(|operand| matches!(operand.kind, ExprKind::Null));
        let Some(class) = class else {
            if !has_null {
                return Ok(None);
            }
            let message = "only an object can be compared with `null`";
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        };
        let operator = match operator {
            Binary::Equal | Binary::Same => Binary::Equal,
            Binary::NotEqual | Binary::NotSame => Binary::NotEqual,
            _ => {
                let message = "objects are the same or not, and have no order";
                return Err(Problem::error(code::WRONG_TYPE, place, message).into());
            }
        };
        let a = self.handle(scope, &operands[0], &class)?;
        let b = self.handle(scope, &operands[1], &class)?;
        self.binary(operator, a, b, false, place).map(Some)
    }

    fn takes_up_to(name: &Word, arguments: &[Expr], count: usize) -> Checked<()> {
        if arguments.len() <= count {
            return Ok(());
        }
        let message =
            format!("`{}` takes at most {count} arguments, not {}", name.text, arguments.len());
        Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into())
    }

    fn no_object_method(name: &Word, class: &Class) -> Box<Problem> {
        let message = format!("{} has no method `{}`", class.name(), name.text);
        Problem::error(code::UNKNOWN_NAME, name.place, message).with_help(methods(class)).into()
    }

    /// The type of the value of a method, if it has one.
    pub(super) fn method_of_object(&self, class: &Class, name: &str) -> Option<Arc<Data>> {
        match (class, name) {
            (Class::Mailbox(_), "num" | "try_put" | "try_get" | "try_peek")
            | (Class::Semaphore, "try_get") => Some(Arc::new(Data::int())),
            (Class::Process, "status") => {
                let process = self.state.package_scopes.get("process")?;
                self.scope(*process).kinds.get("RUNNING").cloned()
            }
            _ => None,
        }
    }

    /// The value of a method of an object.
    pub(super) fn object_method(
        &mut self,
        scope: ScopeId,
        (base, class): (&Expr, &Class),
        (name, arguments): (&Word, &[Expr]),
    ) -> Checked<ExprId> {
        let whole = (INTEGER, true);
        let inquiry = match (class, &*name.text) {
            (Class::Mailbox(_), "num") => {
                Self::takes_up_to(name, arguments, 0)?;
                Inquiry::Count(self.raw(scope, base)?)
            }
            (Class::Mailbox(own), "try_put") => {
                Inquiry::TryPut(self.letter(scope, (base, own.as_ref()), name, arguments)?)
            }
            (Class::Mailbox(own), "try_get" | "try_peek") => {
                Inquiry::TryGet(self.fetched(scope, (base, own.as_ref()), name, arguments)?)
            }
            (Class::Semaphore, "try_get") => {
                Inquiry::TryTake(self.raw(scope, base)?, self.key_count(scope, name, arguments)?)
            }
            (Class::Process, "status") => {
                Self::takes_up_to(name, arguments, 0)?;
                Inquiry::Status(self.raw(scope, base)?)
            }
            (Class::Mailbox(_), "put" | "get" | "peek")
            | (Class::Semaphore, "put" | "get")
            | (Class::Process, "await" | "kill" | "suspend" | "resume") => {
                let message = format!("`{}` has no value, and is a statement", name.text);
                return Err(Problem::error(code::NOT_HERE, name.place, message).into());
            }
            (Class::Process, "srandom" | "get_randstate" | "set_randstate") => {
                let what = format!("`{}` of a process", name.text);
                return Err(Problem::unsupported(name.place, what)
                    .with_help("`$urandom(seed)` begins the numbers of the whole module again")
                    .into());
            }
            _ => return Err(Self::no_object_method(name, class)),
        };
        self.inquiry(inquiry, whole, name.place)
    }

    /// A method that is a statement. Returns whether it was one.
    pub(super) fn object_statement(
        &mut self,
        scope: ScopeId,
        (base, class): (&Expr, &Class),
        (name, arguments): (&Word, &[Expr]),
    ) -> Checked<bool> {
        let place = name.place;
        let can_wait = matches!(
            (class, &*name.text),
            (Class::Mailbox(_), "put" | "get" | "peek")
                | (Class::Semaphore, "get")
                | (Class::Process, "await" | "suspend")
        );
        if can_wait {
            self.no_function(place, "a statement that waits")?;
        }
        let request = match (class, &*name.text) {
            (Class::Mailbox(own), "put") => {
                Request::Put(self.letter(scope, (base, own.as_ref()), name, arguments)?)
            }
            (Class::Mailbox(own), "get" | "peek") => {
                Request::Get(self.fetched(scope, (base, own.as_ref()), name, arguments)?)
            }
            (Class::Semaphore, "get") => {
                Request::Take(self.raw(scope, base)?, self.key_count(scope, name, arguments)?)
            }
            (Class::Semaphore, "put") => {
                Request::Give(self.raw(scope, base)?, self.key_count(scope, name, arguments)?)
            }
            (Class::Process, command @ ("await" | "kill" | "suspend" | "resume")) => {
                self.no_function(place, "a command for a process")?;
                Self::takes_up_to(name, arguments, 0)?;
                let process = self.raw(scope, base)?;
                match command {
                    "await" => Request::Await(process),
                    "kill" => Request::Kill(process),
                    "suspend" => Request::Suspend(process),
                    _ => Request::Resume(process),
                }
            }
            _ => return Ok(false),
        };
        self.push(Op::Request(Box::new(request)), place)?;
        Ok(true)
    }

    /// The number of keys, which is 1 if nothing says more.
    fn key_count(&mut self, scope: ScopeId, name: &Word, arguments: &[Expr]) -> Checked<ExprId> {
        Self::takes_up_to(name, arguments, 1)?;
        match arguments.first() {
            Some(count) => self.alone(scope, count),
            None => self.constant(Bits::number(INTEGER, 1), true, name.place),
        }
    }

    /// The one argument of a method of a mailbox.
    fn message<'e>(name: &Word, arguments: &'e [Expr]) -> Checked<&'e Expr> {
        let [message] = arguments else {
            let message = format!("`{}` takes one argument, not {}", name.text, arguments.len());
            return Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into());
        };
        Ok(message)
    }

    /// The number of a type of messages.
    fn kind_number(&mut self, data: &Arc<Data>) -> u32 {
        let kinds = &mut self.design.kinds;
        let known = kinds.iter().position(|known| known == data);
        known.unwrap_or_else(|| {
            kinds.push(data.clone());
            kinds.len() - 1
        }) as u32
    }

    fn letter(
        &mut self,
        scope: ScopeId,
        (base, own): (&Expr, Option<&Arc<Data>>),
        name: &Word,
        arguments: &[Expr],
    ) -> Checked<Letter> {
        let message = Self::message(name, arguments)?;
        let data = match own {
            Some(own) => own.clone(),
            None if matches!(message.kind, ExprKind::Text(_)) => Arc::new(Data::Text),
            None => self.type_of(scope, message)?,
        };
        let mailbox = self.raw(scope, base)?;
        let value = self.for_data(scope, message, &data)?;
        Ok(Letter { mailbox, kind: self.kind_number(&data), value })
    }

    fn fetched(
        &mut self,
        scope: ScopeId,
        (base, own): (&Expr, Option<&Arc<Data>>),
        name: &Word,
        arguments: &[Expr],
    ) -> Checked<Fetch> {
        let variable = Self::message(name, arguments)?;
        let data = self.type_of(scope, variable)?;
        if let Some(own) = own.filter(|own| !own.fits(&data)) {
            return Err(Self::wrong_type(variable.place, &data, own));
        }
        let mailbox = self.raw(scope, base)?;
        let target = self.target(scope, variable, Role::Variable)?;
        let stays = name.text.ends_with("peek");
        Ok(Fetch { mailbox, kind: self.kind_number(&data), target, stays })
    }
}
