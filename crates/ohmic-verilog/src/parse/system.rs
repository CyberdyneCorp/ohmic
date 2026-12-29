//! Files, items and statements that only SystemVerilog has, IEEE 1800-2017.

use std::sync::Arc;

use ohmic_veriloga::text::Kind;
use ohmic_veriloga::{Problem, code};

use super::{Parser, USUAL, written};
use crate::problem::Checked;
use crate::tree::{
    Assignment, Binary, Check, Declaration, Direction, Expr, ExprKind, File, Form, Item, Loop,
    Modport, Module, Routine, Special, Statement, StatementKind, Type, Word,
};

/// Operators that change a variable, with what they calculate.
const CHANGES: [(&str, Binary); 12] = [
    ("+=", Binary::Add),
    ("-=", Binary::Subtract),
    ("*=", Binary::Multiply),
    ("/=", Binary::Divide),
    ("%=", Binary::Remainder),
    ("&=", Binary::And),
    ("|=", Binary::Or),
    ("^=", Binary::Xor),
    ("<<=", Binary::ShiftLeft),
    (">>=", Binary::ShiftRight),
    ("<<<=", Binary::ShiftLeft),
    (">>>=", Binary::ShiftRightSigned),
];

/// The words of a test bench, which come in a later version, and of parts that no design has.
const LATER: [&str; 19] = [
    "restrict",
    "expect",
    "covergroup",
    "class",
    "checker",
    "bind",
    "constraint",
    "virtual",
    "randcase",
    "randsequence",
    "wait_order",
    "global",
    "export",
    "extern",
    "let",
    "alias",
    "config",
    "library",
    "randomize",
];

/// Whether an item can stand outside of modules.
const fn is_declaration(item: &Item) -> bool {
    matches!(item, Item::Declaration(_) | Item::Function(_) | Item::Task(_))
}

impl Parser {
    /// Everything in a file of SystemVerilog.
    pub(super) fn system_file(&mut self) -> Checked<File> {
        let mut file = File::default();
        while *self.kind() != Kind::End {
            self.attributes()?;
            let word = match self.kind() {
                Kind::Word(word) => word.to_string(),
                Kind::End => break,
                _ => String::new(),
            };
            match &*word {
                "primitive" => {
                    let primitive = self.primitive()?;
                    file.primitives.push(primitive);
                }
                "module" | "macromodule" | "interface" | "program" => {
                    file.modules.push(self.module()?)
                }
                "package" => file.modules.push(self.package()?),
                _ => {
                    let mut items = Vec::new();
                    self.item(&mut items)?;
                    self.no_templates()?;
                    if !items.iter().all(is_declaration) {
                        self.at -= 1;
                        return Err(
                            self.expected("`module`, `interface`, `package` or a declaration")
                        );
                    }
                    if !items.is_empty() {
                        file.modules.push(self.group("$unit".into(), items, Form::Unit));
                    }
                }
            }
        }
        Ok(file)
    }

    /// Declarations that belong to no module.
    fn group(&self, name: Arc<str>, items: Vec<Item>, form: Form) -> Module {
        let setting = self.setting();
        Module {
            name: Word { text: name, place: self.last_place() },
            ports: Vec::new(),
            faces: Vec::new(),
            items,
            timescale: self.units.unwrap_or(setting.timescale),
            has_implicit_nets: false,
            idle_level: None,
            used: std::collections::HashSet::new(),
            connects: false,
            form,
        }
    }

    fn package(&mut self) -> Checked<Module> {
        self.at += 1;
        self.lifetime();
        let name = self.name()?;
        self.expect(";")?;
        let outer = self.units;
        let mut items = Vec::new();
        while !self.accept_word("endpackage") {
            let (place, first) = (self.place(), items.len());
            self.item(&mut items)?;
            if !items[first..].iter().all(is_declaration) {
                let message = "a package has only declarations, functions and tasks";
                return Err(Problem::error(code::NOT_HERE, place, message).into());
            }
        }
        self.end_label(Some(&name))?;
        self.no_templates()?;
        let mut package = self.group(name.text.clone(), items, Form::Package);
        package.name = name;
        self.units = outer;
        Ok(package)
    }

