//! Procedural statements.

use ohmic_veriloga::text::Kind;
use ohmic_veriloga::{Problem, code};

use super::Parser;
use crate::problem::Checked;
use crate::tree::{
    Assignment, CaseItem, CaseKind, Declaration, Edge, EventTerm, Expr, ExprKind, Join, Statement,
    StatementKind, Timing, Word,
};

impl Parser {
    pub(super) fn statement(&mut self) -> Checked<Statement> {
        self.nested(|parser| {
            parser.attributes()?;
            let place = parser.place();
            let kind = parser.statement_kind()?;
            Ok(Statement { kind, place: place.to(parser.last_place()) })
        })
    }

    fn boxed(&mut self) -> Checked<Box<Statement>> {
        self.statement().map(Box::new)
    }

    fn statement_kind(&mut self) -> Checked<StatementKind> {
        if self.is_system
            && let Some(statement) = self.system_statement()?
        {
            return Ok(statement);
        }
        match self.kind().clone() {
            Kind::Sign(";") => {
                self.at += 1;
                Ok(StatementKind::Empty)
            }
            Kind::Sign("#" | "@") => {
                let timing = self.timing()?;
                Ok(StatementKind::Timed(timing, self.boxed()?))
            }
            Kind::Sign("-") if self.is_sign_ahead(1, ">") => {
                self.at += 2;
                let event = self.path()?;
                if self.is_sign("[") {
                    return Err(Problem::unsupported(self.place(), "an array of events").into());
                }
                self.expect(";")?;
                Ok(StatementKind::Trigger(event))
            }
            Kind::Sign("{") => self.assignment_statement(),
            Kind::System(text) => {
                let word = Word { text, place: self.place() };
                self.at += 1;
                self.system_task(word)
            }
            Kind::Word(word) => match &*word {
                "begin" => self.block("end"),
                "fork" => self.block("join"),
                "if" => self.condition(),
                "case" => self.case(CaseKind::Exact),
                "casez" => self.case(CaseKind::Open),
                "casex" => self.case(CaseKind::Unknown),
                "wait" | "disable" if self.is_system && self.is_fork_ahead() => {
                    self.at += 2;
                    self.expect(";")?;
                    Ok(match &*word {
                        "wait" => StatementKind::WaitFork,
                        _ => StatementKind::DisableFork,
                    })
                }
                "for" | "while" | "repeat" | "forever" | "wait" => self.repetition(&word),
                "disable" => {
                    self.at += 1;
                    let name = self.path()?;
                    self.expect(";")?;
                    Ok(StatementKind::Disable(name))
                }
                "force" | "assign" => {
                    self.at += 1;
                    let assignment = self.assignment()?;
                    self.expect(";")?;
                    Ok(StatementKind::Hold { assignment, is_force: &*word == "force" })
                }
                "release" | "deassign" => {
                    self.at += 1;
                    let target = self.target()?;
                    self.expect(";")?;
                    Ok(StatementKind::Release { target, is_force: &*word == "release" })
                }
                _ => self.name_statement(),
            },
            Kind::Escaped(_) => self.name_statement(),
            _ => Err(self.expected("a statement")),
        }
    }

    /// A statement that begins with a name: an assignment or a task.
    fn name_statement(&mut self) -> Checked<StatementKind> {
        let start = self.at;
        let name = self.path()?;
        if !self.is_sign("(") && !self.is_sign(";") {
            self.at = start;
            return self.assignment_statement();
        }
        let mut arguments = Vec::new();
        if self.accept("(") {
            if !self.is_sign(")") {
                arguments = self.list(Self::expression)?;
            }
            self.expect(")")?;
        }
        self.expect(";")?;
        Ok(StatementKind::Task(name, arguments))
    }

    fn system_task(&mut self, name: Word) -> Checked<StatementKind> {
        let mut arguments = Vec::new();
        if self.accept("(") {
            arguments = self.list(|parser| {
                let is_empty = parser.is_sign(",") || parser.is_sign(")");
                if is_empty { Ok(None) } else { parser.expression().map(Some) }
            })?;
            self.expect(")")?;
        }
        self.expect(";")?;
        if matches!(arguments[..], [None]) {
            arguments.clear();
        }
        Ok(StatementKind::System(name, arguments))
    }

