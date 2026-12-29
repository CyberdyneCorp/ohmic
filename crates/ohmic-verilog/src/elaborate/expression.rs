//! Expressions with their widths and signs, by chapter 5 of the standard.
//!
//! An operand either has a width and sign of its own, or takes them from what is around it.
//! `size` finds what an expression would have alone, and `lower` writes it with what it gets.

use ohmic_veriloga::{Place, Problem, code};

use super::effect::{is_effect, is_urandom};
use super::property::is_sampled;
use super::real::{Goal, OPEN_NUMBER, UNKNOWN_NUMBER};
use super::scope::{ScopeId, Symbol};
use super::{Elaborator, Value};
use crate::bits::{Bit, Bits};
use crate::design::{ExprId, Node, RealOp};
use crate::limits::{WIDEST, WIDEST_PRODUCT};
use crate::number::{INTEGER, Literal};
use crate::operate;
use crate::problem::Checked;
use crate::tree::{Binary, Choice, Expr, ExprKind, Unary, Word};

/// The width and sign of an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Size {
    pub(super) width: u32,
    pub(super) signed: bool,
    /// Whether it is a real number, which has no width.
    pub(super) is_real: bool,
}

impl Size {
    pub(super) const BIT: Self = Self::plain(1);

    const fn plain(width: u32) -> Self {
        Self { width, signed: false, is_real: false }
    }

    const fn vector(width: u32, signed: bool) -> Self {
        Self { width, signed, is_real: false }
    }

    pub(super) const REAL: Self = Self { width: INTEGER, signed: true, is_real: true };

    /// The size for two operands that belong together.
    pub(super) fn with(self, other: Self) -> Self {
        Self {
            width: self.width.max(other.width),
            signed: self.signed && other.signed,
            is_real: self.is_real || other.is_real,
        }
    }
}

/// How the operands of a binary operator get their size.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    /// Both, and the result, have one size.
    Joint,
    /// The operands have one size, and the result is a bit.
    Compared,
    /// Every operand has its own size, and the result is a bit.
    Logic,
    /// Only the left operand has to do with the result.
    Shifted,
}

const fn class(operator: Binary) -> Class {
    match operator {
        Binary::Add
        | Binary::Subtract
        | Binary::Multiply
        | Binary::Divide
        | Binary::Remainder
        | Binary::And
        | Binary::Or
        | Binary::Xor
        | Binary::Xnor => Class::Joint,
        Binary::Equal
        | Binary::NotEqual
        | Binary::Same
        | Binary::NotSame
        | Binary::Fits
        | Binary::FitsNot
        | Binary::Open
        | Binary::Unknown
        | Binary::Less
        | Binary::LessEqual
        | Binary::Greater
        | Binary::GreaterEqual => Class::Compared,
        Binary::AndAlso | Binary::OrElse => Class::Logic,
        Binary::Power | Binary::ShiftLeft | Binary::ShiftRight | Binary::ShiftRightSigned => {
            Class::Shifted
        }
    }
}