    /// `automatic` or `static`, if it is here.
    pub(super) fn lifetime(&mut self) -> Option<bool> {
        if self.accept_word("automatic") {
            return Some(true);
        }
        self.accept_word("static").then_some(false)
    }

    /// `: name` behind the end of something, which repeats its name.
    pub(super) fn end_label(&mut self, name: Option<&Word>) -> Checked<()> {
        if !self.is_system || !self.accept(":") {
            return Ok(());
        }
        let place = self.place();
        let text = match self.kind().clone() {
            Kind::Word(text) | Kind::Escaped(text) => text,
            _ => return Err(self.expected("a name")),
        };
        self.at += 1;
        if name.is_none_or(|name| name.text != text) {
            let what = name.map_or("has no name".to_owned(), |name| format!("is `{}`", name.text));
            let message = format!("this ends `{text}`, but what ends here {what}");
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        Ok(())
    }

    /// An item that Verilog does not have. Returns whether there was one.
    pub(super) fn system_item(&mut self, items: &mut Vec<Item>) -> Checked<bool> {
        let is_message = |kind: &Kind| {
            matches!(kind, Kind::System(name)
                if ["$info", "$warning", "$error", "$fatal"].contains(&&**name))
        };
        if is_message(self.kind()) {
            items.push(Item::Special(Special::Message, self.statement()?));
            return Ok(true);
        }
        let has_name = self.is_name() && self.is_sign_ahead(1, ":");
        if self.is_rule(if has_name { 2 } else { 0 }) {
            items.push(self.rule()?);
            return Ok(true);
        }
        let claims = |kind: &Kind| matches!(kind, Kind::Word(word) if ["assert", "assume", "cover"].contains(&&**word));
        if self.is_name() && self.is_sign_ahead(1, ":") && claims(self.ahead(2)) {
            items.push(Item::Special(Special::Combinational, self.statement()?));
            return Ok(true);
        }
        let Kind::Word(word) = self.kind().clone() else { return Ok(false) };
        let special = match &*word {
            "always_comb" => Special::Combinational,
            "always_latch" => Special::Latch,
            "always_ff" => Special::Registers,
            "final" => Special::Final,
            "modport" => {
                items.push(self.modports()?);
                return Ok(true);
            }
            "timeunit" | "timeprecision" => return self.time_unit(&word).map(|()| true),
            "function" => {
                items.push(self.system_function()?);
                return Ok(true);
            }
            "task" => {
                items.push(self.system_task_text()?);
                return Ok(true);
            }
            "property" | "sequence" => {
                let item = self.template()?;
                items.push(item);
                return Ok(true);
            }
            "clocking" | "default" => {
                items.push(self.clocking()?);
                return Ok(true);
            }
            "assert" | "assume" | "cover" => {
                items.push(Item::Special(Special::Combinational, self.statement()?));
                return Ok(true);
            }
            word if LATER.contains(&word) => return self.unsupported(),
            "interface" | "module" | "package" | "program" => {
                let what = format!("a `{word}` inside another part");
                return Err(Problem::unsupported(self.place(), what).into());
            }
            _ => return Ok(false),
        };
        self.at += 1;
        items.push(Item::Special(special, self.statement()?));
        Ok(true)
    }

    /// `timeunit 1ns / 1ps;` or `timeprecision 1ps;`
    fn time_unit(&mut self, word: &str) -> Checked<()> {
        self.at += 1;
        let mut power = || {
            let text = written(self.kind());
            let power =
                super::words::power(&text).ok_or_else(|| self.expected("a time such as `1ns`"))?;
            self.at += 1;
            Ok::<i32, Box<Problem>>(power)
        };
        let first = power()?;
        let second = if self.accept("/") {
            let text = written(self.kind());
            let power =
                super::words::power(&text).ok_or_else(|| self.expected("a time such as `1ps`"))?;
            self.at += 1;
            Some(power)
        } else {
            None
        };
        let mut units = self.units.unwrap_or(USUAL);
        if word == "timeunit" {
            units.unit = first;
            units.precision = second.unwrap_or(units.precision.min(first));
        } else {
            units.precision = first;
        }
        if units.precision > units.unit {
            let message = "the precision of time is not longer than its unit";
            return Err(Problem::error(code::SYNTAX, self.last_place(), message).into());
        }
        self.units = Some(units);
        self.expect(";")
    }

    /// `modport master(output data, input ready), slave(...);`
    fn modports(&mut self) -> Checked<Item> {
        self.at += 1;
        let ports = self.list(|parser| {
            let name = parser.name()?;
            parser.expect("(")?;
            let mut names = Vec::new();
            let mut direction = None;
            loop {
                if parser.is_word("export") {
                    return parser.unsupported();
                }
                if parser.accept_word("clocking") {
                    names.push((None, parser.name()?));
                    if !parser.accept(",") {
                        break;
                    }
                    continue;
                }
                if parser.accept_word("import") {
                    direction = Some(None);
                } else if parser.accept_word("ref") {
                    direction = Some(Some(Direction::Inout));
                } else if let Some(given) = parser.direction() {
                    direction = Some(Some(given));
                }
                if parser.is_sign(".") {
                    let what = "another name for a part of an interface in a `modport`";
                    return Err(Problem::unsupported(parser.place(), what).into());
                }
                if parser.is_word("function") || parser.is_word("task") {
                    let what = "a function or task with its arguments in a `modport`";
                    return Err(Problem::unsupported(parser.place(), what)
                        .with_help("its name is enough, as in `import read`")
                        .into());
                }
                let Some(direction) = direction else {
                    return Err(parser.expected("`input`, `output`, `inout`, `ref` or `import`"));
                };
                names.push((direction, parser.name()?));
                if !parser.accept(",") {
                    break;
                }
            }
            parser.expect(")")?;
            Ok(Modport { name, names })
        })?;
        self.expect(";")?;
        Ok(Item::Modports(ports))
    }

    fn system_function(&mut self) -> Checked<Item> {
        self.at += 1;
        let is_automatic = self.lifetime();
        let is_void = self.accept_word("void");
        // The name can follow at once, and the result then is one bit.
        let has_type = !is_void && !matches!(self.ahead(1), Kind::Sign("(" | ";"));
        let kind = if has_type { self.data_type()? } else { Type::default() };
        let routine = self.system_routine(is_automatic, kind, "endfunction")?;
        Ok(if is_void { Item::Task(routine) } else { Item::Function(routine) })
    }

    fn system_task_text(&mut self) -> Checked<Item> {
        self.at += 1;
        let is_automatic = self.lifetime();
        Ok(Item::Task(self.system_routine(is_automatic, Type::default(), "endtask")?))
    }

    fn system_routine(
        &mut self,
        is_automatic: Option<bool>,
        kind: Type,
        end: &str,
    ) -> Checked<Arc<Routine>> {
        let name = self.name()?;
        if self.is_sign("::") || self.is_sign(".") {
            return Err(
                Problem::unsupported(self.place(), "a function outside of its scope").into()
            );
        }
        let outer = std::mem::take(&mut self.references);
        let mut items = Vec::new();
        if self.accept("(") {
            self.system_ports(&mut items, Direction::Input)?;
        }
        self.expect(";")?;
        let declarations = items.into_iter().filter_map(|item| match item {
            Item::Declaration(declaration) => Some(declaration),
            _ => None,
        });
        let mut declarations: Vec<Declaration> = declarations.collect();
        declarations.extend(self.local_declarations()?);
        let mut body = Vec::new();
        while !self.accept_word(end) {
            body.push(self.statement()?);
        }
        self.end_label(Some(&name))?;
        Ok(Arc::new(Routine {
            name,
            is_automatic: is_automatic.unwrap_or(self.is_automatic),
            is_function: end == "endfunction",
            references: std::mem::replace(&mut self.references, outer),
            kind,
            declarations,
            body,
        }))
    }

    /// A statement that Verilog does not have, or has in another form.
    pub(super) fn system_statement(&mut self) -> Checked<Option<StatementKind>> {
        let word = match self.kind().clone() {
            Kind::Sign("->") => {
                self.at += 1;
                let event = self.path()?;
                self.expect(";")?;
                return Ok(Some(StatementKind::Trigger(event)));
            }
            Kind::Sign("##") => return self.cycle_statement().map(Some),
            Kind::Sign("->>") => return self.unsupported(),
            Kind::Sign("++" | "--") => {
                let change = self.change()?;
                self.expect(";")?;
                return Ok(Some(change));
            }
            // A target, or a pattern of targets.
            Kind::Sign("{" | "'{") => return self.changing_statement().map(Some),
            Kind::Word(word) | Kind::Escaped(word) => word,
            _ => return Ok(None),
        };
        let has_name = self.is_name() && self.is_sign_ahead(1, ":");
        if self.is_rule(if has_name { 2 } else { 0 }) {
            return self.no_rule_here();
        }
        if has_name {
            return self.labelled().map(Some);
        }
        if let Some(kind) = self.claim_kind() {
            return self.claim(kind, None).map(Some);
        }
        Ok(Some(match &*word {
            "unique" | "unique0" | "priority" => {
                self.at += 1;
                let check = match &*word {
                    "unique" => Check::Unique,
                    "unique0" => Check::UniqueOrNone,
                    _ => Check::Priority,
                };
                if !["if", "case", "casez", "casex"].iter().any(|word| self.is_word(word)) {
                    return Err(self.expected("`if` or `case`"));
                }
                StatementKind::Checked(check, Box::new(self.statement()?))
            }
            "for" => self.system_loop()?,
            "do" => {
                self.at += 1;
                let body = Box::new(self.statement()?);
                self.expect_word("while")?;
                self.expect("(")?;
                let condition = self.expression()?;
                self.expect(")")?;
                self.expect(";")?;
                StatementKind::DoWhile(body, condition)
            }
            "foreach" => self.foreach()?,
            "return" => {
                self.at += 1;
                let value = if self.is_sign(";") { None } else { Some(self.expression()?) };
                self.expect(";")?;
                StatementKind::Return(value)
            }
            "break" | "continue" => {
                self.at += 1;
                self.expect(";")?;
                if &*word == "break" { StatementKind::Break } else { StatementKind::Continue }
            }
            "void" => {
                self.at += 1;
                self.expect("'(")?;
                let value = self.expression()?;
                self.expect(")")?;
                self.expect(";")?;
                StatementKind::Discard(value)
            }
            word if LATER.contains(&word) => return self.unsupported(),
            _ if self.is_name() => self.changing_statement()?,
            _ => return Ok(None),
        }))
    }

    /// `name : begin ... end`
    pub(super) fn is_fork_ahead(&self) -> bool {
        matches!(self.ahead(1), Kind::Word(word) if &**word == "fork")
    }

    /// What follows `case (value) inside`.
    pub(super) fn case_inside(&mut self, value: Expr) -> Checked<StatementKind> {
        let mut items = Vec::new();
        let mut has_default = false;
        while !self.accept_word("endcase") {
            let place = self.place();
            let set = if self.accept_word("default") {
                self.accept(":");
                if std::mem::replace(&mut has_default, true) {
                    let message = "a `case` has one `default` at most";
                    return Err(Problem::error(code::SYNTAX, place, message).into());
                }
                Vec::new()
            } else {
                let set = self.list(Self::set_member)?;
                self.expect(":")?;
                set
            };
            items.push((set, self.statement()?));
        }
        Ok(StatementKind::CaseInside(value, items))
    }

    fn labelled(&mut self) -> Checked<StatementKind> {
        let name = self.name()?;
        self.expect(":")?;
        if let Some(kind) = self.claim_kind() {
            return self.claim(kind, Some(name));
        }
        let place = self.place();
        let statement = self.statement()?;
        Ok(match statement.kind {
            StatementKind::Block(None, declarations, statements) => {
                StatementKind::Block(Some(name), declarations, statements)
            }
            StatementKind::Fork(None, declarations, statements, join) => {
                StatementKind::Fork(Some(name), declarations, statements, join)
            }
            StatementKind::Block(..) | StatementKind::Fork(..) => {
                let message = "a block has one name, in front of `begin` or behind it";
                return Err(Problem::error(code::SYNTAX, place, message).into());
            }
            _ => StatementKind::Block(Some(name), Vec::new(), vec![statement]),
        })
    }

    /// An assignment, a change such as `a += 2`, or the call of a task or function.
    fn changing_statement(&mut self) -> Checked<StatementKind> {
        let start = self.at;
        if self.is_name() || matches!(self.kind(), Kind::System(_)) {
            let value = self.nested(Self::named_value)?;
            let end = self.at;
            if self.accept(";") {
                return self.called(value, start, end);
            }
            self.at = start;
        }
        let change = self.change();
        // The others are assignments of Verilog, with `<=`, or with an event or a time.
        let is_other = ["<=", "#", "@"].iter().any(|sign| self.is_sign(sign));
        if !is_other && !self.is_word("repeat") {
            let change = change?;
            self.expect(";")?;
            return Ok(change);
        }
        self.at = start;
        self.assignment_statement()
    }

    /// The call of a task, whose name begins at the token `start`.
    fn called(&mut self, value: Expr, start: usize, end: usize) -> Checked<StatementKind> {
        let name_until = |parser: &Self, at: usize| {
            let text = parser.tokens[start..at].iter().map(|token| match &token.kind {
                Kind::Escaped(text) => text.to_string(),
                kind => written(kind),
            });
            Word { text: text.collect::<String>().into(), place: value.place }
        };
        match &value.kind {
            ExprKind::Call(word, arguments) => {
                Ok(StatementKind::Task(word.clone(), arguments.clone()))
            }
            ExprKind::Method(_, name, _) => {
                let is_name = |at: &usize| self.tokens[*at].place == name.place;
                let at = (start..end).find(is_name).unwrap_or(end - 1);
                let word = name_until(self, at + 1);
                Ok(StatementKind::Method(Box::new(value), word))
            }
            ExprKind::Name(_, choices) if choices.is_empty() => {
                Ok(StatementKind::Task(name_until(self, end), Vec::new()))
            }
            ExprKind::Name(..) | ExprKind::With(..) => {
                let word = name_until(self, end);
                Ok(StatementKind::Method(Box::new(value), word))
            }
            _ => Err(self.expected("`=` or `<=`")),
        }
    }

    /// `a = b`, `a += b`, `a++` or `++a`, without a semicolon.
    fn change(&mut self) -> Checked<StatementKind> {
        let step = |parser: &mut Self| {
            let found = [("++", Binary::Add), ("--", Binary::Subtract)];
            found.into_iter().find(|(sign, _)| parser.accept(sign)).map(|(_, operator)| operator)
        };
        let before = step(self);
        let target = self.target()?;
        let place = target.place;
        let operator = before.or_else(|| step(self));
        let (operator, value) = match operator {
            Some(operator) => {
                let bits = crate::bits::Bits::number(2, 1);
                let one = crate::number::Literal::Vector { bits, signed: true, sized: true };
                (operator, self.node(ExprKind::Number(one), place, 0)?)
            }
            None => {
                let change = CHANGES.iter().find(|(sign, _)| self.is_sign(sign));
                let Some((_, operator)) = change else {
                    self.expect("=")?;
                    let assignment = Assignment { target, value: self.expression()? };
                    return Ok(StatementKind::Assign {
                        assignment,
                        waits: None,
                        is_blocking: true,
                    });
                };
                self.at += 1;
                (*operator, self.expression()?)
            }
        };
        let below = target.height.max(value.height);
        let kind = ExprKind::Binary(operator, Box::new([target.clone(), value]));
        let assignment = Assignment { target, value: self.node(kind, place, below)? };
        Ok(StatementKind::Assign { assignment, waits: None, is_blocking: true })
    }

    /// The step of a generated loop, as an assignment.
    pub(super) fn step(&mut self) -> Checked<Assignment> {
        match self.change()? {
            StatementKind::Assign { assignment, .. } => Ok(assignment),
            _ => Err(self.expected("an assignment")),
        }
    }

    /// Changes with commas in between, up to `end`.
    fn changes(&mut self, end: &str) -> Checked<Vec<Statement>> {
        if self.accept(end) {
            return Ok(Vec::new());
        }
        let list = self.list(|parser| {
            let place = parser.place();
            // A function without a result may stand here, too.
            let kind = parser.change()?;
            Ok(Statement { kind, place: place.to(parser.last_place()) })
        })?;
        self.expect(end)?;
        Ok(list)
    }

    fn system_loop(&mut self) -> Checked<StatementKind> {
        self.at += 1;
        self.expect("(")?;
        let mut declarations = Vec::new();
        let mut first = Vec::new();
        while let Some(mut declaration) = self.system_declaration()? {
            let Declaration::Signals { kind, names, .. } = &mut declaration else {
                return Err(self.expected("the variable of a loop"));
            };
            kind.is_automatic = kind.is_automatic.or(Some(true));
            if let Some(open) = names.iter().find(|declared| declared.value.is_none()) {
                let message =
                    format!("the variable `{}` of this loop needs a value", open.name.text);
                return Err(Problem::error(code::SYNTAX, open.name.place, message).into());
            }
            declarations.push(declaration);
            if !self.accept(",") {
                break;
            }
        }
        if declarations.is_empty() {
            first = self.changes(";")?;
        } else {
            self.expect(";")?;
        }
        let condition = if self.is_sign(";") { None } else { Some(self.expression()?) };
        self.expect(";")?;
        let next = self.changes(")")?;
        let body = self.statement()?;
        Ok(StatementKind::Loop(Box::new(Loop { declarations, first, condition, next, body })))
    }

    /// `foreach (array[i, j]) ...`
    fn foreach(&mut self) -> Checked<StatementKind> {
        self.at += 1;
        self.expect("(")?;
        let start = self.at;
        // The last brackets are not those of the array, but have the names of its indices.
        let mut end = self.at;
        while !matches!(self.ahead(end - start), Kind::Sign(")") | Kind::End) {
            end += 1;
        }
        let names = (start..end).rfind(|at| self.tokens[*at].kind == Kind::Sign("["));
        let Some(names) = names else {
            return Err(self.expected("an array with names for its indices"));
        };
        let open = self.tokens[names].clone();
        self.tokens[names].kind = Kind::Sign(")");
        let array = self.nested(Self::named_value);
        self.tokens[names] = open;
        let array = array?;
        self.expect("[")?;
        let variables = self.list(|parser| {
            let is_empty = parser.is_sign(",") || parser.is_sign("]");
            if is_empty { Ok(None) } else { parser.name().map(Some) }
        })?;
        self.expect("]")?;
        self.expect(")")?;
        Ok(StatementKind::Foreach(array, variables, Box::new(self.statement()?)))
    }
}