    pub(super) fn assignment_statement(&mut self) -> Checked<StatementKind> {
        let target = self.target()?;
        let is_blocking = self.accept("=");
        if !is_blocking && !self.accept("<=") {
            return Err(self.expected("`=` or `<=`"));
        }
        let waits = if self.is_sign("#") || self.is_sign("@") {
            Some(self.timing()?)
        } else if self.is_sign("##") {
            Some(self.cycles()?)
        } else if self.is_word("repeat") {
            self.at += 1;
            self.expect("(")?;
            let count = self.expression()?;
            self.expect(")")?;
            if !self.is_sign("@") {
                return Err(self.expected("`@`"));
            }
            Some(Timing::Repeat(Box::new(count), Box::new(self.timing()?)))
        } else {
            None
        };
        let value = self.expression()?;
        self.expect(";")?;
        let assignment = Assignment { target, value };
        Ok(StatementKind::Assign { assignment, waits, is_blocking })
    }

    /// `a = b` without a semicolon.
    pub(super) fn assignment(&mut self) -> Checked<Assignment> {
        let target = self.target()?;
        self.expect("=")?;
        let value = self.expression()?;
        Ok(Assignment { target, value })
    }

    /// `begin ... end` or `fork ... join`
    fn block(&mut self, end: &str) -> Checked<StatementKind> {
        self.at += 1;
        let name = if self.accept(":") { Some(self.name()?) } else { None };
        let declarations = self.local_declarations()?;
        if name.is_none() && !declarations.is_empty() && !self.is_system {
            let message = "a block with declarations needs a name, as in `begin : name`";
            return Err(Problem::error(code::SYNTAX, self.place(), message).into());
        }
        let mut statements = Vec::new();
        let mut join = Join::All;
        while !self.accept_word(end) {
            // SystemVerilog ends a `fork` in other ways, too.
            if self.is_word("join_any") || self.is_word("join_none") {
                if !self.is_system || end != "join" {
                    return self.unsupported();
                }
                join = if self.is_word("join_any") { Join::Any } else { Join::None };
                self.at += 1;
                break;
            }
            statements.push(self.statement()?);
        }
        self.end_label(name.as_ref())?;
        Ok(match end {
            "end" => StatementKind::Block(name, declarations, statements),
            _ => StatementKind::Fork(name, declarations, statements, join),
        })
    }

    /// The declarations at the start of a block, function or task.
    pub(super) fn local_declarations(&mut self) -> Checked<Vec<Declaration>> {
        let mut declarations = Vec::new();
        loop {
            self.attributes()?;
            let Some(declaration) = self.declaration()? else { return Ok(declarations) };
            declarations.push(declaration);
            self.expect(";")?;
        }
    }

    fn condition(&mut self) -> Checked<StatementKind> {
        self.expect_word("if")?;
        self.expect("(")?;
        let condition = self.expression()?;
        self.expect(")")?;
        let yes = self.boxed()?;
        let no = if self.accept_word("else") { Some(self.boxed()?) } else { None };
        Ok(StatementKind::If(condition, yes, no))
    }

    fn case(&mut self, kind: CaseKind) -> Checked<StatementKind> {
        self.at += 1;
        self.expect("(")?;
        let subject = self.expression()?;
        self.expect(")")?;
        if self.is_system && kind == CaseKind::Exact && self.accept_word("inside") {
            return self.case_inside(subject);
        }
        let mut items = Vec::new();
        let mut has_default = false;
        while !self.accept_word("endcase") {
            let labels = self.labels(&mut has_default)?;
            items.push(CaseItem { labels, body: self.statement()? });
        }
        Ok(StatementKind::Case(kind, subject, items))
    }

