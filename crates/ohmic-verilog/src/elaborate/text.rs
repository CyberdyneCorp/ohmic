//! `string` and its methods, IEEE 1800-2017, 6.16, and `$sformatf`.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::data::Data;
use super::scope::{Extent, Role, ScopeId};
use crate::bits::Bits;
use crate::design::{ExprId, Format, Message, Node, Op, Piece, Shown, Style};
use crate::number::INTEGER;
use crate::pooled::{Match, NUMBER_WIDTH, Pooled};
use crate::problem::Checked;
use crate::tree::{Binary, Cast, Expr, ExprKind, Unary, Word};

impl Data {
    /// `int`
    pub(super) fn int() -> Self {
        let extent = Some(Extent { left: i64::from(INTEGER) - 1, right: 0 });
        Self::Bits { extent, signed: true, settles: true }
    }

    /// `byte`
    pub(super) fn byte() -> Self {
        Self::Bits { extent: Some(Extent { left: 7, right: 0 }), signed: true, settles: true }
    }
}

/// The type of what a method of a text gives, if there is such a method.
pub(super) fn method_of_text(name: &str) -> Option<Data> {
    Some(match name {
        "len" | "compare" | "icompare" | "atoi" | "atohex" | "atooct" | "atobin" => Data::int(),
        "getc" => Data::byte(),
        "toupper" | "tolower" | "substr" => Data::Text,
        "atoreal" => Data::Real,
        _ => return None,
    })
}

