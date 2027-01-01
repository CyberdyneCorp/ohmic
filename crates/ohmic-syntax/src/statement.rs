//! The parts of a statement, and how a card becomes one.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span};

use crate::behavior::{self, Section};
use crate::card::Card;
use crate::code;
use crate::expr::{Expr, Function};
use crate::numerical;
use crate::scan::Scanner;

/// A name, number or other word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// The text in lower case.
    pub text: String,
    /// Where it is.
    pub span: Span,
}

/// A single value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A word, which may be a number, a node or any other name.
    Word(Word),
    /// Text in double quotes, as written.
    Text(String, Span),
    /// An expression in braces or single quotes.
    Expr(Arc<Expr>),
}

impl Value {
    /// Where the value is.
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Word(word) => word.span,
            Self::Text(_, span) => *span,
            Self::Expr(expr) => expr.span(),
        }
    }
}

/// The left side of an assignment: `w` or `v(out)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The name.
    pub name: Word,
    /// Words in parentheses after the name.
    pub arguments: Vec<Word>,
}

/// Arguments in parentheses.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// The word directly before the parenthesis, as in `pulse(0 1)`.
    pub name: Option<Word>,
    /// What is inside.
    pub args: Vec<Arg>,
    /// Where the group is, its name included.
    pub span: Span,
}

/// One argument of a statement.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// A value on its own.
    Value(Value),
    /// Arguments in parentheses. In a box, as most arguments are plain values and a large netlist
    /// has millions of them.
    Group(Box<Group>),
    /// `key=value` or `key=value,value`.
    Assign(Box<Key>, Vec<Value>),
    /// An expression that `.save`, `.print`, `.plot` or `.four` shows, with its
    /// text. Names such as `v(out)` stay groups there.
    Output(Arc<Expr>, String),
}

impl Arg {
    /// The word that the argument is, or that stands directly before its parenthesis.
    #[must_use]
    pub fn first_word(&self) -> Option<&Word> {
        match self {
            Self::Value(Value::Word(word)) => Some(word),
            Self::Group(group) => group.name.as_ref(),
            _ => None,
        }
    }

    /// Where the argument is.
    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Value(value) => value.span(),
            Self::Group(group) => group.span,
            Self::Assign(key, _) => key.name.span,
            Self::Output(expr, _) => expr.span(),
        }
    }
}

/// An element, such as `r1 in out 1k`.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// The name, whose first letter is the type.
    pub name: Word,
    /// Everything after the name.
    pub args: Vec<Arg>,
    /// The sections of a behavioral digital device of `PSpice`.
    pub sections: Vec<Section>,
    /// The whole statement.
    pub span: Span,
}

impl Element {
    /// The letter that gives the type of the element.
    #[must_use]
    pub fn letter(&self) -> char {
        self.name.text.chars().next().unwrap_or_default()
    }
}

/// A statement that starts with a dot.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    /// The keyword without its dot.
    pub name: Word,
    /// The arguments. Empty for `.meas` and `.title`, whose text is free.
    pub args: Vec<Arg>,
    /// The text after the keyword, as written.
    pub text: String,
    /// Where [`text`](Self::text) is.
    pub text_span: Span,
}

/// One definition of a `.param` or `.func` statement.
#[derive(Clone, Debug, PartialEq)]
pub enum Definition {
    /// `name=expression`.
    Parameter(Word, Arc<Expr>),
    /// `name(arguments)=expression`.
    Function(Arc<Function>),
}

/// A statement other than a block.
#[derive(Clone, Debug, PartialEq)]
pub enum Statement {
    /// An element. It is shared, so that a compiler can go through a large netlist and free
    /// each element that is done.
    Element(Arc<Element>),
    /// `.param` or `.func`.
    Define(Vec<Definition>),
    /// Any other statement with a dot. Its meaning is not checked here. It is
    /// shared, because every instance of a subcircuit refers to its models.
    Command(Arc<Command>),
}

/// The keyword of `card` without its dot, and the position after it. `None`
/// for elements.
pub(crate) fn dot_keyword(card: &Card) -> Option<(Word, usize)> {
    let text = card.text();
    if !text.starts_with('.') {
        return None;
    }
    let ends = |c: char| c.is_whitespace() || matches!(c, '(' | '=' | '{' | '\'' | '"' | ',');
    let end = text.find(ends).unwrap_or(text.len());
    let word = Word { text: text[1..end].to_ascii_lowercase(), span: card.span(0..end) };
    Some((word, end))
}

