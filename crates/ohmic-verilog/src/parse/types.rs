//! Types, declarations and ports of SystemVerilog, IEEE 1800-2017, chapters 6, 7 and 23.

use std::sync::Arc;

use ohmic_veriloga::text::Kind as Token;
use ohmic_veriloga::{Problem, code};

use super::Parser;
use super::words::net;
use crate::number::Literal;
use crate::problem::Checked;
use crate::tree::{
    Declaration, Declared, Direction, Enum, EnumMember, Expr, ExprKind, Item, Kind, NetKind,
    Preset, Range, RangeForm, Record, Shape, Strengths, Type, Word,
};

/// Words that begin a type, beside names.
const TYPES: [&str; 19] = [
    "logic",
    "reg",
    "bit",
    "byte",
    "shortint",
    "int",
    "longint",
    "integer",
    "time",
    "real",
    "realtime",
    "shortreal",
    "string",
    "chandle",
    "event",
    "struct",
    "union",
    "enum",
    "type",
];

/// Words that can stand in front of the type of a variable.
const MODIFIERS: [&str; 4] = ["var", "const", "static", "automatic"];

/// What stands in front of the name of a port.
#[derive(Clone)]
struct PortKind {
    direction: Direction,
    is_reference: bool,
    kind: Type,
}

impl Parser {
    /// Whether a type with a word of its own comes next.
    pub(super) fn is_type_word(&self) -> bool {
        matches!(self.kind(), Token::Word(word) if TYPES.contains(&&**word))
    }

    /// How many tokens a name has that may lie in a package, as `p::x`.
    pub(super) fn scoped_length(&self, at: usize) -> Option<usize> {
        let is_name = |ahead: &Token| match ahead {
            Token::Escaped(_) => true,
            Token::Word(word) => !self.is_reserved(word),
            Token::System(word) => &**word == "$unit",
            _ => false,
        };
        if !is_name(self.ahead(at)) {
            return None;
        }
        let is_scoped = self.is_sign_ahead(at + 1, "::") && is_name(self.ahead(at + 2));
        Some(if is_scoped { 3 } else { 1 })
    }

    /// The place behind all brackets that begin `at` tokens from here.
    fn behind_brackets(&self, mut at: usize) -> usize {
        let mut depth = 0_usize;
        loop {
            match self.ahead(at) {
                Token::Sign("[") => depth += 1,
                Token::Sign("]") => depth = depth.saturating_sub(1),
                Token::End => return at,
                _ if depth == 0 => return at,
                _ => {}
            }
            at += 1;
        }
    }

    /// Whether the name of a type comes next, with the name of something that has it.
    fn is_named_type(&self) -> bool {
        let Some(length) = self.scoped_length(0) else { return false };
        let at = self.behind_brackets(length);
        self.scoped_length(at) == Some(1)
    }

    /// Reads a name that may lie in a package. Its text then has the name of the package too.
    pub(super) fn scoped_name(&mut self) -> Checked<Word> {
        if self.scoped_length(0) != Some(3) {
            return self.name();
        }
        let place = self.place();
        let words: Vec<String> = [0, 2]
            .into_iter()
            .filter_map(|at| match self.ahead(at) {
                Token::Word(text) | Token::Escaped(text) | Token::System(text) => {
                    Some(text.to_string())
                }
                _ => None,
            })
            .collect();
        self.at += 3;
        Ok(Word { text: words.join("::").into(), place: place.to(self.last_place()) })
    }

    /// Whether `mailbox #(type)` comes next, and not an instance of a module with that name.
    fn is_mailbox(&self) -> bool {
        let is = |at: usize, word: &str| matches!(self.ahead(at), Token::Word(found) if &**found == word);
        let start = if is(0, "std") && self.is_sign_ahead(1, "::") { 2 } else { 0 };
        if !is(start, "mailbox") || !self.is_sign_ahead(start + 1, "#") {
            return false;
        }
        let (mut at, mut depth) = (start + 2, 0_usize);
        loop {
            match self.ahead(at) {
                Token::Sign("(" | "'(") => depth += 1,
                Token::Sign(")") => depth = depth.saturating_sub(1),
                Token::End => return false,
                _ => {}
            }
            at += 1;
            if depth == 0 {
                break;
            }
        }
        // An instance has its connections behind its name.
        !self.is_sign_ahead(at + 1, "(")
    }

