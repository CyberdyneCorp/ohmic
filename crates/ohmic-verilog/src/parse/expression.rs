//! Expressions.

use ohmic_veriloga::text::Kind;
use ohmic_veriloga::{Place, Problem, code};

use super::Parser;
use crate::limits::HEIGHT;
use crate::number::{Literal, parse as parse_number};
use crate::problem::Checked;
use crate::tree::{Binary, Choice, Expr, ExprKind, Unary, Word};

/// The binary operators with their rank; one of a higher rank binds first.
const OPERATORS: [(&str, Binary, u8); 27] = [
    ("||", Binary::OrElse, 1),
    ("&&", Binary::AndAlso, 2),
    ("|", Binary::Or, 3),
    ("^", Binary::Xor, 4),
    ("~^", Binary::Xnor, 4),
    ("^~", Binary::Xnor, 4),
    ("&", Binary::And, 5),
    ("==", Binary::Equal, 6),
    ("!=", Binary::NotEqual, 6),
    ("===", Binary::Same, 6),
    ("!==", Binary::NotSame, 6),
    ("==?", Binary::Fits, 6),
    ("!=?", Binary::FitsNot, 6),
    ("<", Binary::Less, 7),
    ("<=", Binary::LessEqual, 7),
    (">", Binary::Greater, 7),
    (">=", Binary::GreaterEqual, 7),
    ("<<", Binary::ShiftLeft, 8),
    ("<<<", Binary::ShiftLeft, 8),
    (">>", Binary::ShiftRight, 8),
    (">>>", Binary::ShiftRightSigned, 8),
    ("+", Binary::Add, 9),
    ("-", Binary::Subtract, 9),
    ("*", Binary::Multiply, 10),
    ("/", Binary::Divide, 10),
    ("%", Binary::Remainder, 10),
    ("**", Binary::Power, 11),
];

/// The rank of `<` and its relatives.
const COMPARED: u8 = 7;

const UNARY: [(&str, Unary); 11] = [
    ("+", Unary::Plus),
    ("-", Unary::Minus),
    ("!", Unary::Not),
    ("~", Unary::Invert),
    ("&", Unary::And),
    ("~&", Unary::Nand),
    ("|", Unary::Or),
    ("~|", Unary::Nor),
    ("^", Unary::Xor),
    ("~^", Unary::Xnor),
    ("^~", Unary::Xnor),
];

impl Parser {
    /// Puts an expression together, unless it is too deep.
    pub(super) fn node(&self, kind: ExprKind, place: Place, below: u16) -> Checked<Expr> {
        if below >= HEIGHT {
            let message = format!("this expression has more than {HEIGHT} operators in a row");
            return Err(Problem::error(code::TOO_LARGE, place, message)
                .with_help("split it with the help of a variable")
                .into());
        }
        Ok(Expr { kind, place: place.to(self.last_place()), height: below + 1 })
    }

    pub(super) fn expression(&mut self) -> Checked<Expr> {
        self.nested(|parser| {
            let start = parser.place();
            let condition = parser.binary(0)?;
            if !parser.accept("?") {
                return if parser.is_system {
                    parser.implied(condition, start)
                } else {
                    Ok(condition)
                };
            }
            parser.attributes()?;
            let yes = parser.expression()?;
            parser.expect(":")?;
            let no = parser.expression()?;
            let below = condition.height.max(yes.height).max(no.height);
            parser.node(ExprKind::Conditional(Box::new([condition, yes, no])), start, below)
        })
    }

