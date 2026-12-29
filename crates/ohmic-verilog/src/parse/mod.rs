//! The grammar. The first mistake ends the parser, because what follows one is rarely understood.

mod claim;
mod clock;
mod declaration;
mod expression;
mod mixed;
mod module;
mod primitive;
mod property;
mod specify;
mod statement;
mod system;
mod types;
mod value;
mod words;

use std::collections::HashSet;
use std::sync::Arc;

use ohmic_veriloga::text::{Kind, Token};
use ohmic_veriloga::{Place, Problem, code};

use crate::limits::NESTING;
use crate::problem::Checked;
use crate::tree::{EventTerm, Expr, File, Timescale, Word};
use mixed::Known;
pub(crate) use mixed::{is_analog_event, is_mixed};
use words::{is_reserved, is_system_word, scale};

/// What a file without `` `timescale `` counts in: 1 ns, with a precision of 1 ps. The standard leaves
/// this open.
const USUAL: Timescale = Timescale { unit: -9, precision: -12 };

/// The language of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tongue {
    /// IEEE 1364-2005
    Verilog,
    /// Verilog-AMS
    Mixed,
    /// IEEE 1800-2017
    System,
}

/// Whether each discipline of a file is continuous.
type Disciplines = std::collections::HashMap<Arc<str>, bool>;

/// Reads all modules of a file. `tokens` ends with [`Kind::End`].
pub(crate) fn parse(tokens: Vec<Token>, tongue: Tongue) -> Checked<(File, Disciplines)> {
    let (tokens, settings) = without_directives(tokens)?;
    let is_mixed = tongue == Tongue::Mixed;
    let known = is_mixed.then(Known::default);
    let mut parser = Parser::new(tokens, settings, known);
    if tongue == Tongue::System {
        parser.is_system = true;
        let mut file = parser.system_file()?;
        file.warnings = parser.warnings;
        return Ok((file, Disciplines::new()));
    }
    if is_mixed {
        let mut file = parser.mixed_file()?;
        file.warnings = parser.warnings;
        return Ok((file, parser.known.map(|known| known.disciplines).unwrap_or_default()));
    }
    let mut file = File::default();
    while *parser.kind() != Kind::End {
        if parser.is_word("primitive") {
            file.primitives.push(parser.primitive()?);
        } else if !parser.net_type()? {
            file.modules.push(parser.module()?);
        }
    }
    file.warnings = parser.warnings;
    Ok((file, Disciplines::new()))
}

/// Reads a piece of digital text that stands in analog code. `tokens` ends with [`Kind::End`].
fn piece<T>(tokens: Vec<Token>, read: impl FnOnce(&mut Parser) -> Checked<T>) -> Checked<T> {
    let mut parser = Parser::new(tokens, vec![START], Some(Known::default()));
    let found = read(&mut parser)?;
    if *parser.kind() == Kind::End { Ok(found) } else { Err(parser.expected("an operator")) }
}

/// An expression in analog code that the digital half has to work out.
pub(crate) fn expression(tokens: Vec<Token>) -> Checked<Expr> {
    piece(tokens, Parser::expression)
}

/// How many tokens the analog statement at the start of a text has.
pub(crate) fn statement_length(tokens: &[Token]) -> Checked<usize> {
    let place = tokens.last().map_or(ohmic_veriloga::Place::START, |token| token.place);
    let tokens = tokens.iter().cloned().chain([Token { kind: Kind::End, place }]).collect();
    let mut parser = Parser::new(tokens, vec![START], Some(Known::default()));
    parser.skip_statement()?;
    Ok(parser.at)
}

/// One term of an event control in analog code that the digital half has to watch.
pub(crate) fn event(tokens: Vec<Token>) -> Checked<EventTerm> {
    piece(tokens, Parser::event_term)
}

/// What directives say about the modules that follow.
#[derive(Clone, Copy, Debug)]
struct Setting {
    /// The first token that it counts for.
    from: usize,
    timescale: Timescale,
    has_implicit_nets: bool,
    /// What `` `unconnected_drive `` says.
    idle_level: Option<bool>,
}

const START: Setting =
    Setting { from: 0, timescale: USUAL, has_implicit_nets: true, idle_level: None };

struct Parser {
    tokens: Vec<Token>,
    /// By their first token.
    settings: Vec<Setting>,
    at: usize,
    nesting: usize,
    /// What Verilog-AMS adds, if the file is written in that.
    known: Option<Known>,
    /// The names that `nettype` gives to nets with real numbers.
    net_types: HashSet<Arc<str>>,
    warnings: Vec<Problem>,
    /// Whether the file is written in SystemVerilog.
    is_system: bool,
    /// What `timeunit` says in the present module, or in the file.
    units: Option<Timescale>,
    /// Whether routines are automatic unless they say something else.
    is_automatic: bool,
    /// Whether the module has parameters in front of its ports, so that all others are local.
    has_header_parameters: bool,
    /// The arguments of the present routine that are other names for what is given.
    references: Vec<Arc<str>>,
    /// The sequences and properties of the present module, and how long their uses are together.
    templates: property::Templates,
    expanded_tokens: usize,
}

