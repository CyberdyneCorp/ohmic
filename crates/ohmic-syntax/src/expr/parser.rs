//! Parses expression text.

use std::ops::Range;

use ohmic_base::{Diagnostic, Dialect, Span};

use super::operator::{Binary, Unary};
use super::{Expr, Node, NodeId, NodeKind, dialect};
use crate::card::Card;
use crate::code;

/// How deeply parentheses, unary operators and `?:` may nest. This bounds the
/// recursion of the parser.
const MAX_NESTING: usize = 200;

/// Where the text being parsed came from.
pub(crate) enum Origin<'a> {
    /// The text of a card.
    Card(&'a Card),
    /// Text of the given length and dialect at a span.
    Flat(Span, usize, Dialect),
}

impl Origin<'_> {
    fn dialect(&self) -> Dialect {
        match self {
            Self::Card(card) => card.dialect(),
            Self::Flat(_, _, dialect) => *dialect,
        }
    }

    pub(crate) fn span(&self, range: Range<usize>) -> Span {
        match self {
            Self::Card(card) => card.span(range),
            Self::Flat(span, length, _) => {
                // Joined lines are shorter or longer than their source, so
                // positions inside them are unknown.
                if (span.end - span.start) as usize != *length {
                    return *span;
                }
                let at = |offset: usize| span.start + offset as u32;
                Span::new(span.source, at(range.start), at(range.end))
            }
        }
    }
}

/// What an expression is for, where that gives operators another meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// A value.
    Value,
    /// The condition of an `.if`, where `=` compares, as `==` does.
    Condition,
    /// A function of the Laplace variable, where `^` is a power in every dialect.
    Transfer,
    /// An output, where `vdb(out)` and the like are parts of a signal.
    Output,
}

/// Parses all of `text`.
pub(super) fn parse_all(text: &str, origin: &Origin<'_>) -> Result<Expr, Diagnostic> {
    let (expr, end) = parse_prefix(text, 0, origin, Purpose::Value)?;
    if end < text.len() {
        let parser = Parser::new(text, end, origin, Purpose::Value);
        return Err(parser.error("expected an operator"));
    }
    Ok(expr)
}

/// Parses the longest expression that starts at `start`. Returns it and the
/// position after it and any space that follows.
pub(crate) fn parse_prefix(
    text: &str,
    start: usize,
    origin: &Origin<'_>,
    purpose: Purpose,
) -> Result<(Expr, usize), Diagnostic> {
    parse(Parser::new(text, start, origin, purpose))
}

/// Like [`parse_prefix`] for text that stands in braces, where ngspice ignores
/// double quotes around an expression: `{"-dw/2"}`.
pub(crate) fn parse_braced(
    text: &str,
    start: usize,
    origin: &Origin<'_>,
    purpose: Purpose,
) -> Result<(Expr, usize), Diagnostic> {
    let mut parser = Parser::new(text, start, origin, purpose);
    parser.in_braces = true;
    parse(parser)
}

fn parse(mut parser: Parser<'_>) -> Result<(Expr, usize), Diagnostic> {
    parser.skip_space();
    // The root is the node pushed last.
    parser.ternary()?;
    Ok((Expr { nodes: parser.nodes, dialect: parser.dialect }, parser.at))
}

struct Parser<'a> {
    dialect: Dialect,
    text: &'a str,
    at: usize,
    origin: &'a Origin<'a>,
    nodes: Vec<Node>,
    nesting: usize,
    purpose: Purpose,
    /// Whether braces enclose the present position.
    in_braces: bool,
}

/// A division without a rest, which only ngspice has.
const QUOTIENT: &str = "\\";