    /// Operators of at least the rank `least`.
    fn binary(&mut self, least: u8) -> Checked<Expr> {
        let start = self.place();
        let mut left = self.unary()?;
        loop {
            if self.is_system && least <= COMPARED && self.is_word("inside") {
                left = self.inside_set(left, start)?;
                continue;
            }
            if self.is_system && self.is_word("matches") {
                return self.unsupported();
            }
            // `+:` and `-:` belong to a range.
            let Kind::Sign(sign) = self.kind() else { return Ok(left) };
            let found = OPERATORS.iter().find(|(text, _, rank)| text == sign && *rank >= least);
            let is_range = matches!(*sign, "+" | "-") && self.is_sign_ahead(1, ":");
            let Some((_, operator, rank)) = found.filter(|_| !is_range) else { return Ok(left) };
            self.at += 1;
            self.attributes()?;
            let right = self.binary(rank + 1)?;
            let below = left.height.max(right.height);
            left = self.node(ExprKind::Binary(*operator, Box::new([left, right])), start, below)?;
        }
    }

    fn unary(&mut self) -> Checked<Expr> {
        let start = self.place();
        let Kind::Sign(sign) = self.kind() else { return self.primary() };
        let Some((_, operator)) = UNARY.iter().find(|(text, _)| text == sign) else {
            return self.primary();
        };
        self.at += 1;
        self.attributes()?;
        let operand = self.nested(Self::unary)?;
        let below = operand.height;
        self.node(ExprKind::Unary(*operator, Box::new(operand)), start, below)
    }

    fn primary(&mut self) -> Checked<Expr> {
        if self.is_system { self.system_primary() } else { self.plain_primary() }
    }

    pub(super) fn plain_primary(&mut self) -> Checked<Expr> {
        if let Some(probe) = self.probe()? {
            return Ok(probe);
        }
        let place = self.place();
        match self.kind().clone() {
            Kind::Number(text) => self.number(&text),
            Kind::Text(text) => {
                self.at += 1;
                self.node(ExprKind::Text(text), place, 0)
            }
            Kind::System(text) => {
                self.at += 1;
                let arguments = if self.is_sign("(") { self.arguments()? } else { Vec::new() };
                let below = highest(&arguments);
                self.node(ExprKind::System(Word { text, place }, arguments), place, below)
            }
            Kind::Sign("(") => {
                self.at += 1;
                let inner = self.typical()?;
                if self.is_system && self.is_sign("=") {
                    let what = "an assignment inside an expression";
                    return Err(Problem::unsupported(self.place(), what)
                        .with_help("write it as a statement of its own")
                        .into());
                }
                self.expect(")")?;
                Ok(inner)
            }
            Kind::Sign("{") => self.concat(),
            Kind::Word(_) | Kind::Escaped(_) => {
                let word = self.path()?;
                if self.is_sign("(") {
                    let arguments = self.arguments()?;
                    let below = highest(&arguments);
                    return self.node(ExprKind::Call(word, arguments), place, below);
                }
                self.choices(word)
            }
            _ => Err(self.expected("an expression")),
        }
    }

    /// A number. A width can come from a macro, and is then a token of its own.
    pub(super) fn number(&mut self, text: &str) -> Checked<Expr> {
        let place = self.place();
        self.at += 1;
        let mut text = text.to_owned();
        if let Kind::Number(digits) = self.kind()
            && digits.starts_with('\'')
            && !text.contains('\'')
        {
            text.push_str(digits);
            self.at += 1;
        }
        let scaled = self.known.as_ref().and_then(|_| scaled(&text)).map(Ok);
        let literal = scaled
            .unwrap_or_else(|| parse_number(&text))
            .map_err(|message| Problem::error(code::BAD_TEXT, place, message))?;
        self.node(ExprKind::Number(literal), place, 0)
    }

    /// A number or a name alone, as a delay may be. What follows in parentheses is no argument.
    pub(super) fn simple_value(&mut self) -> Checked<Expr> {
        if let Kind::Number(text) = self.kind().clone() {
            return if self.is_system { self.system_operand() } else { self.number(&text) };
        }
        let word = if self.is_system { self.scoped_name()? } else { self.name()? };
        let place = word.place;
        self.node(ExprKind::Name(word, Vec::new()), place, 0)
    }