/// Takes the directives out of the text.
fn without_directives(tokens: Vec<Token>) -> Checked<(Vec<Token>, Vec<Setting>)> {
    let mut kept = Vec::with_capacity(tokens.len());
    let mut settings = vec![START];
    let mut tokens = tokens.into_iter();
    while let Some(token) = tokens.next() {
        let Kind::Directive(name) = &token.kind else {
            kept.push(token);
            continue;
        };
        let rest = tokens.by_ref().take_while(|token| token.kind != Kind::LineEnd);
        let text: String = rest.map(|token| written(&token.kind)).collect();
        let last = settings.last().copied().unwrap_or(START);
        let wrong = |message: String| Problem::error(code::BAD_DIRECTIVE, token.place, message);
        let next = match &**name {
            "timescale" => {
                let timescale = scale(&text).ok_or_else(|| {
                    wrong(format!(
                        "``timescale {text}` is not of the form `1ns/1ps`, where the precision is not \
                         longer than the unit and both are 1, 10 or 100 of s, ms, us, ns, ps or fs"
                    ))
                })?;
                Setting { timescale, ..last }
            }
            "default_nettype" if text == "none" => Setting { has_implicit_nets: false, ..last },
            "default_nettype" if text == "wire" => Setting { has_implicit_nets: true, ..last },
            "unconnected_drive" if matches!(&*text, "pull0" | "pull1") => {
                Setting { idle_level: Some(text == "pull1"), ..last }
            }
            "nounconnected_drive" => Setting { idle_level: None, ..last },
            "resetall" => START,
            name => {
                let message = format!("``{name} {text}`");
                return Err(Problem::unsupported(token.place, message).into());
            }
        };
        settings.push(Setting { from: kept.len(), ..next });
    }
    Ok((kept, settings))
}

/// A token as it is written.
fn written(kind: &Kind) -> String {
    match kind {
        Kind::Word(text) | Kind::System(text) => text.to_string(),
        Kind::Escaped(text) => format!("\\{text}"),
        Kind::Directive(text) => format!("`{text}"),
        Kind::Number(text) => text.clone(),
        Kind::Text(text) => format!("\"{text}\""),
        Kind::Sign(text) => (*text).to_owned(),
        Kind::LineEnd | Kind::End => String::new(),
    }
}

impl Parser {
    fn new(tokens: Vec<Token>, settings: Vec<Setting>, known: Option<Known>) -> Self {
        let (net_types, warnings) = (HashSet::new(), Vec::new());
        Self {
            tokens,
            settings,
            at: 0,
            nesting: 0,
            known,
            net_types,
            warnings,
            is_system: false,
            units: None,
            is_automatic: false,
            has_header_parameters: false,
            references: Vec::new(),
            templates: property::Templates::new(),
            expanded_tokens: 0,
        }
    }

    /// What the directives before this place say.
    fn setting(&self) -> Setting {
        let setting = self.settings.iter().rev().find(|setting| setting.from < self.at);
        *setting.unwrap_or(&START)
    }

    fn kind(&self) -> &Kind {
        self.ahead(0)
    }

    fn ahead(&self, count: usize) -> &Kind {
        self.tokens.get(self.at + count).map_or(&Kind::End, |token| &token.kind)
    }

    fn place(&self) -> Place {
        let token = self.tokens.get(self.at).or(self.tokens.last());
        token.map_or(Place::START, |token| token.place)
    }

    /// The place of the token before the present one.
    fn last_place(&self) -> Place {
        let token = self.at.checked_sub(1).and_then(|at| self.tokens.get(at));
        token.map_or(Place::START, |token| token.place)
    }

    fn is_sign(&self, sign: &str) -> bool {
        matches!(self.kind(), Kind::Sign(found) if *found == sign)
    }