/// Binary operators with their precedence. Longer symbols come first.
const OPERATORS: [(&str, u8, Binary); 16] = [
    ("||", 1, Binary::Or),
    ("&&", 2, Binary::And),
    ("==", 3, Binary::Equal),
    ("!=", 3, Binary::NotEqual),
    ("<>", 3, Binary::NotEqual),
    ("<=", 4, Binary::LessEqual),
    (">=", 4, Binary::GreaterEqual),
    ("<", 4, Binary::Less),
    (">", 4, Binary::Greater),
    ("+", 5, Binary::Add),
    ("-", 5, Binary::Subtract),
    ("**", 7, Binary::Power),
    ("*", 6, Binary::Multiply),
    ("/", 6, Binary::Divide),
    ("%", 6, Binary::Remainder),
    (QUOTIENT, 6, Binary::Quotient),
];

type Parsed = Result<NodeId, Diagnostic>;

impl<'a> Parser<'a> {
    fn new(text: &'a str, at: usize, origin: &'a Origin<'a>, purpose: Purpose) -> Self {
        let dialect = origin.dialect();
        let nodes = Vec::new();
        Self { dialect, text, at, origin, nodes, nesting: 0, purpose, in_braces: false }
    }

    fn ternary(&mut self) -> Parsed {
        self.nested(|parser| {
            let condition = parser.binary(1)?;
            if !parser.take("?") {
                return Ok(condition);
            }
            let condition = parser.truth(condition);
            let yes = parser.ternary()?;
            parser.expect(":")?;
            let no = parser.ternary()?;
            let span = parser.nodes[condition].span;
            Ok(parser.push(NodeKind::Ternary(condition, yes, no), span))
        })
    }

    fn binary(&mut self, lowest: u8) -> Parsed {
        let mut left = self.unary()?;
        while let Some((symbol, precedence, operator)) = self.peek_operator() {
            // `**` belongs to `power`, which has already taken what it could.
            if precedence < lowest || precedence > 6 {
                break;
            }
            let start = self.at;
            self.advance(symbol.len());
            let mut right = self.binary(precedence + 1)?;
            let span = self.origin.span(start..start + symbol.len());
            if matches!(operator, Binary::And | Binary::Or | Binary::Xor) {
                (left, right) = (self.truth(left), self.truth(right));
            }
            left = self.push(NodeKind::Binary(operator, left, right), span);
        }
        Ok(left)
    }

    /// `operand` as a logical value.
    fn truth(&mut self, operand: NodeId) -> NodeId {
        let Some(function) = dialect::truth(self.dialect) else { return operand };
        self.push(NodeKind::Unary(function, operand), self.nodes[operand].span)
    }

    fn peek_operator(&self) -> Option<(&'static str, u8, Binary)> {
        let own = self.own_operators().iter().copied();
        let mut all = OPERATORS.into_iter().chain(own);
        let is_ngspice = self.dialect.is_ngspice();
        let known = all
            .find(|(symbol, ..)| self.rest().starts_with(symbol))
            .filter(|(symbol, ..)| *symbol != QUOTIENT || is_ngspice);
        let equals = self.purpose == Purpose::Condition && self.rest().starts_with('=');
        known.or(equals.then_some(("=", 3, Binary::Equal)))
    }

    /// The operators that the dialect has in addition to the common ones.
    fn own_operators(&self) -> dialect::Operators {
        match self.purpose {
            Purpose::Transfer => &[],
            Purpose::Value | Purpose::Condition | Purpose::Output => {
                dialect::operators(self.dialect)
            }
        }
    }

    fn unary(&mut self) -> Parsed {
        let start = self.at;
        let operator = match self.peek() {
            Some('-') => Some(Unary::Negate),
            Some('+') => None,
            Some('!') => Some(Unary::Not),
            Some('~') if self.dialect.reads_pspice_models() => Some(Unary::Not),
            _ => return self.power(),
        };
        self.advance(1);
        let mut operand = self.nested(Self::unary)?;
        if operator == Some(Unary::Not) {
            operand = self.truth(operand);
        }
        let span = self.origin.span(start..start + 1);
        Ok(match operator {
            Some(operator) => self.push(NodeKind::Unary(operator, operand), span),
            None => operand,
        })
    }