impl Elaborator<'_> {
    /// The size that an expression has by itself.
    pub(super) fn size(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Size> {
        self.inside(expr.place, |this| this.size_inside(scope, expr))
    }

    fn size_inside(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Size> {
        if let Some(other) = self.named(scope, expr)? {
            return self.size_inside(scope, &other);
        }
        match &expr.kind {
            ExprKind::Number(Literal::Real(_)) => Ok(Size::REAL),
            ExprKind::Number(Literal::Vector { bits, signed, .. }) => {
                Ok(Size::vector(bits.width(), *signed))
            }
            ExprKind::Text(text) => Self::checked_width(text.len().max(1) as u64 * 8, expr.place),
            ExprKind::Name(word, choices) => self.name_size(scope, word, choices),
            ExprKind::Unary(Unary::Plus | Unary::Minus | Unary::Invert, value) => {
                self.size(scope, value)
            }
            ExprKind::Unary(..) => Ok(Size::BIT),
            ExprKind::Binary(operator, operands) => match class(*operator) {
                Class::Joint => {
                    Ok(self.size(scope, &operands[0])?.with(self.size(scope, &operands[1])?))
                }
                Class::Shifted if *operator == Binary::Power => {
                    let (base, exponent) =
                        (self.size(scope, &operands[0])?, self.size(scope, &operands[1])?);
                    Ok(Size { is_real: base.is_real || exponent.is_real, ..base })
                }
                Class::Shifted => self.size(scope, &operands[0]),
                Class::Compared | Class::Logic => Ok(Size::BIT),
            },
            ExprKind::Conditional(parts) => {
                Ok(self.size(scope, &parts[1])?.with(self.size(scope, &parts[2])?))
            }
            ExprKind::Concat(parts) => self.total_width(scope, parts, 1, expr.place),
            ExprKind::Repeat(count, parts) => {
                let count = self.repeat_count(scope, count)?;
                self.total_width(scope, parts, count, expr.place)
            }
            ExprKind::Call(word, arguments) => {
                if !self.is_user_function(scope, word)
                    && let Some(size) = self.math_size(scope, word, arguments)?
                {
                    return Ok(size);
                }
                let id = self.function(scope, word)?;
                if let Some((_, data)) = self.state.function_kinds.get(&id) {
                    return Self::size_of_data(data, expr.place);
                }
                let result = self.design.functions[id.index()].result;
                if self.is_real(result) {
                    return Ok(Size::REAL);
                }
                let signed = self.design.functions[id.index()].signed;
                Ok(Size::vector(self.design.signal(result).width, signed))
            }
            ExprKind::Slice(_, _, width) => Ok(Size::plain(*width)),
            ExprKind::Probe(_) => Ok(Size::REAL),
            ExprKind::System(word, arguments) => self.system_size(scope, word, arguments),
            _ => self.typed_size(scope, expr),
        }
    }

    pub(super) fn checked_width(width: u64, place: Place) -> Checked<Size> {
        match u32::try_from(width) {
            Ok(width) if width <= WIDEST => Ok(Size::plain(width)),
            _ => {
                let message = format!("a vector has at most {WIDEST} bits, and this has {width}");
                Err(Problem::error(code::TOO_LARGE, place, message).into())
            }
        }
    }

    fn name_size(&mut self, scope: ScopeId, word: &Word, choices: &[Choice]) -> Checked<Size> {
        if self.around.is_system {
            let data = self.data_of_name(scope, word, choices)?;
            return Self::size_of_data(&data, word.place);
        }
        if let Some((_, Symbol::Parameter(value))) = self.find(scope, &word.text) {
            return match value {
                Value::Real(_) if choices.is_empty() => Ok(Size::REAL),
                Value::Real(_) => Err(Self::wrong_kind(word.place, &word.text, "a vector")),
                Value::Bits(bits, signed) if choices.is_empty() => {
                    Ok(Size::vector(bits.width(), *signed))
                }
                Value::Bits(..) => match choices {
                    [choice] => self.choice_width(scope, choice).map(Size::plain),
                    _ => Err(Self::too_many_choices(word)),
                },
                Value::Type(_) => Err(Self::wrong_kind(word.place, &word.text, "a value")),
            };
        }
        let view = self.view(scope, word)?;
        let choices = self.vector_choices(&view, word, choices)?;
        match choices.first() {
            Some(choice) => self.choice_width(scope, choice).map(Size::plain),
            None if self.is_real(view.signal) => Ok(Size::REAL),
            None => Ok(Size::vector(view.width(), view.signed)),
        }
    }

    fn total_width(
        &mut self,
        scope: ScopeId,
        parts: &[Expr],
        count: u32,
        place: Place,
    ) -> Checked<Size> {
        let mut width = 0_u64;
        for part in parts {
            Self::sized_part(part)?;
            width += u64::from(self.vector_size(scope, part)?.width);
        }
        Self::checked_width(width * u64::from(count), place)
    }

    /// The size of an expression that is no real number.
    pub(super) fn vector_size(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Size> {
        let size = self.size(scope, expr)?;
        if size.is_real {
            return Err(Self::no_vector(expr.place));
        }
        Ok(size)
    }

    fn sized_part(part: &Expr) -> Checked<()> {
        let is_open = matches!(
            part.kind,
            ExprKind::Number(Literal::Vector { sized: false, .. }) | ExprKind::Fill(_)
        );
        if is_open {
            let message = "a number between braces needs a width, as in `4'd3`";
            return Err(Problem::error(code::WRONG_TYPE, part.place, message).into());
        }
        Ok(())
    }

    fn repeat_count(&mut self, scope: ScopeId, count: &Expr) -> Checked<u32> {
        let value = self.whole_constant(scope, count)?;
        u32::try_from(value).ok().filter(|count| (1..=WIDEST).contains(count)).ok_or_else(|| {
            let message = format!("a part is repeated 1 to {WIDEST} times, not {value}");
            Problem::error(code::BAD_CONSTANT, count.place, message).into()
        })
    }

    fn system_size(&mut self, scope: ScopeId, word: &Word, arguments: &[Expr]) -> Checked<Size> {
        if self.around.is_system
            && let Some(size) = Self::query_size(&word.text, arguments)
        {
            return Ok(size);
        }
        match (&*word.text, arguments) {
            ("$rose" | "$fell" | "$stable" | "$changed", [_]) if self.around.is_system => {
                Ok(Size::BIT)
            }
            ("$past" | "$sampled", [value, ..]) if self.around.is_system => {
                self.vector_size(scope, value)
            }
            ("$signed", [value]) => Ok(Size { signed: true, ..self.vector_size(scope, value)? }),
            ("$unsigned", [value]) => Ok(Size { signed: false, ..self.vector_size(scope, value)? }),
            ("$clog2" | "$rtoi", [_]) => Ok(Size::WHOLE),
            ("$itor" | "$bitstoreal", [_]) | ("$realtime" | "$abstime", []) => Ok(Size::REAL),
            (OPEN_NUMBER | UNKNOWN_NUMBER, []) => Ok(Size::REAL),
            ("$time", []) | ("$realtobits", [_]) => Ok(Size::TIME),
            ("$port_connected", [_]) => Ok(Size::BIT),
            ("$stime", []) => Ok(Size::plain(INTEGER)),
            (
                "$signed" | "$unsigned" | "$clog2" | "$rtoi" | "$itor" | "$time" | "$stime"
                | "$realtime" | "$abstime" | "$bitstoreal" | "$realtobits" | "$port_connected",
                _,
            ) => {
                let message = format!("`{}` has another number of arguments", word.text);
                Err(Problem::error(code::BAD_ARGUMENTS, word.place, message).into())
            }
            ("$test$plusargs", [_]) | ("$value$plusargs", [_, _]) => Ok(Size::WHOLE),
            (name, _) if is_urandom(name) && self.around.is_system => Ok(Size::plain(INTEGER)),
            (name, _) if is_urandom(name) => {
                Err(Problem::unsupported(word.place, format!("`{name}` in Verilog")).into())
            }
            (name, _) if is_effect(name) => Ok(Size::WHOLE),
            (name, _) if self.around.is_system && super::text::is_format(name) => {
                Self::size_of_data(&super::data::Data::Text, word.place)
            }
            (name, _) => match self.math_size(scope, word, arguments)? {
                Some(size) if name.starts_with('$') => Ok(size),
                _ => Err(Problem::unsupported(word.place, format!("`{name}`")).into()),
            },
        }
    }

    /// An expression with its own size.
    pub(super) fn alone(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        let size = self.vector_size(scope, expr)?;
        let id = self.lower(scope, expr, size)?;
        self.with_sign(id, size.signed, expr.place)
    }

    /// The same bits with another sign.
    pub(super) fn with_sign(&mut self, id: ExprId, signed: bool, place: Place) -> Checked<ExprId> {
        let same = self.design.expr(id);
        if same.signed == signed {
            return Ok(id);
        }
        let (node, width) = (same.node.clone(), same.width);
        self.node(node, width, signed, place)
    }

    /// An expression whose truth matters.
    pub(super) fn condition(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        if self.size(scope, expr)?.is_real {
            return self.real_truth(scope, expr);
        }
        self.alone(scope, expr)
    }

    /// A value for a target.
    pub(super) fn for_target(&mut self, scope: ScopeId, expr: &Expr, to: Goal) -> Checked<ExprId> {
        if to.is_real {
            return self.real(scope, expr);
        }
        let (size, width) = (self.size(scope, expr)?, to.width);
        if size.is_real {
            return self.whole(scope, expr, width, false);
        }
        let value = self.lower(scope, expr, Size { width: size.width.max(width), ..size })?;
        self.resized(value, width, size.signed, expr.place)
    }

    /// Changes the width of a value.
    pub(super) fn resized(
        &mut self,
        value: ExprId,
        width: u32,
        signed: bool,
        place: Place,
    ) -> Checked<ExprId> {
        if self.design.expr(value).width == width {
            return Ok(value);
        }
        if let Some(bits) = self.known(value) {
            let bits = bits.resized(width, signed);
            return self.constant(bits, signed, place);
        }
        self.node(Node::Resize(value, signed), width, signed, place)
    }

    /// Writes an expression with the size `to`, which is at least its own one.
    pub(super) fn lower(&mut self, scope: ScopeId, expr: &Expr, to: Size) -> Checked<ExprId> {
        self.inside(expr.place, |this| this.lower_inside(scope, expr, to))
    }

    fn lower_inside(&mut self, scope: ScopeId, expr: &Expr, to: Size) -> Checked<ExprId> {
        let place = expr.place;
        if to.is_real {
            return self.real(scope, expr);
        }
        if let Some(other) = self.named(scope, expr)? {
            return self.lower_inside(scope, &other, to);
        }
        let own = match &expr.kind {
            ExprKind::Unary(operator @ (Unary::Plus | Unary::Minus | Unary::Invert), value) => {
                let value = self.lower(scope, value, to)?;
                return self.unary(*operator, value, place);
            }
            ExprKind::Unary(operator, value) => {
                let value = match operator {
                    Unary::Not => self.condition(scope, value)?,
                    _ => self.alone(scope, value)?,
                };
                self.unary(*operator, value, place)?
            }
            ExprKind::Binary(operator, operands) => match class(*operator) {
                Class::Joint => {
                    let a = self.lower(scope, &operands[0], to)?;
                    let b = self.lower(scope, &operands[1], to)?;
                    return self.binary(*operator, a, b, to.signed, place);
                }
                Class::Shifted => {
                    let a = self.lower(scope, &operands[0], to)?;
                    let b = self.alone(scope, &operands[1])?;
                    return self.binary(*operator, a, b, to.signed, place);
                }
                Class::Logic => {
                    let a = self.condition(scope, &operands[0])?;
                    let b = self.condition(scope, &operands[1])?;
                    self.binary(*operator, a, b, false, place)?
                }
                Class::Compared => self.comparison(scope, *operator, operands, place)?,
            },
            ExprKind::Conditional(parts) => {
                let condition = self.condition(scope, &parts[0])?;
                let yes = self.lower(scope, &parts[1], to)?;
                let no = self.lower(scope, &parts[2], to)?;
                if let Some(bits) = self.known(condition)
                    && let Some(is_true) = bits.is_true()
                {
                    return Ok(if is_true { yes } else { no });
                }
                let node = Node::Conditional([condition, yes, no]);
                return self.node(node, to.width, to.signed, place);
            }
            ExprKind::Number(Literal::Vector { bits, sized, .. }) => {
                let top = bits.bit(bits.width() - 1);
                let goes_on = !sized && matches!(top, Bit::Unknown | Bit::Open);
                let bits = bits.resized(to.width, to.signed || goes_on);
                return self.constant(bits, to.signed, place);
            }
            ExprKind::Fill(bit) => {
                let bits = Bits::filled(to.width, bit.limb());
                return self.constant(bits, to.signed, place);
            }
            _ => self.primary(scope, expr)?,
        };
        self.resized(own, to.width, to.signed, place)
    }

    /// The operands of an expression that takes no size from around it.
    fn primary(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        let place = expr.place;
        match &expr.kind {
            ExprKind::Text(text) => {
                Self::checked_width(text.len() as u64 * 8, place)?;
                self.constant(Bits::text(text), false, place)
            }
            ExprKind::Name(word, choices) => self.read(scope, word, choices, place),
            ExprKind::Concat(parts) => self.concat(scope, parts, place),
            ExprKind::Repeat(count, parts) => {
                let count = self.repeat_count(scope, count)?;
                let width = self.total_width(scope, parts, count, place)?.width;
                let part = self.concat(scope, parts, place)?;
                if count == 1 {
                    return Ok(part);
                }
                self.folded(Node::Repeat(part, count), width, false, place)
            }
            ExprKind::Call(word, arguments) if self.is_user_function(scope, word) => {
                self.call(scope, word, arguments, place)
            }
            ExprKind::Call(word, _) if self.around.is_system => {
                let message = format!("there is no function `{}` here", word.text);
                Err(Problem::error(code::UNKNOWN_NAME, word.place, message).into())
            }
            ExprKind::Call(word, arguments) => {
                let size = self.size(scope, expr)?;
                self.math_value(scope, word, arguments, size)
            }
            ExprKind::System(word, arguments) => self.system_value(scope, word, arguments, place),
            ExprKind::Slice(expr, low, width) => self.slice(scope, expr, (*low, *width)),
            // The operators are lowered with the size of their surroundings.
            _ => self.typed_value(scope, expr),
        }
    }

    fn concat(&mut self, scope: ScopeId, parts: &[Expr], place: Place) -> Checked<ExprId> {
        let width = self.total_width(scope, parts, 1, place)?.width;
        let ids = parts.iter().map(|part| self.alone(scope, part));
        let ids = ids.collect::<Checked<Box<[ExprId]>>>()?;
        self.folded(Node::Concat(ids), width, false, place)
    }

    pub(super) fn comparison(
        &mut self,
        scope: ScopeId,
        operator: Binary,
        operands: &[Expr; 2],
        place: Place,
    ) -> Checked<ExprId> {
        if let Some(id) = self.text_comparison(scope, operator, operands, place)? {
            return Ok(id);
        }
        if let Some(id) = self.object_comparison(scope, operator, operands, place)? {
            return Ok(id);
        }
        if matches!(operator, Binary::Equal | Binary::NotEqual | Binary::Same | Binary::NotSame)
            && let Some((a, b, data)) = self.raw_pair(scope, operands)?
        {
            return self.whole_comparison(operator, (a, b), &data, place);
        }
        let size = self.size(scope, &operands[0])?.with(self.size(scope, &operands[1])?);
        if size.is_real {
            return self.real_comparison(scope, operator, operands, place);
        }
        let a = self.lower(scope, &operands[0], size)?;
        let b = self.lower(scope, &operands[1], size)?;
        self.binary(operator, a, b, size.signed, place)
    }

    pub(super) fn unary(
        &mut self,
        operator: Unary,
        value: ExprId,
        place: Place,
    ) -> Checked<ExprId> {
        if let Some(bits) = self.known(value) {
            let bits = operate::unary(operator, bits.clone());
            let keeps_sign =
                matches!(operator, Unary::Plus | Unary::Minus | Unary::Invert | Unary::Settle);
            let signed = self.design.expr(value).signed && keeps_sign || operator == Unary::Ones;
            return self.constant(bits, signed, place);
        }
        let (width, signed) = (self.design.expr(value).width, self.design.expr(value).signed);
        match operator {
            Unary::Plus => Ok(value),
            Unary::Minus | Unary::Invert | Unary::Settle => {
                self.node(Node::Unary(operator, value), width, signed, place)
            }
            Unary::Ones => self.node(Node::Unary(operator, value), INTEGER, true, place),
            _ => self.node(Node::Unary(operator, value), 1, false, place),
        }
    }

    /// Joins two values that have the right sizes.
    pub(super) fn binary(
        &mut self,
        operator: Binary,
        a: ExprId,
        b: ExprId,
        signed: bool,
        place: Place,
    ) -> Checked<ExprId> {
        let width = match class(operator) {
            Class::Joint | Class::Shifted => self.design.expr(a).width,
            Class::Compared | Class::Logic => 1,
        };
        let is_product = matches!(
            operator,
            Binary::Multiply | Binary::Divide | Binary::Remainder | Binary::Power
        );
        if is_product && width > WIDEST_PRODUCT {
            let message = format!(
                "products, quotients and powers have at most {WIDEST_PRODUCT} bits, and this has \
                 {width}"
            );
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        let signed_result = signed && matches!(class(operator), Class::Joint | Class::Shifted);
        self.folded(Node::Binary(operator, a, b, signed), width, signed_result, place)
    }

    /// Adds a node, or its value if all operands are constants.
    pub(super) fn folded(
        &mut self,
        node: Node,
        width: u32,
        signed: bool,
        place: Place,
    ) -> Checked<ExprId> {
        let is_known = match &node {
            Node::Binary(_, a, b, _) => self.known(*a).is_some() && self.known(*b).is_some(),
            Node::Real(op, parts) => {
                !matches!(op, RealOp::Time(_))
                    && parts.iter().all(|part| self.known(*part).is_some())
            }
            Node::Concat(parts) => parts.iter().all(|part| self.known(*part).is_some()),
            Node::Repeat(part, _) => self.known(*part).is_some(),
            _ => false,
        };
        let id = self.node(node, width, signed, place)?;
        if !is_known {
            return Ok(id);
        }
        let bits = self.value_of(id, place)?;
        self.constant(bits, signed, place)
    }

    fn system_value(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        let size = self.system_size(scope, word, arguments)?;
        if self.around.is_system && Self::query_size(&word.text, arguments).is_some() {
            return self.query(scope, word, arguments, place);
        }
        if self.around.is_system && is_sampled(&word.text) {
            return self.sampled_value(scope, word, arguments, place);
        }
        if is_effect(&word.text) {
            return self.effect(scope, word, arguments, place);
        }
        match (&*word.text, arguments) {
            // Nobody gives arguments to a simulation.
            ("$test$plusargs" | "$value$plusargs", _) => {
                self.constant(Bits::zero(INTEGER), true, place)
            }
            ("$clog2", [value]) => {
                let bits = self.constant_bits(scope, value)?.0;
                // The number of bits to count so many things.
                let is_power = bits.is_known() && bits.iter().map(ones).sum::<u32>() == 1;
                let top = (0..bits.width()).rev().find(|index| bits.bit(*index) == Bit::One);
                let result = match top {
                    _ if !bits.is_known() => Bits::unknown(INTEGER),
                    None => Bits::zero(INTEGER),
                    Some(top) => Bits::number(INTEGER, u64::from(top + u32::from(!is_power))),
                };
                self.constant(result, true, place)
            }
            ("$rtoi", [value]) => self.whole(scope, value, INTEGER, true),
            ("$realtobits", [value]) => self.real_bits(scope, value),
            ("$port_connected", [Expr { kind: ExprKind::Name(port, choices), .. }])
                if choices.is_empty() =>
            {
                let is_connected = self.is_connected(scope, port)?;
                self.constant(Bits::flag(is_connected), false, word.place)
            }
            ("$port_connected", _) => {
                Err(Self::wrong_kind(word.place, &word.text, "used with the name of a port"))
            }
            ("$time" | "$stime", _) => {
                let factor = self.unit(scope);
                let time = self.node(Node::Time(factor), 64, false, place)?;
                self.resized(time, size.width, false, place)
            }
            (_, [value]) => {
                let id = self.alone(scope, value)?;
                self.with_sign(id, size.signed, place)
            }
            _ => Err(Problem::unsupported(place, format!("`{}`", word.text)).into()),
        }
    }
}

const fn ones(limb: crate::bits::Limb) -> u32 {
    limb.value.count_ones()
}
