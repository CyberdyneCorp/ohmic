//! Expressions that only SystemVerilog has, IEEE 1800-2017, chapters 10 and 11.

use std::sync::Arc;

use ohmic_veriloga::text::Kind;
use ohmic_veriloga::{Place, Problem, code};

use super::Parser;
use super::expression::highest;
use crate::bits::Bit;
use crate::problem::Checked;
use crate::tree::{Binary, Cast, Choice, Expr, ExprKind, Key, Pattern, Stream, Unary, Word};

/// Reads `10ns` or `1.5us`: a number and the power of ten of its unit.
fn time(text: &str) -> Option<(f64, i32)> {
    let units = [("ms", -3), ("us", -6), ("ns", -9), ("ps", -12), ("fs", -15), ("s", 0)];
    let (digits, power) =
        units.into_iter().find_map(|(unit, power)| Some((text.strip_suffix(unit)?, power)))?;
    let is_number = digits.starts_with(|c: char| c.is_ascii_digit())
        && digits.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '_'));
    let value = digits.replace('_', "").parse().ok().filter(|_| is_number)?;
    Some((value, power))
}

const fn fill(text: &str) -> Option<Bit> {
    match text.as_bytes() {
        [b'\'', b'0'] => Some(Bit::Zero),
        [b'\'', b'1'] => Some(Bit::One),
        [b'\'', b'x' | b'X'] => Some(Bit::Unknown),
        [b'\'', b'z' | b'Z'] => Some(Bit::Open),
        _ => None,
    }
}

impl Parser {
    /// `a -> b` and `a <-> b` for truth values, behind their left side.
    pub(super) fn implied(&mut self, left: Expr, start: Place) -> Checked<Expr> {
        let is_both = self.is_sign("<->");
        if !is_both && !self.is_sign("->") {
            return Ok(left);
        }
        self.at += 1;
        let right = self.expression()?;
        let below = left.height.max(right.height) + 1;
        let not = |parser: &Self, value: Expr| {
            let height = value.height;
            parser.node(ExprKind::Unary(Unary::Not, Box::new(value)), start, height)
        };
        let left = not(self, left)?;
        let kind = if is_both {
            ExprKind::Binary(Binary::Equal, Box::new([left, not(self, right)?]))
        } else {
            ExprKind::Binary(Binary::OrElse, Box::new([left, right]))
        };
        self.node(kind, start, below)
    }

    /// `inside {a, [b:c]}` behind a value.
    pub(super) fn inside_set(&mut self, value: Expr, start: Place) -> Checked<Expr> {
        self.at += 1;
        self.expect("{")?;
        let set = self.list(Self::set_member)?;
        self.expect("}")?;
        let below = set.iter().map(Choice::height).max().unwrap_or(0).max(value.height);
        self.node(ExprKind::Inside(Box::new(value), set), start, below)
    }

    /// A value, or a range of them.
    pub(super) fn set_member(&mut self) -> Checked<Choice> {
        if !self.accept("[") {
            return self.expression().map(Choice::One);
        }
        let (low, _) = (self.set_end()?, self.expect(":")?);
        let high = self.set_end()?;
        self.expect("]")?;
        Ok(Choice::Range(low, high))
    }

    /// The end of a range. `$` is the least or the greatest value there is.
    fn set_end(&mut self) -> Checked<Expr> {
        if matches!(self.kind(), Kind::Sign("$")) {
            return self.unsupported();
        }
        self.expression()
    }

    /// The beginning of an expression.
    pub(super) fn system_primary(&mut self) -> Checked<Expr> {
        let place = self.place();
        let first = self.system_operand()?;
        if self.is_sign("'(") {
            return self.cast(Cast::To(Box::new(first)), place);
        }
        if self.is_sign("++") || self.is_sign("--") {
            let what = format!("`{}` inside an expression", super::written(self.kind()));
            return Err(Problem::unsupported(self.place(), what)
                .with_help("write it as a statement of its own")
                .into());
        }
        Ok(first)
    }

