//! Modules and their items.

use std::sync::Arc;

use ohmic_veriloga::text::Kind as Token;
use ohmic_veriloga::{Problem, code};

use super::words::gate;
use super::{Parser, START};
use crate::problem::Checked;
use crate::tree::{
    Block, Connections, Declaration, Declared, Direction, Expr, ExprKind, Face, Gate, Gates,
    Instance, Item, Kind, Module, Range, Routine, Strengths, Type, Word,
};

impl Parser {
    pub(super) fn module(&mut self) -> Checked<Module> {
        self.attributes()?;
        let connects = self.known.is_some() && self.accept_word("connectmodule");
        if !connects && !self.accept_word("module") && !self.accept_word("macromodule") {
            return match self.kind() {
                Token::Word(word) if matches!(&**word, "config" | "library") => self.unsupported(),
                _ => Err(self.expected("`module`")),
            };
        }
        let setting = self.settings.iter().rev().find(|setting| setting.from < self.at);
        let setting = *setting.unwrap_or(&START);
        let name = self.name()?;
        let mut items = Vec::new();
        if self.accept("#") {
            self.header_parameters(&mut items)?;
        }
        let is_plain = !self.has_faces();
        let (ports, faces) = match self.accept("(") {
            true if is_plain => (self.ports(&mut items)?, Vec::new()),
            true => self.faces()?,
            false => Default::default(),
        };
        self.expect(";")?;
        while !self.accept_word("endmodule") {
            self.item(&mut items)?;
        }
        Ok(Module {
            name,
            ports,
            faces,
            items,
            timescale: setting.timescale,
            has_implicit_nets: setting.has_implicit_nets,
            idle_level: setting.idle_level,
            used: self
                .known
                .as_mut()
                .map(|known| std::mem::take(&mut known.used))
                .unwrap_or_default(),
            connects,
        })
    }

    /// `#(parameter A = 1, B = 2)`
    fn header_parameters(&mut self, items: &mut Vec<Item>) -> Checked<()> {
        self.expect("(")?;
        loop {
            self.expect_word("parameter")?;
            let kind = self.parameter_type()?;
            let mut values = vec![self.parameter()?];
            while self.is_sign(",")
                && !matches!(self.ahead(1), Token::Word(word) if &**word == "parameter")
            {
                self.at += 1;
                values.push(self.parameter()?);
            }
            items.push(Item::Declaration(Declaration::Parameters {
                is_local: false,
                kind,
                values,
            }));
            if !self.accept(",") {
                return self.expect(")");
            }
        }
    }

    /// Whether the list of ports that begins here has expressions, or ports without a name.
    fn has_faces(&self) -> bool {
        let mut ahead = 1;
        while self.is_sign("(") {
            match self.ahead(ahead) {
                Token::Sign("." | "{") => return true,
                Token::Sign(",") if self.is_sign_ahead(ahead + 1, ",") => return true,
                Token::Sign(")" | ";") | Token::End => return false,
                _ => ahead += 1,
            }
        }
        false
    }

    /// Ports as expressions: `.x(a)` has another name outside, `{a, b}` has several signals, and
    /// nothing between two commas connects nothing.
    fn faces(&mut self) -> Checked<(Vec<Word>, Vec<Face>)> {
        let (mut ports, mut faces) = (Vec::new(), Vec::new());
        loop {
            let before = ports.len();
            let name = if self.accept(".") {
                let name = self.name()?.text;
                self.expect("(")?;
                if !self.is_sign(")") {
                    self.face(&mut ports)?;
                }
                self.expect(")")?;
                Some(name)
            } else if self.is_sign(",") || self.is_sign(")") {
                None
            } else {
                let is_single = !self.is_sign("{");
                self.face(&mut ports)?;
                ports.last().filter(|_| is_single).map(|port| port.text.clone())
            };
            let repeated = ports[before..].iter().enumerate().find(|(at, port)| {
                ports[..before + at].iter().any(|other| other.text == port.text)
            });
            if let Some((_, port)) = repeated {
                return Err(Problem::unsupported(port.place, "a signal in two ports").into());
            }
            faces.push(Face { name, count: ports.len() - before });
            if !self.accept(",") {
                self.expect(")")?;
                return Ok((ports, faces));
            }
        }
    }