    /// Powers group from the left. An exponent may have its own sign.
    fn power(&mut self) -> Parsed {
        let mut base = self.primary()?;
        loop {
            let start = self.at;
            // `^` is logical in some dialects.
            let has_caret = self.own_operators().is_empty();
            if !(self.take("**") || has_caret && self.take("^")) {
                return Ok(base);
            }
            let signed = matches!(self.peek(), Some('-' | '+' | '!'));
            let exponent = if signed { self.unary()? } else { self.primary()? };
            let span = self.origin.span(start..start + 1);
            base = self.push(NodeKind::Binary(dialect::power(self.dialect), base, exponent), span);
        }
    }

    fn primary(&mut self) -> Parsed {
        match self.peek() {
            Some('(') => self.enclosed('(', ")"),
            Some('{') => {
                let outside = std::mem::replace(&mut self.in_braces, true);
                let inside = self.enclosed('{', "}");
                self.in_braces = outside;
                inside
            }
            Some('\'') => self.enclosed('\'', "'"),
            Some('0'..='9' | '.') => self.number(),
            Some(c) if is_name_start(c) => self.name(),
            Some('"') if self.quotes_expressions() => self.enclosed('"', "\""),
            Some('"') => Err(self.error("text in double quotes is not an expression")),
            _ => Err(self.error("expected a number, a name or `(`")),
        }
    }

    /// Whether double quotes enclose an expression here.
    fn quotes_expressions(&self) -> bool {
        match self.dialect {
            Dialect::Hspice => true,
            Dialect::Ngspice | Dialect::NgspiceHs => self.in_braces,
            Dialect::Pspice | Dialect::Ltspice => false,
        }
    }

    fn enclosed(&mut self, open: char, close: &str) -> Parsed {
        self.advance(open.len_utf8());
        let inside = self.ternary()?;
        self.expect(close)?;
        Ok(inside)
    }