impl Elaborator<'_> {
    /// Adds a node about something in the pool.
    pub(super) fn pooled(
        &mut self,
        op: Pooled,
        operands: Vec<ExprId>,
        (width, signed): (u32, bool),
        place: Place,
    ) -> Checked<ExprId> {
        self.count(operands.len() / 4, place)?;
        self.node(Node::Pooled(Box::new(op), operands.into()), width, signed, place)
    }

    fn as_text(&mut self, id: ExprId) -> ExprId {
        self.design.exprs[id.index()].is_text = true;
        id
    }

    fn text_node(&mut self, op: Pooled, operands: Vec<ExprId>, place: Place) -> Checked<ExprId> {
        let id = self.pooled(op, operands, (NUMBER_WIDTH, false), place)?;
        Ok(self.as_text(id))
    }

    /// Whether an expression has the type `string`. A text in quotes alone has none.
    pub(super) fn is_text(&mut self, scope: ScopeId, expr: &Expr) -> Checked<bool> {
        if matches!(expr.kind, ExprKind::Number(_) | ExprKind::Text(_)) {
            return Ok(false);
        }
        Ok(self.kind_of(scope, expr)?.as_deref() == Some(&Data::Text))
    }

    /// The characters of a value: a text, or a vector.
    pub(super) fn characters(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        if self.is_text(scope, expr)? { self.text(scope, expr) } else { self.alone(scope, expr) }
    }

    /// The value of an expression as a `string`.
    pub(super) fn text(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        self.inside(expr.place, |this| this.text_inside(scope, expr))
    }

    fn text_inside(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        let place = expr.place;
        match &expr.kind {
            ExprKind::Text(text) => return self.literal_text(text, place),
            ExprKind::Concat(parts) => return self.joined_texts(scope, parts, place),
            ExprKind::Repeat(count, parts) => {
                let count = self.alone(scope, count)?;
                let part = self.joined_texts(scope, parts, place)?;
                return self.text_node(Pooled::Repeat, vec![part, count], place);
            }
            ExprKind::Conditional(parts) => {
                let condition = self.condition(scope, &parts[0])?;
                let (yes, no) = (self.text(scope, &parts[1])?, self.text(scope, &parts[2])?);
                let node = Node::Conditional([condition, yes, no]);
                let id = self.node(node, NUMBER_WIDTH, false, place)?;
                return Ok(self.as_text(id));
            }
            ExprKind::System(word, arguments) if is_format(&word.text) => {
                return self.formatted_text(scope, word, arguments, place);
            }
            ExprKind::Cast(Cast::To(_), value) if self.is_text(scope, expr)? => {
                return self.cast_to_text(scope, value, place);
            }
            _ => {}
        }
        if self.is_text(scope, expr)? {
            let id = self.raw(scope, expr)?;
            return Ok(self.as_text(id));
        }
        // The name of a member is a vector elsewhere.
        if self.is_name(scope, expr)? {
            let value = self.alone(scope, expr)?;
            return self.text_node(Pooled::Characters, vec![value], place);
        }
        let message = "a string belongs here, and this is none";
        Err(Problem::error(code::WRONG_TYPE, place, message)
            .with_help("`string'(value)` makes characters of bits, and `$sformatf` writes a number")
            .into())
    }

    fn literal_text(&mut self, text: &str, place: Place) -> Checked<ExprId> {
        self.count_text(text.len(), place)?;
        let number = self.design.texts.enter(text.as_bytes());
        let id = self.constant(Bits::number(NUMBER_WIDTH, number), false, place)?;
        Ok(self.as_text(id))
    }

    /// `string'(value)`
    fn cast_to_text(&mut self, scope: ScopeId, value: &Expr, place: Place) -> Checked<ExprId> {
        if matches!(value.kind, ExprKind::Text(_)) || self.is_text(scope, value)? {
            return self.text(scope, value);
        }
        let value = self.alone(scope, value)?;
        self.text_node(Pooled::Characters, vec![value], place)
    }

    /// `{a, b}`
    fn joined_texts(&mut self, scope: ScopeId, parts: &[Expr], place: Place) -> Checked<ExprId> {
        let parts = parts.iter().map(|part| self.text(scope, part));
        let parts = parts.collect::<Checked<Vec<ExprId>>>()?;
        self.text_node(Pooled::Join, parts, place)
    }

    /// `$sformatf(...)`
    fn formatted_text(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        let mut pieces = Vec::new();
        let Some(first) = arguments.first() else {
            let message = format!("`{}` needs a format", word.text);
            return Err(Problem::error(code::BAD_ARGUMENTS, word.place, message).into());
        };
        if arguments.len() > 1 && !matches!(first.kind, ExprKind::Text(_)) {
            let what = "a format that is no text in quotes";
            return Err(Problem::unsupported(first.place, what).into());
        }
        let arguments: Vec<Option<Expr>> = arguments.iter().cloned().map(Some).collect();
        self.pieces(scope, Style::Decimal, &arguments, &mut pieces)?;
        let message = Message { pieces, ends_line: false, waits: false, to: None };
        self.text_node(Pooled::Format(Arc::new(message)), Vec::new(), place)
    }

    /// Two operands of which one is a text.
    pub(super) fn text_comparison(
        &mut self,
        scope: ScopeId,
        operator: Binary,
        operands: &[Expr; 2],
        place: Place,
    ) -> Checked<Option<ExprId>> {
        if !self.around.is_system
            || !(self.is_text(scope, &operands[0])? || self.is_text(scope, &operands[1])?)
        {
            return Ok(None);
        }
        let (a, b) = (self.text(scope, &operands[0])?, self.text(scope, &operands[1])?);
        let operator = match operator {
            // Equal texts have one number.
            Binary::Equal | Binary::Same => Binary::Equal,
            Binary::NotEqual | Binary::NotSame => Binary::NotEqual,
            Binary::Less | Binary::LessEqual | Binary::Greater | Binary::GreaterEqual => {
                let whole = (INTEGER, true);
                let order = self.pooled(Pooled::Order(false), vec![a, b], whole, place)?;
                let zero = self.constant(Bits::zero(INTEGER), true, place)?;
                return self.binary(operator, order, zero, true, place).map(Some);
            }
            _ => {
                let message = "this operator does not compare strings";
                return Err(Problem::error(code::WRONG_TYPE, place, message).into());
            }
        };
        self.binary(operator, a, b, false, place).map(Some)
    }

    /// The value of a method of a text.
    pub(super) fn text_method(
        &mut self,
        scope: ScopeId,
        base: &Expr,
        name: &Word,
        arguments: &[Expr],
    ) -> Checked<ExprId> {
        let place = name.place;
        let own = self.text(scope, base)?;
        let whole = (INTEGER, true);
        let count = match &*name.text {
            "compare" | "icompare" | "getc" => 1,
            "substr" => 2,
            _ => 0,
        };
        if arguments.len() != count {
            let message = format!("`{}` takes {count} arguments", name.text);
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        let op = match &*name.text {
            "len" => return self.pooled(Pooled::Length, vec![own], whole, place),
            "compare" | "icompare" => {
                let other = self.text(scope, &arguments[0])?;
                let op = Pooled::Order(&*name.text == "icompare");
                return self.pooled(op, vec![own, other], whole, place);
            }
            "getc" => {
                let mut choices = vec![crate::tree::Choice::One(arguments[0].clone())];
                let ExprKind::Name(word, before) = &base.kind else {
                    let what = "`getc` of something that is no variable";
                    return Err(Problem::unsupported(place, what).into());
                };
                choices.splice(0..0, before.iter().cloned());
                return self.read_part(scope, word, &choices, place);
            }
            "atoreal" => return self.pooled(Pooled::Real, vec![own], (64, true), place),
            "atoi" | "atohex" | "atooct" | "atobin" => {
                let base = match &*name.text {
                    "atohex" => 16,
                    "atooct" => 8,
                    "atobin" => 2,
                    _ => 10,
                };
                return self.pooled(Pooled::Whole(base), vec![own], whole, place);
            }
            "toupper" => Pooled::Upper,
            "tolower" => Pooled::Lower,
            _ => {
                let (from, to) =
                    (self.alone(scope, &arguments[0])?, self.alone(scope, &arguments[1])?);
                return self.text_node(Pooled::Between, vec![own, from, to], place);
            }
        };
        self.text_node(op, vec![own], place)
    }

    /// A method that changes a text, as a statement. Returns whether it is one.
    pub(super) fn changed_text(
        &mut self,
        scope: ScopeId,
        base: &Expr,
        name: &Word,
        arguments: &[Expr],
    ) -> Checked<bool> {
        let place = name.place;
        let style = match &*name.text {
            "putc" => None,
            "itoa" => Some(Style::Decimal),
            "hextoa" => Some(Style::Hexadecimal),
            "octtoa" => Some(Style::Octal),
            "bintoa" => Some(Style::Binary),
            "realtoa" => Some(Style::Real('g')),
            _ => return Ok(false),
        };
        let count = if style.is_some() { 1 } else { 2 };
        if arguments.len() != count {
            let message = format!("`{}` takes {count} arguments", name.text);
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        let Some(style) = style else {
            let ExprKind::Name(word, before) = &base.kind else {
                return Err(Self::wrong_kind(place, "this", "a variable"));
            };
            let mut choices = before.clone();
            choices.push(crate::tree::Choice::One(arguments[0].clone()));
            let kind = ExprKind::Name(word.clone(), choices);
            let target = Expr { kind, ..base.clone() };
            let target_bits = self.target(scope, &target, Role::Variable)?;
            let value = self.value_for(scope, &target, &target_bits, &arguments[1])?;
            self.push(Op::Assign(Box::new(target_bits), value), place)?;
            return Ok(true);
        };
        let target = self.text_target(scope, base)?;
        let shown = if matches!(style, Style::Real(_)) {
            Shown::Real(self.real(scope, &arguments[0])?)
        } else {
            Shown::Vector(self.alone(scope, &arguments[0])?)
        };
        let format = Format { width: Some(0), ..Format::plain(style) };
        let pieces = vec![Piece::Value(shown, format)];
        let message = Message { pieces, ends_line: false, waits: false, to: None };
        self.push(Op::Format(Box::new(target), Arc::new(message)), place)?;
        Ok(true)
    }

    /// The characters behind a constant number.
    pub(super) fn characters_of(&self, bits: &Bits) -> Arc<[u8]> {
        self.evaluator.characters(&self.design, bits)
    }

    /// The same constant with numbers of the design, which hold for every machine.
    pub(super) fn lasting(&mut self, data: &Data, bits: Bits, place: Place) -> Checked<Bits> {
        match data {
            Data::Text => {
                let text = self.characters_of(&bits);
                self.count_text(text.len(), place)?;
                Ok(Bits::number(NUMBER_WIDTH, self.design.texts.enter(&text)))
            }
            Data::List { .. } | Data::Map { .. } if bits.is_true() == Some(true) => {
                let what = format!("a constant that is {}", data.name());
                Err(Problem::unsupported(place, what).into())
            }
            Data::Array { element, .. } if element.is_pooled() => {
                let width = element.width() as u32;
                let mut all = bits.clone();
                for start in (0..bits.width()).step_by(width as usize) {
                    all.insert(start, &self.lasting(element, bits.extract(start, width), place)?);
                }
                Ok(all)
            }
            Data::Record(members) if data.is_pooled() => {
                let mut all = bits.clone();
                for field in &members.fields {
                    let part = bits.extract(field.start, field.data.width() as u32);
                    all.insert(field.start, &self.lasting(&field.data, part, place)?);
                }
                Ok(all)
            }
            _ => Ok(bits),
        }
    }

    /// Lists differ if one of their elements does, wherever they lie.
    pub(super) fn whole_comparison(
        &mut self,
        operator: Binary,
        (a, b): (ExprId, ExprId),
        data: &Arc<Data>,
        place: Place,
    ) -> Checked<ExprId> {
        if !data.is_pooled() {
            return self.binary(operator, a, b, false, place);
        }
        let is_exact = matches!(operator, Binary::Same | Binary::NotSame);
        let mode = if is_exact { Match::Exact } else { Match::Known };
        let same = self.pooled(Pooled::Same(data.clone(), mode), vec![a, b], (1, false), place)?;
        if matches!(operator, Binary::NotEqual | Binary::NotSame) {
            return self.unary(Unary::Not, same, place);
        }
        Ok(same)
    }
}

/// Whether a function writes a text with a format.
pub(super) fn is_format(name: &str) -> bool {
    matches!(name, "$sformatf" | "$psprintf")
}