    fn face(&mut self, ports: &mut Vec<Word>) -> Checked<()> {
        if self.accept("{") {
            ports.extend(self.list(Self::name)?);
            self.expect("}")?;
        } else {
            ports.push(self.name()?);
        }
        if self.is_sign("[") {
            let what = "a part of a signal as a port";
            return Err(Problem::unsupported(self.place(), what).into());
        }
        Ok(())
    }

    /// The ports in either style: names alone, or with their declarations.
    pub(super) fn ports(&mut self, items: &mut Vec<Item>) -> Checked<Vec<Word>> {
        let mut ports = Vec::new();
        if self.accept(")") {
            return Ok(ports);
        }
        let mut last: Option<(Direction, Type)> = None;
        loop {
            self.attributes()?;
            if let Some(direction) = self.direction() {
                let kind = self.signal_type()?;
                last = Some((direction, self.vector(kind)?));
            } else if last.is_none() && self.discipline().is_some() {
                let message = "a port in this list needs a direction, such as `inout`";
                return Err(Problem::error(code::SYNTAX, self.place(), message).into());
            }
            let name = self.name()?;
            ports.push(name.clone());
            if let Some((direction, kind)) = &last {
                let value = if self.accept("=") { Some(self.expression()?) } else { None };
                items.push(Item::Declaration(Declaration::Signals {
                    direction: Some(*direction),
                    kind: kind.clone(),
                    names: vec![Declared { name, array: Vec::new(), value }],
                    strengths: Strengths::STRONG,
                    delays: Vec::new(),
                }));
            } else if self.is_sign("[") {
                return Err(
                    Problem::unsupported(self.place(), "a part of a signal as a port").into()
                );
            }
            if !self.accept(",") {
                self.expect(")")?;
                return Ok(ports);
            }
        }
    }

    /// Reads one item. A stray `;` is none.
    fn item(&mut self, items: &mut Vec<Item>) -> Checked<()> {
        self.attributes()?;
        if self.accept(";") {
            return Ok(());
        }
        if self.mixed_item(items)? || self.net_type()? {
            return Ok(());
        }
        if let Some(declaration) = self.declaration()? {
            self.expect(";")?;
            items.push(Item::Declaration(declaration));
            return Ok(());
        }
        let word = match self.kind() {
            Token::Word(word) => word.clone(),
            Token::Escaped(_) => return self.instances(items),
            _ => return Err(self.expected("a part of a module, or `endmodule`")),
        };
        if let Some(gate) = gate(&word) {
            self.at += 1;
            let gates = self.in_code(|parser| parser.gates(gate))?;
            items.push(gates);
            return Ok(());
        }
        if matches!(&*word, "assign" | "always" | "initial" | "function" | "task") {
            return self.in_code(|parser| parser.digital_item(&word, items));
        }
        self.digital_item(&word, items)
    }

    /// Reads digital code, whose nets are digital.
    fn in_code<T>(&mut self, read: impl FnOnce(&mut Self) -> Checked<T>) -> Checked<T> {
        self.known.iter_mut().for_each(|known| known.is_in_code = true);
        let result = read(self);
        self.known.iter_mut().for_each(|known| known.is_in_code = false);
        result
    }