    pub(super) fn system_operand(&mut self) -> Checked<Expr> {
        let place = self.place();
        match self.kind().clone() {
            Kind::Number(text) => {
                let kind = match (fill(&text), time(&text)) {
                    (Some(bit), _) => ExprKind::Fill(bit),
                    (_, Some((value, power))) => ExprKind::Time(value, power),
                    _ => return self.number(&text),
                };
                self.at += 1;
                self.node(kind, place, 0)
            }
            Kind::Sign("'{") => self.pattern(None),
            Kind::Sign("$") => {
                self.at += 1;
                self.node(ExprKind::Last, place, 0)
            }
            Kind::Word(word) if &*word == "new" && self.is_sign_ahead(1, "[") => self.new_array(),
            Kind::Sign("{") if self.is_sign_ahead(1, "<<") || self.is_sign_ahead(1, ">>") => {
                self.stream()
            }
            Kind::Word(word) if &*word == "new" => {
                self.at += 1;
                let arguments = if self.is_sign("(") { self.call_arguments()? } else { Vec::new() };
                let below = highest(&arguments);
                self.node(ExprKind::Create(arguments), place, below)
            }
            Kind::Word(word) if &*word == "null" => {
                self.at += 1;
                self.node(ExprKind::Null, place, 0)
            }
            Kind::Word(word) if matches!(&*word, "signed" | "unsigned") => {
                self.at += 1;
                self.cast(Cast::Signed(&*word == "signed"), place)
            }
            Kind::Word(word) if &*word == "const" && self.is_sign_ahead(1, "'(") => {
                self.at += 2;
                let value = self.expression()?;
                self.expect(")")?;
                Ok(value)
            }
            Kind::Word(_) if self.is_type_word() => {
                let kind = ExprKind::Type(Arc::new(self.data_type()?));
                self.node(kind, place, 0)
            }
            Kind::System(text) if &*text != "$unit" => {
                self.at += 1;
                let arguments = if self.is_sign("(") { self.call_arguments()? } else { Vec::new() };
                let below = highest(&arguments);
                self.node(ExprKind::System(Word { text, place }, arguments), place, below)
            }
            Kind::Word(_) | Kind::Escaped(_) | Kind::System(_) => self.named_value(),
            _ => self.plain_primary(),
        }
    }

    /// `new[count](old)`
    fn new_array(&mut self) -> Checked<Expr> {
        let place = self.place();
        self.at += 2;
        let count = self.expression()?;
        self.expect("]")?;
        let old = if self.accept("(") {
            let old = self.expression()?;
            self.expect(")")?;
            Some(Box::new(old))
        } else {
            None
        };
        let below = old.as_ref().map_or(0, |old| old.height).max(count.height);
        self.node(ExprKind::New(Box::new(count), old), place, below)
    }

    /// `kind'(value)`, from the parenthesis on.
    fn cast(&mut self, to: Cast, place: Place) -> Checked<Expr> {
        self.expect("'(")?;
        let value = self.expression()?;
        self.expect(")")?;
        let below = value.height;
        self.node(ExprKind::Cast(to, Box::new(value)), place, below)
    }

    /// A name with brackets and points, or a call.
    pub(super) fn named_value(&mut self) -> Checked<Expr> {
        let word = self.scoped_name()?;
        let place = word.place;
        if self.is_sign("(") {
            let arguments = self.call_arguments()?;
            if self.is_sign(".") {
                let what = format!("a member or method of what `{}` returns", word.text);
                return Err(Problem::unsupported(self.place(), what)
                    .with_help("use a variable in between")
                    .into());
            }
            let below = highest(&arguments);
            return self.node(ExprKind::Call(word, arguments), place, below);
        }
        let (mut choices, mut below) = (Vec::new(), 0);
        loop {
            if self.is_repetition(0) {
                break;
            } else if self.accept("[") {
                let choice = self.choice()?;
                below = below.max(choice.height());
                choices.push(choice);
            } else if self.is_sign(".") {
                self.at += 1;
                let field = self.part_name()?;
                if self.is_sign("(") || self.is_word("with") {
                    let base = self.node(ExprKind::Name(word, choices), place, below)?;
                    return self.methods(base, field);
                }
                choices.push(Choice::Field(field));
            } else {
                break;
            }
        }
        let value = self.node(ExprKind::Name(word, choices), place, below)?;
        if self.is_sign("'{") { self.pattern(Some(value)) } else { Ok(value) }
    }

    /// `state.next().name()`, from the first name of a method on.
    fn methods(&mut self, mut base: Expr, mut name: Word) -> Checked<Expr> {
        loop {
            let arguments = if self.is_sign("(") { self.call_arguments()? } else { Vec::new() };
            let (place, below) = (base.place, highest(&arguments).max(base.height));
            base = self.node(ExprKind::Method(Box::new(base), name, arguments), place, below)?;
            if self.accept_word("with") {
                self.expect("(")?;
                let with = self.nested(Self::expression)?;
                self.expect(")")?;
                let below = base.height.max(with.height);
                let kind = ExprKind::With(Box::new(base), Box::new(with));
                base = self.node(kind, place, below)?;
            }
            if !self.accept(".") {
                return Ok(base);
            }
            name = self.part_name()?;
        }
    }

    /// The name behind a point. Some methods have the name of a keyword.
    fn part_name(&mut self) -> Checked<Word> {
        if let Kind::Word(text) = self.kind().clone()
            && matches!(&*text, "and" | "or" | "xor" | "unique")
        {
            let place = self.place();
            self.at += 1;
            return Ok(Word { text, place });
        }
        match self.kind().clone() {
            Kind::Word(text) if self.is_reserved(&text) => self.name(),
            Kind::Word(text) | Kind::Escaped(text) => {
                let place = self.place();
                self.at += 1;
                Ok(Word { text, place })
            }
            _ => Err(self.expected("a name")),
        }
    }