    fn is_sign_ahead(&self, count: usize, sign: &str) -> bool {
        matches!(self.ahead(count), Kind::Sign(found) if *found == sign)
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.kind(), Kind::Word(found) if **found == *word)
    }

    /// Skips `sign` if it is there, and returns whether it was.
    fn accept(&mut self, sign: &str) -> bool {
        let found = self.is_sign(sign);
        self.at += usize::from(found);
        found
    }

    /// Skips the keyword if it is there, and returns whether it was.
    fn accept_word(&mut self, word: &str) -> bool {
        let found = self.is_word(word);
        self.at += usize::from(found);
        found
    }

    fn expect(&mut self, sign: &str) -> Checked<()> {
        if self.accept(sign) { Ok(()) } else { Err(self.expected(&format!("`{sign}`"))) }
    }

    fn expect_word(&mut self, word: &str) -> Checked<()> {
        if self.accept_word(word) { Ok(()) } else { Err(self.expected(&format!("`{word}`"))) }
    }

    /// An error at the present token.
    fn expected(&self, what: &str) -> Box<Problem> {
        let found = match self.kind() {
            Kind::End => "the end of the file".to_owned(),
            Kind::Text(_) => "a text".to_owned(),
            other => format!("`{}`", written(other)),
        };
        let message = format!("expected {what}, found {found}");
        Problem::error(code::SYNTAX, self.place(), message).into()
    }

    /// Refuses a part of the language by the present token.
    fn unsupported<T>(&self) -> Checked<T> {
        let what = format!("`{}`", written(self.kind()));
        Err(Problem::unsupported(self.place(), what).into())
    }

    /// Reads a name that is not reserved.
    fn name(&mut self) -> Checked<Word> {
        let text = match self.kind() {
            Kind::Escaped(text) => text.clone(),
            Kind::Word(text) if !self.is_reserved(text) => text.clone(),
            Kind::Word(text) => {
                let message = format!("`{text}` is a reserved word");
                return Err(Problem::error(code::SYNTAX, self.place(), message).into());
            }
            _ => return Err(self.expected("a name")),
        };
        let word = Word { text, place: self.place() };
        self.at += 1;
        if !self.is_system && self.is_sign(".") && !matches!(self.ahead(1), Kind::Sign(_)) {
            let message = "a name with points means something elsewhere, and cannot be declared";
            return Err(Problem::error(code::SYNTAX, word.place, message).into());
        }
        Ok(word)
    }

    /// Reads a name that may lie in another scope, such as `top.stage[2].out`. The brackets that
    /// belong to it come before a point; all others are left.
    fn path(&mut self) -> Checked<Word> {
        let start = self.at;
        if self.is_system && self.is_sign_ahead(1, "::") {
            return self.scoped_name();
        }
        let mut length = 1;
        loop {
            let mut ahead = length;
            if self.is_sign_ahead(ahead, "[") {
                while !self.is_sign_ahead(ahead, "]") {
                    if matches!(self.ahead(ahead), Kind::End | Kind::Sign(";" | "=")) {
                        break;
                    }
                    ahead += 1;
                }
                ahead += 1;
            }
            let is_name = matches!(self.ahead(ahead + 1), Kind::Word(_) | Kind::Escaped(_));
            if !self.is_sign_ahead(ahead, ".") || !is_name {
                break;
            }
            length = ahead + 2;
        }
        if length == 1 {
            return self.name();
        }
        let is_first_name = self.is_name();
        self.at += length - 1;
        if !is_first_name || !self.is_name() {
            return Err(self.expected("the name of something in another scope"));
        }
        self.at += 1;
        let text: String = self.tokens[start..self.at]
            .iter()
            .map(|token| match &token.kind {
                Kind::Escaped(text) => text.to_string(),
                kind => written(kind),
            })
            .collect();
        let place = self.tokens[start].place.to(self.last_place());
        Ok(Word { text: text.into(), place })
    }

    fn is_reserved(&self, word: &str) -> bool {
        if self.is_system {
            return is_system_word(word);
        }
        is_reserved(word) || self.known.is_some() && mixed::is_reserved(word)
    }

    /// Whether a name comes next.
    fn is_name(&self) -> bool {
        match self.kind() {
            Kind::Escaped(_) => true,
            Kind::Word(text) => !self.is_reserved(text),
            _ => false,
        }
    }

    /// Reads one or more items with commas in between.
    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Checked<T>) -> Checked<Vec<T>> {
        let mut list = vec![item(self)?];
        while self.accept(",") {
            list.push(item(self)?);
        }
        Ok(list)
    }

    /// Reads the labels of one item of a `case`, or none for its `default`, which stands there once.
    fn labels(&mut self, has_default: &mut bool) -> Checked<Vec<Expr>> {
        let place = self.place();
        if !self.accept_word("default") {
            let labels = self.list(Self::expression)?;
            self.expect(":")?;
            return Ok(labels);
        }
        self.accept(":");
        if std::mem::replace(has_default, true) {
            let message = "a `case` has one `default` at most";
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        Ok(Vec::new())
    }

    /// Runs `read` one level deeper, and fails if that is too deep.
    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Checked<T>) -> Checked<T> {
        if self.nesting >= NESTING {
            let message = format!("this is nested more than {NESTING} deep");
            return Err(Problem::error(code::TOO_LARGE, self.place(), message).into());
        }
        self.nesting += 1;
        let result = read(self);
        self.nesting -= 1;
        result
    }

    /// Skips `(* name = value *)`, which has no effect.
    fn attributes(&mut self) -> Checked<()> {
        while self.is_sign("(*") {
            let start = self.place();
            while !self.accept("*)") {
                if *self.kind() == Kind::End {
                    let message = "this attribute has no `*)`";
                    return Err(Problem::error(code::SYNTAX, start, message).into());
                }
                self.at += 1;
            }
        }
        Ok(())
    }
}