    fn digital_item(&mut self, word: &str, items: &mut Vec<Item>) -> Checked<()> {
        match word {
            "assign" => items.push(self.continuous()?),
            "always" => {
                self.at += 1;
                items.push(Item::Always(self.statement()?));
            }
            "initial" => {
                self.at += 1;
                items.push(Item::Initial(self.statement()?));
            }
            "function" => items.push(self.function()?),
            "task" => items.push(self.task()?),
            "generate" => {
                self.at += 1;
                while !self.accept_word("endgenerate") {
                    self.nested(|parser| parser.item(items))?;
                }
            }
            "for" | "if" | "case" => items.push(self.nested(|parser| parser.generated(word))?),
            "begin" => items.push(Item::Block(self.generate_block()?)),
            "defparam" => {
                self.at += 1;
                let values = self.list(|parser| {
                    let name = parser.path()?;
                    parser.expect("=")?;
                    Ok((name, parser.typical()?))
                })?;
                self.expect(";")?;
                items.push(Item::Overrides(values));
            }
            "specify" => self.specify()?,
            "alias" => return self.unsupported(),
            _ if self.is_name() => return self.instances(items),
            _ => return self.unsupported(),
        }
        Ok(())
    }

    fn continuous(&mut self) -> Checked<Item> {
        self.at += 1;
        let strengths = self.strengths()?.unwrap_or(Strengths::STRONG);
        let delays = self.delays()?;
        let assignments = self.list(Self::assignment)?;
        self.expect(";")?;
        Ok(Item::Assign { strengths, delays, assignments })
    }

    fn gates(&mut self, gate: Gate) -> Checked<Item> {
        let place = self.place();
        let strengths = self.strengths()?;
        let usual = match gate {
            Gate::Pull(_) => Strengths::PULL,
            Gate::Switch(..) | Gate::Tie(..) if strengths.is_some() => {
                let message = "a switch passes the strength of its input, and has none itself";
                return Err(Problem::error(code::SYNTAX, place, message).into());
            }
            _ => Strengths::STRONG,
        };
        let delays = self.delays()?;
        let instances = self.list(|parser| {
            let place = parser.place();
            let mut range = None;
            if parser.is_name() {
                parser.name()?;
                range = parser.array_range()?;
            }
            parser.expect("(")?;
            let ends = parser.list(Self::expression)?;
            parser.expect(")")?;
            Ok(Gates { place, range, ends })
        })?;
        self.expect(";")?;
        Ok(Item::Gates { gate, strengths: strengths.unwrap_or(usual), delays, instances })
    }

    /// The range of an array of instances, if it is there.
    fn array_range(&mut self) -> Checked<Option<Range>> {
        if self.is_sign("[") { self.range().map(Some) } else { Ok(None) }
    }

    /// Delays and checks of times. They change nothing here, which a warning says.
    fn specify(&mut self) -> Checked<()> {
        let place = self.place();
        self.at += 1;
        let mut checks = std::collections::BTreeSet::new();
        let mut has_paths = false;
        while !self.accept_word("endspecify") {
            match self.kind() {
                Token::End => return Err(self.expected("`endspecify`")),
                Token::System(name) => {
                    checks.insert(name.clone());
                }
                Token::Sign("=>" | "*>") => has_paths = true,
                Token::Sign("=" | "*") if self.is_sign_ahead(1, ">") => has_paths = true,
                _ => {}
            }
            self.at += 1;
        }
        let mut found: Vec<String> = checks.iter().map(|name| format!("`{name}`")).collect();
        if has_paths {
            found.insert(0, "delays of paths".to_owned());
        }
        if !found.is_empty() {
            let message = format!("`specify` has no effect: {}", found.join(", "));
            self.warnings.push(Problem::warning(code::NO_EFFECT, place, message));
        }
        Ok(())
    }

    fn instances(&mut self, items: &mut Vec<Item>) -> Checked<()> {
        let module = self.name()?;
        let strengths = self.strengths()?;
        let parameters = if !self.accept("#") {
            Connections::Ordered(Vec::new())
        } else if self.accept("(") {
            self.connections()?
        } else {
            Connections::Ordered(vec![Some(self.simple_value()?)])
        };
        let instances = self.list(|parser| {
            let name = if parser.is_sign("(") {
                Word { text: "".into(), place: parser.place() }
            } else {
                parser.name()?
            };
            let range = parser.array_range()?;
            parser.expect("(")?;
            Ok(Instance { name, range, connections: parser.connections()? })
        })?;
        self.expect(";")?;
        items.push(Item::Instances { module, strengths, parameters, instances });
        Ok(())
    }