    fn number(&mut self) -> Parsed {
        let bytes = self.rest().as_bytes();
        let digits = |from: usize| {
            bytes[from..].iter().take_while(|b| b.is_ascii_digit() || **b == b'.').count()
        };
        let mut length = digits(0);
        // An exponent needs a digit; otherwise the `e` is a unit.
        if matches!(bytes.get(length), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(length + 1), Some(b'+' | b'-')));
            let first = length + 1 + sign;
            if bytes.get(first).is_some_and(u8::is_ascii_digit) {
                length = first + bytes[first..].iter().take_while(|b| b.is_ascii_digit()).count();
            }
        }
        // Take every letter and digit, so that `1k5` is one bad number.
        length += word_length(&self.rest()[length..]);
        let word = &self.rest()[..length];
        let span = self.origin.span(self.at..self.at + length);
        let value = self.dialect.parse_number(word).ok_or_else(|| {
            Diagnostic::error(code::BAD_NUMBER, format!("`{word}` is not a number"), span)
        })?;
        let is_plain =
            word.bytes().all(|b| b.is_ascii_digit()) && (word == "0" || !word.starts_with('0'));
        self.advance(length);
        Ok(self.push(NodeKind::Number { value, is_plain }, span))
    }

    fn name(&mut self) -> Parsed {
        let start = self.at;
        let length = word_length(self.rest());
        let name = self.rest()[..length].to_ascii_lowercase();
        let span = self.origin.span(start..start + length);
        self.advance(length);
        if let Some(device) = name.strip_prefix('@')
            && self.take("[")
        {
            let length = word_length(self.rest());
            let quantity = self.rest()[..length].to_ascii_lowercase();
            self.advance(length);
            self.expect("]")?;
            return Ok(self.push(NodeKind::Quantity(device.to_owned(), quantity), span));
        }
        if !self.take("(") {
            return Ok(self.push(NodeKind::Name(name), span));
        }
        if self.purpose == Purpose::Output
            && let Some(part) = self.part_of_probe(&name, span)?
        {
            return Ok(part);
        }
        match name.as_str() {
            "v" => {
                let first = self.circuit_name()?;
                let second = if self.take(",") { Some(self.circuit_name()?) } else { None };
                self.expect(")")?;
                Ok(self.push(NodeKind::Voltage(first, second), span))
            }
            "i" => {
                let element = self.circuit_name()?;
                self.expect(")")?;
                Ok(self.push(NodeKind::Current(element), span))
            }
            _ => {
                let arguments = self.arguments()?;
                Ok(self.push(NodeKind::Call(name, arguments), span))
            }
        }
    }

    /// The rest of `vdb(out)`, `vm(a,b)` or `ip(v1)`, if `name` begins one.
    fn part_of_probe(&mut self, name: &str, span: Span) -> Result<Option<NodeId>, Diagnostic> {
        let letters = name.strip_prefix(['v', 'i']);
        let Some(part) = letters.and_then(Unary::part_of_probe) else { return Ok(None) };
        let start = self.at;
        let first = self.circuit_name()?;
        if name == "im" && self.peek() == Some('(') {
            // `im(v(a))` is the imaginary part, but `im(v1)` the magnitude.
            self.at = start;
            return Ok(None);
        }
        let probe = if name.starts_with('i') {
            NodeKind::Current(first)
        } else {
            let second = if self.take(",") { Some(self.circuit_name()?) } else { None };
            NodeKind::Voltage(first, second)
        };
        self.expect(")")?;
        let probe = self.push(probe, span);
        Ok(Some(self.push(NodeKind::Unary(part, probe), span)))
    }

    fn arguments(&mut self) -> Result<Vec<NodeId>, Diagnostic> {
        let mut arguments = Vec::new();
        if self.take(")") {
            return Ok(arguments);
        }
        loop {
            arguments.push(self.ternary()?);
            if !self.take(",") {
                self.expect(")")?;
                return Ok(arguments);
            }
        }
    }

    /// A node or element name, which may contain almost any character.
    fn circuit_name(&mut self) -> Result<String, Diagnostic> {
        let ends = |c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '{' | '}' | '\'');
        let length = self.rest().find(ends).unwrap_or(self.rest().len());
        if length == 0 {
            return Err(self.error("expected the name of a node or element"));
        }
        let name = self.rest()[..length].to_ascii_lowercase();
        self.advance(length);
        Ok(name)
    }

    fn nested(&mut self, parse: impl FnOnce(&mut Self) -> Parsed) -> Parsed {
        if self.nesting == MAX_NESTING {
            let message = format!("this expression nests more than {MAX_NESTING} levels deep");
            return Err(Diagnostic::error(code::TOO_COMPLEX, message, self.here()));
        }
        self.nesting += 1;
        let parsed = parse(self);
        self.nesting -= 1;
        parsed
    }

    fn push(&mut self, kind: NodeKind, span: Span) -> NodeId {
        self.nodes.push(Node { kind, span });
        self.nodes.len() - 1
    }

    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn skip_space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn advance(&mut self, length: usize) {
        self.at += length;
        self.skip_space();
    }

    fn take(&mut self, symbol: &str) -> bool {
        let found = self.rest().starts_with(symbol);
        if found {
            self.advance(symbol.len());
        }
        found
    }

    fn expect(&mut self, symbol: &str) -> Result<(), Diagnostic> {
        if self.take(symbol) { Ok(()) } else { Err(self.error(&format!("expected `{symbol}`"))) }
    }

    fn here(&self) -> Span {
        let length = self.peek().map_or(0, char::len_utf8);
        self.origin.span(self.at..self.at + length)
    }

    fn error(&self, expected: &str) -> Diagnostic {
        let found = match self.peek() {
            Some(c) => format!("{expected}, found `{c}`"),
            None => format!("{expected}, but the expression ends here"),
        };
        let error = Diagnostic::error(code::EXPRESSION_SYNTAX, found, self.here());
        dialect::with_hint(error, self.peek(), self.dialect)
    }
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '_' | '@' | '#' | '$')
}

/// The length of the letters, digits and name symbols at the start of `text`.
fn word_length(text: &str) -> usize {
    let in_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '#' | '$' | '@');
    text.find(|c| !in_word(c)).unwrap_or(text.len())
}