    /// An expression, or the middle one of `minimum:typical:maximum`.
    pub(super) fn typical(&mut self) -> Checked<Expr> {
        let first = self.expression()?;
        if !self.accept(":") {
            return Ok(first);
        }
        let typical = self.expression()?;
        self.expect(":")?;
        self.expression()?;
        Ok(typical)
    }

    /// Arguments in parentheses, at least one.
    fn arguments(&mut self) -> Checked<Vec<Expr>> {
        self.expect("(")?;
        let arguments = self.list(Self::expression)?;
        self.expect(")")?;
        Ok(arguments)
    }

    /// `{a, b}` or `{n{a, b}}`.
    pub(super) fn concat(&mut self) -> Checked<Expr> {
        let place = self.place();
        self.expect("{")?;
        if self.is_system && self.accept("}") {
            return self.node(ExprKind::Concat(Vec::new()), place, 0);
        }
        let first = self.expression()?;
        if self.accept("{") {
            let parts = self.list(Self::expression)?;
            self.expect("}")?;
            self.expect("}")?;
            let below = highest(&parts).max(first.height);
            return self.node(ExprKind::Repeat(Box::new(first), parts), place, below);
        }
        let mut parts = vec![first];
        while self.accept(",") {
            parts.push(self.expression()?);
        }
        self.expect("}")?;
        let below = highest(&parts);
        self.node(ExprKind::Concat(parts), place, below)
    }

    /// Skips `:`, `+:` or `-:`, and returns its first character.
    pub(super) fn range_mark(&mut self) -> Option<char> {
        if self.accept(":") {
            return Some(':');
        }
        let mark = if self.is_sign("+") { '+' } else { '-' };
        if !(self.is_sign("+") || self.is_sign("-")) || !self.is_sign_ahead(1, ":") {
            return None;
        }
        self.at += 2;
        Some(mark)
    }

    /// The brackets after a name.
    pub(super) fn choices(&mut self, word: Word) -> Checked<Expr> {
        self.note_use(&word);
        let place = word.place;
        let mut choices = Vec::new();
        let mut below = 0;
        while self.accept("[") {
            let first = self.expression()?;
            below = below.max(first.height);
            let choice = match self.range_mark() {
                Some(mark) => {
                    let second = self.expression()?;
                    below = below.max(second.height);
                    match mark {
                        ':' => Choice::Range(first, second),
                        '+' => Choice::Up(first, second),
                        _ => Choice::Down(first, second),
                    }
                }
                None => Choice::One(first),
            };
            choices.push(choice);
            self.expect("]")?;
        }
        self.node(ExprKind::Name(word, choices), place, below)
    }

    /// What an assignment can change: a name with its choices, or several in braces.
    pub(super) fn target(&mut self) -> Checked<Expr> {
        if self.is_system {
            return self.system_target();
        }
        if self.is_sign("{") {
            return self.nested(Self::concat);
        }
        let word = self.path()?;
        self.choices(word)
    }
}

/// A number with a scale factor, as `1.5u`, which only Verilog-AMS has.
fn scaled(text: &str) -> Option<Literal> {
    const FACTORS: [(char, i32); 11] = [
        ('T', 12),
        ('G', 9),
        ('M', 6),
        ('K', 3),
        ('k', 3),
        ('m', -3),
        ('u', -6),
        ('n', -9),
        ('p', -12),
        ('f', -15),
        ('a', -18),
    ];
    let last = text.chars().next_back()?;
    let (_, power) = FACTORS.iter().find(|(letter, _)| *letter == last)?;
    let digits = text[..text.len() - 1].replace('_', "");
    if !digits.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    // Read as one number, so that `1n` is the nearest one to 1e-9.
    format!("{digits}e{power}").parse().ok().map(Literal::Real)
}

pub(super) fn highest(list: &[Expr]) -> u16 {
    list.iter().map(|expr| expr.height).max().unwrap_or(0)
}