    /// `a, b` or `.x(a), .y(b)`, up to the closing parenthesis.
    pub(super) fn connections(&mut self) -> Checked<Connections> {
        if self.accept(")") {
            return Ok(Connections::Ordered(Vec::new()));
        }
        self.attributes()?;
        if self.is_sign(".") {
            let named = self.list(|parser| {
                parser.attributes()?;
                parser.expect(".")?;
                let name = parser.name()?;
                parser.expect("(")?;
                let value = if parser.is_sign(")") { None } else { Some(parser.expression()?) };
                parser.expect(")")?;
                Ok((name, value))
            })?;
            self.expect(")")?;
            return Ok(Connections::Named(named));
        }
        let ordered = self.list(|parser| {
            let is_empty = parser.is_sign(",") || parser.is_sign(")");
            if is_empty { Ok(None) } else { parser.expression().map(Some) }
        })?;
        self.expect(")")?;
        Ok(Connections::Ordered(ordered))
    }

    fn function(&mut self) -> Checked<Item> {
        self.at += 1;
        let is_automatic = self.accept_word("automatic");
        let kind = self.parameter_type()?;
        let routine = self.routine(is_automatic, kind, "endfunction")?;
        Ok(Item::Function(Arc::new(routine)))
    }

    fn task(&mut self) -> Checked<Item> {
        self.at += 1;
        let is_automatic = self.accept_word("automatic");
        let kind = Type { kind: Some(Kind::Reg), signed: false, range: None, discipline: None };
        Ok(Item::Task(Arc::new(self.routine(is_automatic, kind, "endtask")?)))
    }

    fn routine(&mut self, is_automatic: bool, kind: Type, end: &str) -> Checked<Routine> {
        let name = self.name()?;
        let mut items = Vec::new();
        if self.accept("(") {
            self.ports(&mut items)?;
        }
        self.expect(";")?;
        let mut declarations: Vec<Declaration> = items
            .into_iter()
            .filter_map(|item| match item {
                Item::Declaration(declaration) => Some(declaration),
                _ => None,
            })
            .collect();
        declarations.extend(self.local_declarations()?);
        let mut body = Vec::new();
        while !self.accept_word(end) {
            body.push(self.statement()?);
        }
        Ok(Routine { name, is_automatic, kind, declarations, body })
    }

    /// `for`, `if` and `case` outside of procedures.
    fn generated(&mut self, word: &str) -> Checked<Item> {
        self.at += 1;
        self.expect("(")?;
        if word == "for" {
            let first = self.assignment()?;
            let ExprKind::Name(variable, _) = first.target.kind else {
                let message = "the variable of a generated loop is a `genvar`";
                return Err(Problem::error(code::SYNTAX, first.target.place, message).into());
            };
            self.expect(";")?;
            let condition = self.expression()?;
            self.expect(";")?;
            let next = self.assignment()?;
            self.expect(")")?;
            let body = self.generate_block()?;
            return Ok(Item::For { variable, first: first.value, condition, next, body });
        }
        let value: Expr = self.expression()?;
        self.expect(")")?;
        if word == "if" {
            let yes = self.generate_block()?;
            let no =
                if self.accept_word("else") { self.generate_block()? } else { Block::default() };
            return Ok(Item::If { condition: value, yes, no });
        }
        let mut items = Vec::new();
        let mut has_default = false;
        while !self.accept_word("endcase") {
            let labels = self.labels(&mut has_default)?;
            items.push((labels, self.generate_block()?));
        }
        Ok(Item::Case { value, items })
    }

    /// `begin : name ... end`, or one item alone.
    fn generate_block(&mut self) -> Checked<Block> {
        let mut block = Block::default();
        if !self.accept_word("begin") {
            self.nested(|parser| parser.item(&mut block.items))?;
            return Ok(block);
        }
        if self.accept(":") {
            block.name = Some(self.name()?);
        }
        while !self.accept_word("end") {
            self.nested(|parser| parser.item(&mut block.items))?;
        }
        Ok(block)
    }
}