/// Turns `.TRAN/OP` of `PSpice`, which also lists the operating point of every
/// device, into `.TRAN`. `.PRINT/DGTLCHG` has a row for each change of a digital
/// node, but here every table has one. `.PROBE/CSDF` only chooses a file format.
fn without_details(name: Word, card: &Card, warnings: &mut Vec<Diagnostic>) -> Word {
    if card.dialect() != Dialect::Pspice {
        return name;
    }
    if let "print/dgtlchg" | "probe/csdf" = name.text.as_str() {
        return Word { text: name.text[..5].to_owned(), span: name.span };
    }
    let Some(plain) = name.text.strip_suffix("/op").map(str::to_owned) else { return name };
    let message = "`/OP` has no effect: there is no listing of operating points";
    warnings.push(Diagnostic::warning(code::DETAILS_IGNORED, message, name.span));
    Word { text: plain, span: name.span }
}

/// Parses a card that is not part of a block structure.
pub(crate) fn parse_statement(
    card: &Card,
    warnings: &mut Vec<Diagnostic>,
) -> Result<Statement, Diagnostic> {
    let Some((name, end)) = dot_keyword(card) else {
        return element(card, warnings).map(|element| Statement::Element(Arc::new(element)));
    };
    let mut scanner = Scanner::new(card, end);
    let name = without_details(name, card, warnings);
    match name.text.as_str() {
        // Programs that write CDL begin every file with an empty `.PARAM`.
        "param" | "params" | "parameters" if scanner.at_end() => Ok(Statement::Define(Vec::new())),
        "param" | "params" | "parameters" => scanner.definitions().map(Statement::Define),
        "csparam" => {
            let mut definitions = scanner.definitions()?;
            // `.csparam x={x}` gives scripts a parameter that is there already.
            definitions.retain(|definition| match definition {
                Definition::Parameter(name, value) => !value.is_name(&name.text),
                Definition::Function(_) => true,
            });
            Ok(Statement::Define(definitions))
        }
        "func" => {
            let function = scanner.function_definition()?;
            scanner.finish()?;
            Ok(Statement::Define(vec![Definition::Function(Arc::new(function))]))
        }
        free => {
            let rest = card.text()[end..].trim_start();
            let start = card.text().len() - rest.len();
            // Nothing reads the arguments of `.probe`, which has a grammar of its own.
            let has_args = !matches!(free, "meas" | "measure" | "title" | "probe");
            let args = match free {
                "save" => scanner.outputs(false)?,
                "print" | "plot" | "four" => scanner.outputs(true)?,
                "model" => match numerical::model(card, end) {
                    Some(args) => args?,
                    None => scanner.args(&[])?,
                },
                _ if has_args => scanner.args(&[])?,
                _ => Vec::new(),
            };
            warnings.append(&mut scanner.take_warnings());
            Ok(Statement::Command(Arc::new(Command {
                name,
                args,
                text: rest.to_owned(),
                text_span: card.span(start..card.text().len()),
            })))
        }
    }
}

fn element(card: &Card, warnings: &mut Vec<Diagnostic>) -> Result<Element, Diagnostic> {
    let is_digital = card.dialect() == Dialect::Pspice && card.text().starts_with(['u', 'U']);
    if let Some((args, start)) = is_digital.then(|| behavior::split(card)).flatten() {
        let sections = behavior::sections(card, start)?;
        return Ok(Element { sections, span: card.whole(), ..element(&args, warnings)? });
    }
    let mut scanner = Scanner::new(card, 0);
    let Some(name) = scanner.word() else {
        let message = "a statement starts with an element name or a dot";
        return Err(Diagnostic::error(code::MALFORMED_STATEMENT, message, card.span(0..1)));
    };
    // The values of these run on without quotes, as in `v = v(in) * 2`.
    let is_ltspice = card.dialect() == Dialect::Ltspice;
    let expressions: &[&str] = match name.text.as_bytes().first() {
        Some(b'b') if is_ltspice => &["v", "i", "laplace"],
        Some(b'e' | b'g') if is_ltspice => &["value", "vol", "cur", "laplace"],
        Some(b'b') => &["v", "i"],
        Some(b'e' | b'g') => &["value", "vol", "cur"],
        Some(b'r') if is_ltspice => &["r"],
        Some(b'c') if is_ltspice => &["q"],
        Some(b'l') if is_ltspice => &["flux"],
        _ => &[],
    };
    let args = scanner.args(expressions)?;
    warnings.append(&mut scanner.take_warnings());
    Ok(Element { name, args, sections: Vec::new(), span: card.whole() })
}

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use super::*;

    /// A netlist from a layout has millions of these. What is rare in them belongs into a box.
    #[test]
    fn what_every_element_needs_stays_small() {
        assert_eq!([size_of::<Statement>(), size_of::<Element>(), size_of::<Arg>()], [24, 104, 48]);
    }
}