    fn repetition(&mut self, word: &str) -> Checked<StatementKind> {
        self.at += 1;
        if word == "forever" {
            return Ok(StatementKind::Forever(self.boxed()?));
        }
        self.expect("(")?;
        if word == "for" {
            let first = self.assignment()?;
            self.expect(";")?;
            let condition = self.expression()?;
            self.expect(";")?;
            let next = self.assignment()?;
            self.expect(")")?;
            return Ok(StatementKind::For { first, condition, next, body: self.boxed()? });
        }
        let value = self.expression()?;
        self.expect(")")?;
        let body = self.boxed()?;
        Ok(match word {
            "while" => StatementKind::While(value, body),
            "repeat" => StatementKind::Repeat(value, body),
            _ => StatementKind::Wait(value, body),
        })
    }

    /// `#delay`, `@name`, `@(events)` or `@*`.
    pub(super) fn timing(&mut self) -> Checked<Timing> {
        if self.is_sign("#") {
            return self.delay().map(Timing::Delay);
        }
        self.expect("@")?;
        if self.accept("*") {
            return Ok(Timing::Reads);
        }
        // `(*)` begins like an attribute.
        if self.is_sign("(*") && self.is_sign_ahead(1, ")") {
            self.at += 2;
            return Ok(Timing::Reads);
        }
        if self.is_sign("(") && self.is_sign_ahead(1, "*") && self.is_sign_ahead(2, ")")
            || self.is_sign("(") && self.is_sign_ahead(1, "*)")
        {
            self.at += if self.is_sign_ahead(1, "*)") { 2 } else { 3 };
            return Ok(Timing::Reads);
        }
        if !self.accept("(") {
            let name = self.path()?;
            self.note_use(&name);
            let (kind, place) = (ExprKind::Name(name.clone(), Vec::new()), name.place);
            let value = Expr { kind, place, height: 1 };
            return Ok(Timing::Events(vec![EventTerm { edge: Edge::Any, value, condition: None }]));
        }
        let mut terms = Vec::new();
        loop {
            let place = self.place();
            if self.is_system && self.accept_word("edge") {
                // Both edges, 9.4.2 of IEEE 1800.
                let term = self.event_term()?;
                if term.edge != Edge::Any {
                    return Err(Problem::error(code::SYNTAX, place, "one edge is enough").into());
                }
                terms.push(EventTerm { edge: Edge::Rising, ..term.clone() });
                terms.push(EventTerm { edge: Edge::Falling, ..term });
            } else {
                terms.push(self.event_term()?);
            }
            if !self.accept(",") && !self.accept_word("or") {
                break;
            }
        }
        self.expect(")")?;
        Ok(Timing::Events(terms))
    }

    pub(super) fn event_term(&mut self) -> Checked<EventTerm> {
        if let Some(value) = self.analog_event()? {
            return Ok(EventTerm { edge: Edge::Any, value, condition: None });
        }
        let edge = if self.accept_word("posedge") {
            Edge::Rising
        } else if self.accept_word("negedge") {
            Edge::Falling
        } else {
            Edge::Any
        };
        let value = self.expression()?;
        let has_condition = self.is_system && self.accept_word("iff");
        let condition = if has_condition { Some(self.expression()?) } else { None };
        Ok(EventTerm { edge, value, condition })
    }

    /// One delay: a number, a name, or an expression in parentheses.
    pub(super) fn delay(&mut self) -> Checked<Expr> {
        self.expect("#")?;
        self.delay_value()
    }

    fn delay_value(&mut self) -> Checked<Expr> {
        if self.accept("(") {
            let value = self.typical()?;
            self.expect(")")?;
            return Ok(value);
        }
        if matches!(self.kind(), Kind::Number(_)) || self.is_name() {
            return self.simple_value();
        }
        Err(self.expected("a delay"))
    }

    /// Up to three delays, for a rising, a falling edge and the end of driving.
    pub(super) fn delays(&mut self) -> Checked<Vec<Expr>> {
        if !self.accept("#") {
            return Ok(Vec::new());
        }
        if !self.accept("(") {
            return self.delay_value().map(|delay| vec![delay]);
        }
        let delays = self.list(Self::typical)?;
        self.expect(")")?;
        if delays.len() > 3 {
            let message = "there are up to three delays: rise, fall and turn-off";
            return Err(Problem::error(code::SYNTAX, delays[3].place, message).into());
        }
        Ok(delays)
    }
}