    /// Whether a declaration of a variable or net begins here, and not an instance of a module.
    fn is_declaration(&self) -> bool {
        let is_word =
            |words: &[&str]| matches!(self.kind(), Token::Word(word) if words.contains(&&**word));
        if self.is_type_word() || is_word(&MODIFIERS) || self.is_mailbox() {
            return true;
        }
        if !self.is_named_type() {
            return false;
        }
        let name = self.behind_brackets(self.scoped_length(0).unwrap_or(1));
        !self.is_sign_ahead(self.behind_brackets(name + 1), "(")
    }

    /// A type: a word or name with its sign and packed ranges. Without one it is that of plain bits
    /// with the ranges that are there.
    pub(super) fn data_type(&mut self) -> Checked<Type> {
        if let Some(kind) = self.whole_type()? {
            return Ok(kind);
        }
        let mut kind = Type::default();
        let shape = if self.accept_word("logic") || self.accept_word("reg") {
            kind.kind = Some(Kind::Reg);
            None
        } else if self.is_word("struct") || self.is_word("union") {
            let (shape, signed) = self.record()?;
            kind.signed = signed;
            Some(shape)
        } else if self.is_word("enum") {
            Some(self.enumeration()?)
        } else if self.accept_word("type") {
            self.expect("(")?;
            let value = self.expression()?;
            self.expect(")")?;
            Some(Shape::Of(Arc::new(value)))
        } else if self.is_mailbox() {
            self.at += if self.is_sign_ahead(1, "::") { 5 } else { 3 };
            let kind = self.nested(Self::data_type)?;
            if kind.kind.is_none() {
                return Err(self.expected("the type of the messages"));
            }
            self.expect(")")?;
            Some(Shape::Mailbox(Arc::new(kind)))
        } else if self.accept_word("string") {
            Some(Shape::Text)
        } else if let Some(width) = self.two_states() {
            kind.signed = width.is_some();
            Some(Shape::Bits { width, is_two_state: true })
        } else if self.scoped_length(0).is_some() {
            Some(Shape::Named(self.scoped_name()?))
        } else {
            None
        };
        if self.accept_word("signed") {
            kind.signed = true;
        } else if self.accept_word("unsigned") {
            kind.signed = false;
        }
        let ranges = self.packed_ranges()?;
        let is_fixed = matches!(
            shape,
            Some(Shape::Text | Shape::Mailbox(_) | Shape::Bits { width: Some(_), .. })
        );
        if is_fixed && let Some(range) = ranges.first() {
            let message = "this type has its own width, and takes no range in front of the name";
            return Err(Problem::error(code::SYNTAX, range.left.place, message).into());
        }
        if shape.is_none() && ranges.len() <= 1 {
            kind.range = ranges.into_iter().next();
        } else {
            let plain = Shape::Bits { width: None, is_two_state: false };
            kind.shape = Some((shape.unwrap_or(plain), ranges));
            kind.kind = Some(Kind::Reg);
        }
        Ok(kind)
    }

    /// A type that takes no ranges.
    fn whole_type(&mut self) -> Checked<Option<Type>> {
        let Token::Word(word) = self.kind().clone() else { return Ok(None) };
        let (kind, width) = match &*word {
            "integer" => (Kind::Integer, 32),
            "time" => (Kind::Time, 64),
            "event" => (Kind::Event, 0),
            "real" | "realtime" => (Kind::Real, 0),
            "shortreal" | "chandle" => return self.unsupported(),
            _ => return Ok(None),
        };
        self.at += 1;
        let has_sign = self.is_word("signed") || self.is_word("unsigned");
        if width == 0 || !has_sign {
            return Ok(Some(Type::of(kind)));
        }
        let signed = self.is_word("signed");
        self.at += 1;
        let shape = Shape::Bits { width: Some(width), is_two_state: false };
        Ok(Some(Type { signed, shape: Some((shape, Vec::new())), ..Type::of(Kind::Reg) }))
    }