    /// What stands in brackets, behind the first of them.
    fn choice(&mut self) -> Checked<Choice> {
        let first = self.expression()?;
        let choice = match self.range_mark() {
            None => Choice::One(first),
            Some(mark) => {
                let second = self.expression()?;
                match mark {
                    ':' => Choice::Range(first, second),
                    '+' => Choice::Up(first, second),
                    _ => Choice::Down(first, second),
                }
            }
        };
        self.expect("]")?;
        Ok(choice)
    }

    /// Arguments in parentheses, by their places or names. Some can be left out.
    pub(super) fn call_arguments(&mut self) -> Checked<Vec<Expr>> {
        self.expect("(")?;
        if self.accept(")") {
            return Ok(Vec::new());
        }
        let arguments = self.list(|parser| {
            let place = parser.place();
            if parser.is_sign(",") || parser.is_sign(")") {
                return parser.node(ExprKind::Argument(None, None), place, 0);
            }
            if !parser.accept(".") {
                return parser.expression();
            }
            let name = parser.name()?;
            parser.expect("(")?;
            let value = if parser.is_sign(")") { None } else { Some(parser.expression()?) };
            parser.expect(")")?;
            let below = value.as_ref().map_or(0, |value| value.height);
            parser.node(ExprKind::Argument(Some(name), value.map(Box::new)), place, below)
        })?;
        self.expect(")")?;
        Ok(arguments)
    }

    /// `'{a, b}`, `'{x: 1, default: 0}` or `'{4{a}}`, perhaps with its type in front.
    pub(super) fn pattern(&mut self, kind: Option<Expr>) -> Checked<Expr> {
        let place = kind.as_ref().map_or(self.place(), |kind| kind.place);
        self.expect("'{")?;
        let (mut items, mut count) = (Vec::new(), None);
        if self.accept("}") {
            let pattern = Arc::new(Pattern { kind, count, items });
            return self.node(ExprKind::Pattern(pattern), place, 0);
        }
        self.nested(|parser| {
            loop {
                if parser.accept_word("default") {
                    parser.expect(":")?;
                    items.push((Key::Default, parser.expression()?));
                } else {
                    let first = parser.expression()?;
                    if items.is_empty() && parser.accept("{") {
                        count = Some(first);
                        let list = parser.list(Self::expression)?;
                        items = list.into_iter().map(|value| (Key::Next, value)).collect();
                        return parser.expect("}");
                    }
                    if parser.accept(":") {
                        items.push((Key::Of(first), parser.expression()?));
                    } else {
                        items.push((Key::Next, first));
                    }
                }
                if !parser.accept(",") {
                    return Ok(());
                }
            }
        })?;
        self.expect("}")?;
        let below = items.iter().map(|(_, value)| value.height).max().unwrap_or(0);
        self.node(ExprKind::Pattern(Arc::new(Pattern { kind, count, items })), place, below)
    }

    /// `{<<8{a, b}}`
    pub(super) fn stream(&mut self) -> Checked<Expr> {
        let place = self.place();
        self.expect("{")?;
        let turns = self.is_sign("<<");
        self.at += 1;
        let slice = if self.is_sign("{") { None } else { Some(self.nested(Self::system_primary)?) };
        self.expect("{")?;
        let parts = self.nested(|parser| parser.list(Self::expression))?;
        self.expect("}")?;
        self.expect("}")?;
        if self.is_word("with") {
            return self.unsupported();
        }
        let below = highest(&parts);
        self.node(ExprKind::Stream(Arc::new(Stream { turns, slice, parts })), place, below)
    }

    /// What an assignment of SystemVerilog can change.
    pub(super) fn system_target(&mut self) -> Checked<Expr> {
        if self.is_sign("{") && !self.is_sign_ahead(1, "<<") && !self.is_sign_ahead(1, ">>") {
            return self.nested(Self::concat);
        }
        let value = self.nested(Self::system_operand)?;
        let fits =
            matches!(value.kind, ExprKind::Name(..) | ExprKind::Stream(_) | ExprKind::Pattern(_));
        if fits {
            return Ok(value);
        }
        let message = "only variables, their parts, and these in braces can be assigned to";
        Err(Problem::error(code::SYNTAX, value.place, message).into())
    }
}

impl Choice {
    fn height(&self) -> u16 {
        match self {
            Self::Field(_) => 0,
            Self::One(index) => index.height,
            Self::Range(a, b) | Self::Up(a, b) | Self::Down(a, b) => a.height.max(b.height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_has_a_unit() {
        assert_eq!(time("10ns"), Some((10.0, -9)));
        assert_eq!(time("1.5us"), Some((1.5, -6)));
        assert_eq!(time("2s"), Some((2.0, 0)));
        for wrong in ["ns", "1step", "8'hs", "10", "1e3ns"] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
    }
}