    /// The width of a type with two states, if one is here. That of `bit` follows in its ranges.
    fn two_states(&mut self) -> Option<Option<u32>> {
        let Token::Word(word) = self.kind() else { return None };
        let width = match &**word {
            "bit" => None,
            "byte" => Some(8),
            "shortint" => Some(16),
            "int" => Some(32),
            "longint" => Some(64),
            _ => return None,
        };
        self.at += 1;
        Some(width)
    }

    fn packed_ranges(&mut self) -> Checked<Vec<Range>> {
        let mut ranges = Vec::new();
        while self.is_sign("[") {
            ranges.push(self.range()?);
        }
        Ok(ranges)
    }

    /// `struct packed signed { ... }`
    fn record(&mut self) -> Checked<(Shape, bool)> {
        let place = self.place();
        let is_union = self.accept_word("union");
        self.at += usize::from(!is_union);
        if self.is_word("tagged") {
            return self.unsupported();
        }
        let is_packed = self.accept_word("packed");
        let is_signed = self.is_word("signed");
        if is_signed || self.is_word("unsigned") {
            self.at += 1;
        }
        self.expect("{")?;
        let mut members = Vec::new();
        while !self.accept("}") {
            self.attributes()?;
            if self.is_word("rand") || self.is_word("randc") {
                return self.unsupported();
            }
            let kind = self.nested(Self::data_type)?;
            if kind.kind.is_none() {
                return Err(self.expected("the type of a member"));
            }
            members.push((kind, self.list(Self::variable)?));
            self.expect(";")?;
        }
        if members.is_empty() {
            let message = "a structure or union has at least one member";
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        let record = Record { place, is_union, is_packed, members };
        Ok((Shape::Record(Arc::new(record)), is_signed))
    }

    /// `enum logic [1:0] {A, B = 2, C[3]}`
    fn enumeration(&mut self) -> Checked<Shape> {
        let place = self.place();
        self.at += 1;
        let base = if self.is_sign("{") { None } else { Some(self.nested(Self::data_type)?) };
        self.expect("{")?;
        let members = self.list(|parser| {
            let name = parser.name()?;
            let range = if parser.accept("[") {
                let first = parser.expression()?;
                let last = if parser.accept(":") { Some(parser.expression()?) } else { None };
                parser.expect("]")?;
                Some((first, last))
            } else {
                None
            };
            let value = if parser.accept("=") { Some(parser.expression()?) } else { None };
            Ok(EnumMember { name, range, value })
        })?;
        self.expect("}")?;
        Ok(Shape::Enum(Arc::new(Enum { place, base, members })))
    }

    /// The name of a variable, with the ranges of an array and its first value.
    pub(super) fn variable(&mut self) -> Checked<Declared> {
        let name = self.name()?;
        let array = self.array_ranges()?;
        let value = if self.accept("=") { Some(self.expression()?) } else { None };
        Ok(Declared { name, array, value })
    }

    /// The dimensions of an unpacked array.
    fn array_ranges(&mut self) -> Checked<Vec<Range>> {
        let mut ranges = Vec::new();
        while self.is_sign("[") {
            let range = match self.ahead(1) {
                Token::Sign("]" | "$") => self.open_range()?,
                Token::Sign("*") => {
                    let what = "an associative array with keys of any type, `[*]`";
                    return Err(Problem::unsupported(self.place(), what)
                        .with_help("name the type of its keys, as in `[int]`")
                        .into());
                }
                _ => self.array_range_or_length()?,
            };
            ranges.push(range);
        }
        Ok(ranges)
    }

    /// `[]`, `[$]` or `[$:9]`
    fn open_range(&mut self) -> Checked<Range> {
        let place = self.place();
        self.expect("[")?;
        let nothing = self.node(ExprKind::Last, place, 0)?;
        if self.accept("]") {
            return Ok(Range { left: nothing.clone(), right: nothing, form: RangeForm::Open });
        }
        self.expect("$")?;
        let is_bounded = self.accept(":");
        let right = if is_bounded { self.expression()? } else { nothing.clone() };
        self.expect("]")?;
        Ok(Range { left: nothing, right, form: RangeForm::Queue { is_bounded } })
    }

    /// `[0:3]`, or `[4]` for the same.
    pub(super) fn array_range_or_length(&mut self) -> Checked<Range> {
        self.expect("[")?;
        let place = self.place();
        let first = self.expression()?;
        let range = if self.accept(":") {
            Range { left: first, right: self.expression()?, form: RangeForm::Ends }
        } else {
            let number = |value| -> Checked<Expr> {
                let bits = crate::bits::Bits::number(32, value);
                let literal = Literal::Vector { bits, signed: true, sized: false };
                self.node(ExprKind::Number(literal), place, 0)
            };
            let (zero, one) = (number(0)?, number(1)?);
            let below = first.height;
            let kind = ExprKind::Binary(crate::tree::Binary::Subtract, Box::new([first, one]));
            Range { left: zero, right: self.node(kind, place, below)?, form: RangeForm::Length }
        };
        self.expect("]")?;
        Ok(range)
    }

    /// A declaration of SystemVerilog, if there is one here. Those with nets are the same as before.
    pub(super) fn system_declaration(&mut self) -> Checked<Option<Declaration>> {
        let Token::Word(word) = self.kind().clone() else {
            return if self.is_declaration() { self.variables().map(Some) } else { Ok(None) };
        };
        Ok(Some(match &*word {
            "typedef" => self.typedef()?,
            "import" => self.import()?,
            "export" | "let" | "chandle" | "class" => return self.unsupported(),
            "parameter" | "localparam" | "specparam" => {
                self.at += 1;
                let is_local = &*word != "parameter" || self.has_header_parameters;
                self.system_parameters(is_local)?
            }
            "genvar" => {
                self.at += 1;
                Declaration::Genvar(self.list(Self::name)?)
            }
            "input" | "output" | "inout" | "ref" => self.port_declaration()?,
            word if net(word).is_some_and(|net| net != NetKind::Real)
                || self.net_types.contains(word) =>
            {
                self.nets()?
            }
            _ if self.is_declaration() => self.variables()?,
            _ => return Ok(None),
        }))
    }

    /// `typedef type name [ranges];`, without the semicolon.
    fn typedef(&mut self) -> Checked<Declaration> {
        self.at += 1;
        let is_early = matches!(self.kind(), Token::Word(word)
            if matches!(&**word, "enum" | "struct" | "union" | "class" | "interface"))
            && matches!(self.ahead(2), Token::Sign(";"))
            || self.is_name() && self.is_sign_ahead(1, ";");
        if is_early {
            return Err(Problem::unsupported(self.place(), "a `typedef` without its type").into());
        }
        let kind = self.data_type()?;
        if kind.kind.is_none() {
            return Err(self.expected("a type"));
        }
        let name = self.name()?;
        let array = self.array_ranges()?;
        Ok(Declaration::Named(kind, Declared { name, array, value: None }))
    }

    /// `import p::*, q::x`
    pub(super) fn import(&mut self) -> Checked<Declaration> {
        self.at += 1;
        if matches!(self.kind(), Token::Text(_)) {
            return Err(Problem::unsupported(self.place(), "a function of another language").into());
        }
        let list = self.list(|parser| {
            let package = parser.name()?;
            parser.expect("::")?;
            let name = if parser.accept("*") { None } else { Some(parser.name()?) };
            Ok((package, name))
        })?;
        Ok(Declaration::Import(list))
    }

    /// The parameters behind `parameter` or `localparam`.
    fn system_parameters(&mut self, is_local: bool) -> Checked<Declaration> {
        if self.is_word("type") && !self.is_sign_ahead(1, "(") {
            self.at += 1;
            let values = self.list(Self::type_parameter)?;
            return Ok(Declaration::Types { is_local, values });
        }
        let kind = self.system_parameter_type()?;
        if is_local && self.is_sign_ahead(1, "[") {
            return self.constant_arrays(kind);
        }
        let values = self.list(|parser| parser.system_parameter(is_local))?;
        Ok(Declaration::Parameters { is_local, kind, values })
    }

    /// `localparam int A [2] = '{1, 2};`, which is a variable that nothing can set.
    fn constant_arrays(&mut self, mut kind: Type) -> Checked<Declaration> {
        kind.kind = kind.kind.or(Some(Kind::Reg));
        kind.is_constant = true;
        let names = self.list(Self::variable)?;
        let (direction, strengths, delays) = (None, Strengths::STRONG, Vec::new());
        Ok(Declaration::Signals { direction, kind, names, strengths, delays })
    }

    fn type_parameter(&mut self) -> Checked<(Word, Option<Type>)> {
        let name = self.name()?;
        let kind = if self.accept("=") { Some(self.data_type()?) } else { None };
        Ok((name, kind))
    }

    fn system_parameter_type(&mut self) -> Checked<Type> {
        let has_type = self.is_type_word()
            || self.is_named_type()
            || self.is_sign("[")
            || self.is_word("signed")
            || self.is_word("unsigned");
        if !has_type {
            return Ok(Type::default());
        }
        let kind = self.data_type()?;
        if kind.kind == Some(Kind::Event) {
            return Err(self.expected("a parameter"));
        }
        Ok(kind)
    }

    fn no_value(name: &Word) -> Box<Problem> {
        let message = format!("the parameter `{}` needs a value here", name.text);
        Problem::error(code::SYNTAX, name.place, message).into()
    }

    fn system_parameter(&mut self, is_local: bool) -> Checked<Preset> {
        let name = self.name()?;
        if self.is_sign("[") {
            return Err(Problem::unsupported(self.place(), "a parameter with an unpacked array")
                .with_help(
                    "a packed one, as `logic [3:0][7:0]`, can be a parameter, and an unpacked one \
                     a `localparam` with a statement of its own",
                )
                .into());
        }
        if !self.is_sign("=") {
            if is_local || !self.has_header_parameters {
                return Err(Self::no_value(&name));
            }
            // Each instance has to give one.
            let value = self.node(ExprKind::Argument(None, None), name.place, 0)?;
            return Ok(Preset { name, value, allowed: Arc::new([]) });
        }
        self.at += 1;
        Ok(Preset { name, value: self.typical()?, allowed: Arc::new([]) })
    }

    /// `#(parameter int W = 8, type T = logic, D = 4)`
    pub(super) fn system_header_parameters(&mut self, items: &mut Vec<Item>) -> Checked<()> {
        self.expect("(")?;
        self.has_header_parameters = true;
        let (mut is_local, mut is_type, mut kind) = (false, false, Type::default());
        while !self.is_sign(")") {
            if self.is_word("parameter") || self.is_word("localparam") {
                is_local = self.is_word("localparam");
                self.at += 1;
                (is_type, kind) = (false, Type::default());
            }
            if self.is_word("type") && !self.is_sign_ahead(1, "(") {
                self.at += 1;
                is_type = true;
            } else if !matches!(self.ahead(1), Token::Sign("=" | "," | ")")) {
                (is_type, kind) = (false, self.system_parameter_type()?);
            }
            let declaration = if is_type {
                Declaration::Types { is_local, values: vec![self.type_parameter()?] }
            } else {
                let values = vec![self.system_parameter(is_local)?];
                Declaration::Parameters { is_local, kind: kind.clone(), values }
            };
            items.push(Item::Declaration(declaration));
            if !self.accept(",") {
                break;
            }
        }
        self.expect(")")
    }

    /// `wire logic [7:0] a, b;`
    fn nets(&mut self) -> Checked<Declaration> {
        let has_word = matches!(self.ahead(1), Token::Word(word)
            if TYPES.contains(&&**word) && &**word != "real");
        let has_name = self
            .scoped_length(1)
            .is_some_and(|length| self.scoped_length(self.behind_brackets(1 + length)) == Some(1));
        if !has_word && !has_name {
            return self.signals();
        }
        let Token::Word(word) = self.kind().clone() else { return self.signals() };
        self.at += 1;
        let mut kind = self.data_type()?;
        kind.kind = Some(self.net_of(net(&word).unwrap_or(NetKind::Wire), &kind)?);
        let delays = self.delays()?;
        let names = self.list(Self::variable)?;
        let strengths = Strengths::STRONG;
        Ok(Declaration::Signals { direction: None, kind, names, strengths, delays })
    }

    /// The kind of a net with a type.
    fn net_of(&self, net: NetKind, kind: &Type) -> Checked<Kind> {
        match kind.kind {
            Some(Kind::Real) if net == NetKind::Wire => Ok(Kind::Net(NetKind::Real)),
            Some(Kind::Real | Kind::Event) => {
                Err(Problem::unsupported(self.last_place(), "this type on this kind of net").into())
            }
            _ => Ok(Kind::Net(net)),
        }
    }

    /// Variables with their type.
    fn variables(&mut self) -> Checked<Declaration> {
        let mut lifetime = None;
        let (mut has_var, mut is_constant) = (false, false);
        while let Token::Word(word) = self.kind().clone()
            && MODIFIERS.contains(&&*word)
        {
            match &*word {
                "automatic" => lifetime = Some(true),
                "static" => lifetime = Some(false),
                "const" => is_constant = true,
                _ => has_var = true,
            }
            self.at += 1;
        }
        let mut kind = match self.scoped_length(0) {
            // `var x;` and `automatic x = 1;` have no type.
            Some(1) if !self.is_named_type() && (has_var || is_constant || lifetime.is_some()) => {
                Type::default()
            }
            _ => self.data_type()?,
        };
        kind.kind = kind.kind.or(Some(Kind::Reg));
        (kind.is_automatic, kind.is_constant) = (lifetime, is_constant);
        let mut names = vec![self.variable()?];
        while self.accept(",") {
            // In a loop another type can follow.
            if self.is_declaration() {
                self.at -= 1;
                break;
            }
            names.push(self.variable()?);
        }
        let (direction, strengths, delays) = (None, Strengths::STRONG, Vec::new());
        Ok(Declaration::Signals { direction, kind, names, strengths, delays })
    }

    /// Whether a type stands here in front of a name.
    fn has_type(&self) -> bool {
        self.is_type_word()
            || self.is_mailbox()
            || self.is_named_type()
            || self.is_sign("[")
            || self.is_word("signed")
            || self.is_word("unsigned")
    }

    /// What stands in front of the name of a port: perhaps a direction, a kind of net or `var`, and
    /// a type.
    fn port_kind(&mut self, last: Option<&PortKind>, usual: Direction) -> Checked<PortKind> {
        let is_constant = self.accept_word("const");
        let is_reference = self.accept_word("ref");
        let given = if is_reference { Some(Direction::Inout) } else { self.direction() };
        if let Some(kind) = self.interface_port()? {
            return Ok(PortKind { direction: Direction::Inout, is_reference: false, kind });
        }
        let net = match self.kind() {
            Token::Word(word) => {
                let real = self.net_types.contains(word).then_some(NetKind::Real);
                net(word).filter(|net| *net != NetKind::Real).or(real)
            }
            _ => None,
        };
        self.at += usize::from(net.is_some());
        let is_variable = net.is_none() && self.accept_word("var");
        let has_type = self.has_type();
        let is_alone = given.is_none() && net.is_none() && !is_variable && !has_type;
        if let Some(last) = last.filter(|_| is_alone && !is_reference) {
            return Ok(last.clone());
        }
        let direction = given.or(last.map(|last| last.direction)).unwrap_or(usual);
        let mut kind = if has_type { self.data_type()? } else { Type::default() };
        let is_whole = kind.kind == Some(Kind::Real);
        if net == Some(NetKind::Real) {
            kind.kind = Some(Kind::Net(NetKind::Real));
        } else if kind.kind == Some(Kind::Event) {
            return Err(Problem::unsupported(self.last_place(), "an event as a port").into());
        } else if let Some(net) = net {
            kind.kind = Some(self.net_of(net, &kind)?);
        } else if direction == Direction::Output && (kind.kind.is_some() || is_variable) {
            kind.kind = kind.kind.or(Some(Kind::Reg));
        } else if !is_whole {
            // Inputs are nets, also those with a type (23.2.2.3).
            kind = Self::as_net(kind);
        } else if is_variable || direction == Direction::Input {
            kind.kind = Some(Kind::Real);
        }
        Ok(PortKind {
            direction: if is_constant { Direction::Input } else { direction },
            is_reference,
            kind,
        })
    }

    /// The same type on a wire. `integer` and `time` lose the word that says their width.
    fn as_net(mut kind: Type) -> Type {
        let width = match kind.kind {
            Some(Kind::Integer) => Some((32, true)),
            Some(Kind::Time) => Some((64, false)),
            _ => None,
        };
        if let Some((width, signed)) = width {
            let shape = Shape::Bits { width: Some(width), is_two_state: false };
            (kind.shape, kind.signed) = (Some((shape, Vec::new())), signed);
        }
        kind.kind = Some(Kind::Net(NetKind::Wire));
        kind
    }

    /// `bus.master` or `interface.master`, in front of the name of a port.
    fn interface_port(&mut self) -> Checked<Option<Type>> {
        let is_any = self.is_word("interface");
        let has_view = self.is_sign_ahead(1, ".")
            && matches!(self.ahead(3), Token::Word(_) | Token::Escaped(_));
        if !is_any && !(self.is_name() && has_view) {
            return Ok(None);
        }
        let name = if is_any {
            self.at += 1;
            None
        } else {
            let (Token::Word(text) | Token::Escaped(text)) = self.kind().clone() else {
                return Ok(None);
            };
            let word = Word { text, place: self.place() };
            self.at += 1;
            Some(word)
        };
        let view = if self.accept(".") { Some(self.name()?) } else { None };
        let shape = Some((Shape::Interface(name, view), Vec::new()));
        Ok(Some(Type { kind: Some(Kind::Reg), shape, ..Type::default() }))
    }

    /// `input logic [7:0] a, b` among the items of a module or routine.
    fn port_declaration(&mut self) -> Checked<Declaration> {
        let PortKind { direction, is_reference, kind } = self.port_kind(None, Direction::Inout)?;
        let names = self.list(Self::variable)?;
        if is_reference {
            self.references.extend(names.iter().map(|declared| declared.name.text.clone()));
        }
        let (strengths, delays) = (Strengths::STRONG, Vec::new());
        Ok(Declaration::Signals { direction: Some(direction), kind, names, strengths, delays })
    }

    /// Whether the list of ports that begins here has names alone, whose declarations follow.
    fn has_plain_ports(&self) -> bool {
        matches!(self.kind(), Token::Word(_) | Token::Escaped(_))
            && self.is_name()
            && matches!(self.ahead(1), Token::Sign("," | ")"))
    }

    /// The ports of a module, or the arguments of a routine, whose usual direction is `usual`.
    pub(super) fn system_ports(
        &mut self,
        items: &mut Vec<Item>,
        usual: Direction,
    ) -> Checked<Vec<Word>> {
        let mut ports = Vec::new();
        if self.accept(")") {
            return Ok(ports);
        }
        // Arguments without a type are bits, and have their direction.
        let is_routine = usual == Direction::Input;
        if !is_routine && self.has_plain_ports() {
            return self.ports(items);
        }
        let mut last: Option<PortKind> = None;
        loop {
            self.attributes()?;
            let port = self.port_kind(last.as_ref(), usual)?;
            let declared = self.variable()?;
            ports.push(declared.name.clone());
            if port.is_reference {
                self.references.push(declared.name.text.clone());
            }
            items.push(Item::Declaration(Declaration::Signals {
                direction: Some(port.direction),
                kind: port.kind.clone(),
                names: vec![declared],
                strengths: Strengths::STRONG,
                delays: Vec::new(),
            }));
            last = Some(port);
            if !self.accept(",") {
                self.expect(")")?;
                return Ok(ports);
            }
        }
    }
}
