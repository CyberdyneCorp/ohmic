//! Values that have a type of SystemVerilog, and the operators that ask for one: casts, patterns,
//! streams, sets and methods, IEEE 1800-2017, chapters 6, 7, 10, 11 and 20.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::data::{Data, Member, Members, Names};
use super::expression::Size;
use super::real::Goal;
use super::scope::{Extent, ScopeId, Symbol};
use crate::bits::Bits;
use crate::design::{Code, CodeId, ExprId, Function, Node, Op, RealOp};
use crate::limits::WIDEST;
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::tree::{Binary, Cast, Choice, Expr, ExprKind, Key, Pattern, Stream, Unary, Word};

/// The functions that ask about a type.
const QUERIES: [&str; 8] = [
    "$left",
    "$right",
    "$low",
    "$high",
    "$size",
    "$increment",
    "$dimensions",
    "$unpacked_dimensions",
];

/// Functions of all elements of an array.
fn reduction(name: &str) -> Option<Binary> {
    Some(match name {
        "sum" => Binary::Add,
        "product" => Binary::Multiply,
        "and" => Binary::And,
        "or" => Binary::Or,
        "xor" => Binary::Xor,
        _ => return None,
    })
}

impl Elaborator<'_> {
    /// The type that a value has by its name, its cast or its function. A calculation has none.
    pub(super) fn kind_of(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Option<Arc<Data>>> {
        if !self.around.is_system {
            return Ok(None);
        }
        if let Some(other) = self.named(scope, expr)? {
            return self.kind_of(scope, &other);
        }
        Ok(match &expr.kind {
            ExprKind::Name(word, choices) => match self.find(scope, &word.text) {
                Some((_, Symbol::Signal(_) | Symbol::Parameter(_))) => {
                    Some(self.data_of_name(scope, word, choices)?)
                }
                _ => None,
            },
            ExprKind::Call(word, _) if Self::kind_of_call(word).is_some() => {
                Self::kind_of_call(word)
            }
            ExprKind::Call(word, _) if self.is_user_function(scope, word) => {
                let id = self.function(scope, word)?;
                self.state.function_kinds.get(&id).map(|(_, result)| result.clone())
            }
            ExprKind::Cast(Cast::To(to), _) => self.type_named(scope, to)?,
            ExprKind::Pattern(pattern) => match &pattern.kind {
                Some(kind) => self.type_named(scope, kind)?,
                None => None,
            },
            ExprKind::Conditional(parts) => {
                let (yes, no) = (self.kind_of(scope, &parts[1])?, self.kind_of(scope, &parts[2])?);
                match (yes, no) {
                    (Some(yes), Some(no)) if no == yes => Some(yes),
                    (Some(text), _) | (_, Some(text)) if *text == Data::Text => Some(text),
                    _ => None,
                }
            }
            ExprKind::Concat(parts) | ExprKind::Repeat(_, parts) => {
                let mut found = None;
                for part in parts {
                    found =
                        found.or(self.kind_of(scope, part)?.filter(|data| **data == Data::Text));
                }
                found
            }
            ExprKind::System(word, _) if super::text::is_format(&word.text) => {
                Some(Arc::new(Data::Text))
            }
            ExprKind::With(call, with) => match &call.kind {
                ExprKind::Method(base, name, arguments) => match self.kind_of(scope, base)? {
                    Some(data) => {
                        self.method_of_list(scope, &data, (name, arguments), Some(with))?
                    }
                    None => None,
                },
                _ => None,
            },
            ExprKind::Method(base, name, arguments) if self.scope_of(scope, base)?.is_none() => {
                if let Some(index) = self.item_index(scope, base, name)? {
                    return Ok(Some(self.data_of_view(&index)));
                }
                let Some(data) = self.kind_of(scope, base)? else { return Ok(None) };
                match &*data {
                    Data::Enum(_) if !matches!(&*name.text, "num" | "name") => Some(data),
                    Data::Text => super::text::method_of_text(&name.text).map(Arc::new),
                    Data::Handle(class) => self.method_of_object(class, &name.text),
                    _ => self.method_of_list(scope, &data, (name, arguments), None)?,
                }
            }
            ExprKind::Method(..) => match self.scoped_call(scope, expr)? {
                Some(call) => self.kind_of(scope, &call)?,
                None => None,
            },
            _ => None,
        })
    }

    /// The type that an expression names, if it is the name of one.
    pub(super) fn type_named(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Option<Arc<Data>>> {
        match &expr.kind {
            ExprKind::Type(kind) => self.data(scope, kind).map(Some),
            ExprKind::Name(word, choices) if choices.is_empty() => {
                Ok(match self.find(scope, &word.text) {
                    Some((_, Symbol::Type(data))) => Some(data.clone()),
                    _ => None,
                })
            }
            _ => Ok(None),
        }
    }

    /// `type(value)`, or the type in the parentheses.
    pub(super) fn type_of(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Arc<Data>> {
        if let Some(data) = self.type_named(scope, expr)? {
            return Ok(data);
        }
        if let Some(data) = self.kind_of(scope, expr)? {
            return Ok(data);
        }
        let size = self.size(scope, expr)?;
        if size.is_real {
            return Ok(Arc::new(Data::Real));
        }
        let extent = Some(Extent { left: i64::from(size.width) - 1, right: 0 });
        Ok(Arc::new(Data::Bits { extent, signed: size.signed, settles: false }))
    }

    /// Whether a value certainly has neither `x` nor `z`.
    fn is_settled(&self, id: ExprId) -> bool {
        let expr = self.design.expr(id);
        match &expr.node {
            Node::Constant(bits) => bits.is_known(),
            Node::Signal(signal) => self.design.signal(*signal).settles,
            Node::Read(location) => {
                self.design.signal(location.signal).settles && location.fixed().is_some()
            }
            Node::Unary(Unary::Settle | Unary::Ones, _) | Node::Time(_) => true,
            Node::Real(op, _) => matches!(op, RealOp::Round | RealOp::Test(_)),
            Node::Unary(_, value) | Node::Repeat(value, _) | Node::Resize(value, _) => {
                self.is_settled(*value)
            }
            Node::Binary(Binary::Same | Binary::NotSame | Binary::Open | Binary::Unknown, ..) => {
                true
            }
            Node::Binary(Binary::Divide | Binary::Remainder | Binary::Power, ..) => false,
            Node::Binary(_, a, b, _) => self.is_settled(*a) && self.is_settled(*b),
            Node::Conditional(all) => all.iter().all(|id| self.is_settled(*id)),
            Node::Concat(all) => all.iter().all(|id| self.is_settled(*id)),
            Node::Call(id, _) => {
                self.design.signal(self.design.functions[id.index()].result).settles
            }
            _ => false,
        }
    }

    /// The value with 0 for `x` and `z`.
    pub(super) fn settled(&mut self, id: ExprId, place: Place) -> Checked<ExprId> {
        if self.is_settled(id) { Ok(id) } else { self.unary(Unary::Settle, id, place) }
    }

    /// A value for something of a type, as an assignment gives it.
    pub(super) fn for_data(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        to: &Arc<Data>,
    ) -> Checked<ExprId> {
        self.inside(expr.place, |this| this.for_data_inside(scope, expr, to))
    }

    fn for_data_inside(&mut self, scope: ScopeId, expr: &Expr, to: &Arc<Data>) -> Checked<ExprId> {
        let place = expr.place;
        match &**to {
            Data::Text => return self.text(scope, expr),
            Data::Handle(class) if !matches!(expr.kind, ExprKind::Conditional(_)) => {
                return self.handle(scope, expr, class);
            }
            Data::List { element, .. } if !matches!(expr.kind, ExprKind::Conditional(_)) => {
                return self.list(scope, expr, (to, element));
            }
            Data::Map { key, element } if !matches!(expr.kind, ExprKind::Conditional(_)) => {
                return self.map(scope, expr, (to, key, element));
            }
            _ => {}
        }
        match &expr.kind {
            ExprKind::Pattern(pattern) => {
                if let Some(kind) = &pattern.kind {
                    let own = self.type_of(scope, kind)?;
                    if own != *to && !own.fits(to) {
                        return Err(Self::wrong_type(place, &own, to));
                    }
                    return self.pattern(scope, pattern, &own, place);
                }
                return self.pattern(scope, pattern, to, place);
            }
            ExprKind::Conditional(parts) if !to.is_single() || matches!(**to, Data::Handle(_)) => {
                let condition = self.condition(scope, &parts[0])?;
                let yes = self.for_data(scope, &parts[1], to)?;
                let no = self.for_data(scope, &parts[2], to)?;
                let width = self.design.expr(yes).width;
                let node = Node::Conditional([condition, yes, no]);
                let id = self.node(node, width, false, place)?;
                let is_number = to.is_pooled() || matches!(**to, Data::Handle(_));
                return if is_number { self.settled(id, place) } else { Ok(id) };
            }
            ExprKind::Stream(stream) if **to != Data::Real => {
                let value = self.stream_for(scope, stream, to.width() as u32, place)?;
                let value = self.turned(value, to, place)?;
                return if to.settles() { self.settled(value, place) } else { Ok(value) };
            }
            _ => {}
        }
        if let Some(id) = self.array_of_list(scope, expr, to)? {
            return Ok(id);
        }
        if !to.is_single() {
            return match self.kind_of(scope, expr)? {
                Some(own) if own.fits(to) => self.raw(scope, expr),
                Some(own) => Err(Self::wrong_type(place, &own, to)),
                None => {
                    let message = format!("this is a single value, and {} belongs here", to.name());
                    Err(Problem::error(code::WRONG_TYPE, place, message).into())
                }
            };
        }
        if let Data::Enum(names) = &**to {
            let own = self.kind_of(scope, expr)?;
            if own.as_ref().and_then(|own| Self::names_of(own)) != Some(names) {
                let message = "an enumeration takes only its own names and values of its type";
                return Err(Problem::error(code::WRONG_TYPE, place, message)
                    .with_help("a cast to the type lets any value through, as in `state_t'(x)`")
                    .into());
            }
        }
        self.converted(scope, expr, to)
    }

    /// A value as one of a type that takes any number.
    fn converted(&mut self, scope: ScopeId, expr: &Expr, to: &Data) -> Checked<ExprId> {
        let goal = Goal { width: to.width() as u32, is_real: *to == Data::Real };
        let id = self.for_target(scope, expr, goal)?;
        let id = if to.settles() { self.settled(id, expr.place)? } else { id };
        self.with_sign(id, to.signed(), expr.place)
    }

    /// The bits of an array or a structure as they lie in the store.
    pub(super) fn raw(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        if let Some(other) = self.named(scope, expr)? {
            return self.raw(scope, &other);
        }
        match &expr.kind {
            ExprKind::Name(word, choices) => self.read_part(scope, word, choices, expr.place),
            ExprKind::Call(word, arguments) => self.call(scope, word, arguments, expr.place),
            ExprKind::Method(..) => match self.scoped_call(scope, expr)? {
                Some(call) => self.raw(scope, &call),
                None => self.typed_value(scope, expr),
            },
            ExprKind::With(..) => self.typed_value(scope, expr),
            ExprKind::Cast(Cast::To(to), value) => {
                let to = self.type_of(scope, to)?;
                self.cast(scope, &to, value, expr.place)
            }
            _ => {
                Err(Problem::unsupported(expr.place, "this value of an array or structure").into())
            }
        }
    }

    /// Two arrays or structures that `==` compares.
    pub(super) fn raw_pair(
        &mut self,
        scope: ScopeId,
        operands: &[Expr; 2],
    ) -> Checked<Option<(ExprId, ExprId, Arc<Data>)>> {
        let mut kinds = [None, None];
        for (kind, operand) in kinds.iter_mut().zip(operands) {
            *kind = self.kind_of(scope, operand)?.filter(|data| !data.is_single());
        }
        let ([Some(data), _] | [None, Some(data)]) = kinds else { return Ok(None) };
        let a = self.for_data(scope, &operands[0], &data)?;
        Ok(Some((a, self.for_data(scope, &operands[1], &data)?, data)))
    }

    /// `'{...}` for a type.
    fn pattern(
        &mut self,
        scope: ScopeId,
        pattern: &Pattern,
        to: &Arc<Data>,
        place: Place,
    ) -> Checked<ExprId> {
        let bit = |settles| Arc::new(Data::Bits { extent: None, signed: false, settles });
        let values = match &**to {
            Data::Record(members) if members.is_union => {
                let what = "a pattern for a union";
                return Err(Problem::unsupported(place, what).into());
            }
            Data::Record(members) => self.members_of(scope, pattern, members, place)?,
            Data::Array { extent, element } | Data::Packed { extent, element, .. } => {
                self.elements_in(scope, pattern, *extent, element, place)?
            }
            Data::Bits { extent: Some(extent), settles, .. } => {
                self.elements_in(scope, pattern, *extent, &bit(*settles), place)?
            }
            other => {
                let message =
                    format!("a pattern gives values to parts, and {} has none", other.name());
                return Err(Problem::error(code::WRONG_TYPE, place, message).into());
            }
        };
        let width = to.width();
        if width > u64::from(WIDEST) {
            let message = format!("a pattern has at most {WIDEST} bits");
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        // The left element of an unpacked array is the lowest one in the store.
        let turns = matches!(**to, Data::Array { .. });
        let values = if turns { values.into_iter().rev().collect() } else { values };
        self.folded(Node::Concat(values.into()), width as u32, to.signed(), place)
    }

    /// The values that stand in a pattern without a key, written out.
    pub(super) fn in_order<'e>(
        &mut self,
        scope: ScopeId,
        pattern: &'e Pattern,
    ) -> Checked<Vec<&'e Expr>> {
        let values: Vec<&Expr> = pattern
            .items
            .iter()
            .filter(|(key, _)| matches!(key, Key::Next))
            .map(|(_, value)| value)
            .collect();
        let Some(count) = &pattern.count else { return Ok(values) };
        let times = self.whole_constant(scope, count)?;
        let total = usize::try_from(times).ok().and_then(|times| times.checked_mul(values.len()));
        let Some(total) = total.filter(|total| *total <= WIDEST as usize) else {
            let message = "a pattern cannot repeat its values so often";
            return Err(Problem::error(code::BAD_CONSTANT, count.place, message).into());
        };
        self.count(total, count.place)?;
        Ok(values.iter().copied().cycle().take(total).collect())
    }

    fn wrong_number(place: Place, wanted: u64, found: usize) -> Box<Problem> {
        let message = format!("there are {wanted} parts, and this has values for {found}");
        Problem::error(code::BAD_ARGUMENTS, place, message).into()
    }

    fn members_of(
        &mut self,
        scope: ScopeId,
        pattern: &Pattern,
        members: &Members,
        place: Place,
    ) -> Checked<Vec<ExprId>> {
        let listed = self.in_order(scope, pattern)?;
        let fields = &members.fields;
        if !listed.is_empty() {
            if listed.len() != fields.len()
                || !pattern.items.iter().all(|(key, _)| matches!(key, Key::Next))
            {
                return Err(Self::wrong_number(place, fields.len() as u64, listed.len()));
            }
            let pairs = fields.iter().zip(listed);
            return pairs.map(|(field, value)| self.for_data(scope, value, &field.data)).collect();
        }
        let mut values = Vec::new();
        for (key, _) in &pattern.items {
            if let Key::Of(Expr { kind: ExprKind::Name(word, _), .. }) = key
                && members.field(&word.text).is_none()
                && self.type_named(scope, &Self::name_of(word))?.is_none()
            {
                let message = format!("the structure has no member `{}`", word.text);
                return Err(Problem::error(code::UNKNOWN_NAME, word.place, message).into());
            }
        }
        for field in fields {
            let named = pattern.items.iter().find(|(key, _)| {
                matches!(key, Key::Of(Expr { kind: ExprKind::Name(word, _), .. }) if word.text == field.name)
            });
            let mut value = named.map(|(_, value)| value);
            if value.is_none() {
                value = self.for_type(scope, pattern, &field.data)?;
            }
            let Some(value) = value.or_else(|| Self::for_rest(pattern)) else {
                let message = format!("the pattern has no value for `{}`", field.name);
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
            };
            values.push(self.rest_value(scope, value, &field.data)?);
        }
        Ok(values)
    }

    fn name_of(word: &Word) -> Expr {
        Expr { kind: ExprKind::Name(word.clone(), Vec::new()), place: word.place, height: 0 }
    }

    /// The value for all parts of a type.
    fn for_type<'e>(
        &mut self,
        scope: ScopeId,
        pattern: &'e Pattern,
        data: &Data,
    ) -> Checked<Option<&'e Expr>> {
        let mut found = None;
        for (key, value) in &pattern.items {
            if let Key::Of(key) = key
                && let Some(kind) = self.type_named(scope, key)?
                && *kind == *data
            {
                found = Some(value);
            }
        }
        Ok(found)
    }

    fn for_rest(pattern: &Pattern) -> Option<&Expr> {
        let is_rest = |(key, _): &&(Key, Expr)| matches!(key, Key::Default);
        pattern.items.iter().find(is_rest).map(|(_, value)| value)
    }

    /// `default` goes down to the parts of a part that it does not fit (10.9.2).
    fn rest_value(&mut self, scope: ScopeId, value: &Expr, data: &Arc<Data>) -> Checked<ExprId> {
        if data.is_single()
            || matches!(value.kind, ExprKind::Pattern(_))
            || self.kind_of(scope, value)?.is_some_and(|own| own.fits(data))
        {
            return self.for_data(scope, value, data);
        }
        let items = vec![(Key::Default, value.clone())];
        self.pattern(scope, &Pattern { kind: None, count: None, items }, data, value.place)
    }

    /// The values for the elements of an array, from the left.
    fn elements_in(
        &mut self,
        scope: ScopeId,
        pattern: &Pattern,
        extent: Extent,
        element: &Arc<Data>,
        place: Place,
    ) -> Checked<Vec<ExprId>> {
        let count = extent.count();
        if count > u64::from(WIDEST) {
            let message = format!("a pattern has at most {WIDEST} values");
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        let listed = self.in_order(scope, pattern)?;
        if !listed.is_empty() {
            let has_keys = pattern.items.iter().any(|(key, _)| !matches!(key, Key::Next));
            if listed.len() as u64 != count || has_keys {
                return Err(Self::wrong_number(place, count, listed.len()));
            }
            return listed.into_iter().map(|value| self.for_data(scope, value, element)).collect();
        }
        let mut values = vec![None; count as usize];
        for (key, value) in &pattern.items {
            let Key::Of(key) = key else { continue };
            if self.type_named(scope, key)?.is_some() {
                continue;
            }
            let index = self.whole_constant(scope, key)?;
            let at = if extent.falls() { extent.left - index } else { index - extent.left };
            let slot = usize::try_from(at).ok().and_then(|at| values.get_mut(at));
            let Some(slot) = slot else {
                let message = format!("the array has no element {index}");
                return Err(Problem::error(code::BAD_CONSTANT, key.place, message).into());
            };
            if slot.is_some() {
                let message = format!("the pattern has two values for element {index}");
                return Err(Problem::error(code::BAD_ARGUMENTS, key.place, message).into());
            }
            *slot = Some(self.for_data(scope, value, element)?);
        }
        let rest = match self.for_type(scope, pattern, element)? {
            Some(value) => Some(value),
            None => Self::for_rest(pattern),
        };
        let has_gap = values.iter().any(Option::is_none);
        let rest = match rest {
            Some(value) if has_gap => Some(self.rest_value(scope, value, element)?),
            None if has_gap => {
                let found = values.iter().flatten().count();
                return Err(Self::wrong_number(place, count, found));
            }
            _ => None,
        };
        Ok(values.into_iter().filter_map(|value| value.or(rest)).collect())
    }

    /// The size that the expressions of SystemVerilog have alone.
    pub(super) fn typed_size(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Size> {
        let place = expr.place;
        match &expr.kind {
            ExprKind::Fill(_) | ExprKind::Inside(..) => Ok(Size::BIT),
            ExprKind::Time(..) => Ok(Size::REAL),
            ExprKind::Cast(Cast::Signed(signed), value) => {
                Ok(Size { signed: *signed, ..self.vector_size(scope, value)? })
            }
            ExprKind::Cast(Cast::To(to), value) => match self.type_named(scope, to)? {
                Some(data) => Self::size_of_data(&data, place),
                None => {
                    let width = self.cast_width(scope, to)?;
                    let size = self.size(scope, value)?;
                    Ok(Size { width, signed: size.signed, is_real: false })
                }
            },
            ExprKind::Stream(stream) => {
                let mut width = 0_u64;
                for part in &stream.parts {
                    width += self.type_of(scope, part)?.width();
                }
                Self::checked_width(width, place)
            }
            ExprKind::Method(base, name, _) => {
                if let Some(call) = self.scoped_call(scope, expr)? {
                    return self.size(scope, &call);
                }
                if let Some(data) = self.kind_of(scope, expr)? {
                    return Self::size_of_data(&data, place);
                }
                let data = self.data_with_methods(scope, base, name)?;
                match (&*data, &*name.text) {
                    (Data::Enum(_), "num") => Ok(Size::WHOLE),
                    (Data::Enum(names), "name") => Self::name_width(names, place),
                    (Data::Text | Data::List { .. } | Data::Map { .. } | Data::Array { .. }, _) => {
                        Err(Self::no_method(name, &data))
                    }
                    (Data::Handle(class), _) => {
                        // It is no function, and the message says that.
                        self.object_method(scope, (base, class), (name, &[])).map(|_| Size::BIT)
                    }
                    (data, _) => Self::size_of_data(data, place),
                }
            }
            ExprKind::With(call, _) => match self.kind_of(scope, expr)? {
                Some(data) => Self::size_of_data(&data, place),
                None => {
                    let message = "`with` belongs to a method that goes through a list or an array";
                    Err(Problem::error(code::SYNTAX, call.place, message).into())
                }
            },
            ExprKind::New(..) => {
                let message = "`new` belongs on the right side of an assignment to a dynamic array";
                Err(Problem::error(code::NOT_HERE, place, message).into())
            }
            ExprKind::Null | ExprKind::Create(_) => {
                let message = "`null` and `new` belong to a mailbox, a semaphore or a process";
                Err(Problem::error(code::NOT_HERE, place, message).into())
            }
            ExprKind::Last => Ok(Size::WHOLE),
            ExprKind::Pattern(_) => match self.kind_of(scope, expr)? {
                Some(data) => Self::size_of_data(&data, place),
                None => {
                    let message = "a pattern belongs where its type is known";
                    Err(Problem::error(code::NOT_HERE, place, message)
                        .with_help("write its type in front, as in `point_t'{1, 2}`")
                        .into())
                }
            },
            ExprKind::Argument(..) => {
                let message = "an argument with a name, or none, belongs to a function or task";
                Err(Problem::error(code::NOT_HERE, place, message).into())
            }
            _ => {
                let message = "a type stands here, and a value belongs here";
                Err(Problem::error(code::WRONG_KIND, place, message).into())
            }
        }
    }

    pub(super) fn size_of_data(data: &Data, place: Place) -> Checked<Size> {
        if !data.is_single() {
            let message = format!("{} cannot be a part of a calculation", data.name());
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        }
        if *data == Data::Real {
            return Ok(Size::REAL);
        }
        if let Data::Handle(class) = data {
            let message = format!("{} cannot be a part of a calculation", class.name());
            return Err(Problem::error(code::WRONG_TYPE, place, message)
                .with_help("compare it with `null`, or use its methods")
                .into());
        }
        if *data == Data::Text {
            let message = "a string cannot be a part of a calculation";
            return Err(Problem::error(code::WRONG_TYPE, place, message)
                .with_help("`atoi` and its relatives read a number, and `len` counts characters")
                .into());
        }
        Ok(Size { width: data.width() as u32, signed: data.signed(), is_real: false })
    }

    fn cast_width(&mut self, scope: ScopeId, to: &Expr) -> Checked<u32> {
        let width = self.whole_constant(scope, to)?;
        u32::try_from(width).ok().filter(|width| (1..=WIDEST).contains(width)).ok_or_else(|| {
            let message = format!("a value has 1 to {WIDEST} bits, not {width}");
            Problem::error(code::BAD_CONSTANT, to.place, message).into()
        })
    }

    /// The value of an expression that only SystemVerilog has, with its own size.
    pub(super) fn typed_value(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        let place = expr.place;
        match &expr.kind {
            ExprKind::Fill(bit) => {
                let mut bits = Bits::zero(1);
                bits.set_bit(0, *bit);
                self.constant(bits, false, place)
            }
            ExprKind::Inside(value, set) => self.inside_set(scope, value, set, place),
            ExprKind::Cast(Cast::Signed(signed), value) => {
                let id = self.alone(scope, value)?;
                self.with_sign(id, *signed, place)
            }
            ExprKind::Cast(Cast::To(to), value) => match self.type_named(scope, to)? {
                Some(data) => self.cast(scope, &data, value, place),
                None => {
                    let width = self.cast_width(scope, to)?;
                    let signed = self.size(scope, value)?.signed;
                    let id = self.for_target(scope, value, Goal { width, is_real: false })?;
                    self.with_sign(id, signed, place)
                }
            },
            ExprKind::Stream(stream) => self.stream(scope, stream, place),
            ExprKind::Method(base, name, arguments) => {
                if let Some(call) = self.scoped_call(scope, expr)? {
                    return self.alone(scope, &call);
                }
                self.method(scope, base, name, arguments, place)
            }
            ExprKind::With(call, with) => {
                let ExprKind::Method(base, name, arguments) = &call.kind else {
                    return Err(Problem::unsupported(place, "this expression").into());
                };
                let data = self.type_of(scope, base)?;
                self.list_method(scope, (base, &data), (name, arguments), Some(with))
            }
            ExprKind::Last => self.last_index(place),
            ExprKind::Pattern(pattern) => match self.kind_of(scope, expr)? {
                Some(data) => self.pattern(scope, pattern, &data, place),
                None => Err(Problem::unsupported(place, "a pattern without a type").into()),
            },
            _ => Err(Problem::unsupported(place, "this expression").into()),
        }
    }

    /// `type'(value)`
    pub(super) fn cast(
        &mut self,
        scope: ScopeId,
        to: &Arc<Data>,
        value: &Expr,
        place: Place,
    ) -> Checked<ExprId> {
        if to.is_pooled() {
            return self.for_data(scope, value, to);
        }
        let own = self.kind_of(scope, value)?;
        let is_whole = own.as_ref().is_some_and(|own| !own.is_single());
        if matches!(value.kind, ExprKind::Pattern(_)) && own.is_none() {
            return self.for_data(scope, value, to);
        }
        if to.is_single() && !is_whole {
            return self.converted(scope, value, to);
        }
        // Bits go from one type to another one with as many (6.24.3), the left part first.
        let own = match own {
            Some(own) => own,
            None => self.type_of(scope, value)?,
        };
        if own.width() != to.width() || own.has_real() || to.has_real() {
            let message = format!(
                "a cast needs as many bits: this has {}, and the type {}",
                own.width(),
                to.width()
            );
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        }
        let id = if is_whole { self.raw(scope, value)? } else { self.alone(scope, value)? };
        let id = self.turned(id, &own, place)?;
        let id = self.turned(id, to, place)?;
        if to.settles() { self.settled(id, place) } else { Ok(id) }
    }

    /// Changes between the order in the store and that of a stream, where the left element of an
    /// array comes first.
    fn turned(&mut self, id: ExprId, data: &Data, place: Place) -> Checked<ExprId> {
        match data {
            Data::Array { extent, element } => {
                let width = element.width() as u32;
                let mut parts = Vec::new();
                for at in 0..extent.count() as u32 {
                    let part = self.cut(id, at * width, width, place)?;
                    parts.push(self.turned(part, element, place)?);
                }
                let width = self.design.expr(id).width;
                self.folded(Node::Concat(parts.into()), width, false, place)
            }
            Data::Record(members) if !members.is_packed && !members.is_union => {
                let mut parts = Vec::new();
                for field in &members.fields {
                    let part = self.cut(id, field.start, field.data.width() as u32, place)?;
                    parts.push(self.turned(part, &field.data, place)?);
                }
                let width = self.design.expr(id).width;
                self.folded(Node::Concat(parts.into()), width, false, place)
            }
            _ => Ok(id),
        }
    }

    /// `{<<8{a, b}}`: the slices begin at the right end, and the first one comes to the left.
    fn stream(&mut self, scope: ScopeId, stream: &Stream, place: Place) -> Checked<ExprId> {
        let mut parts = Vec::new();
        let mut width = 0;
        for part in &stream.parts {
            let data = self.type_of(scope, part)?;
            let id =
                if data.is_single() { self.alone(scope, part)? } else { self.raw(scope, part)? };
            width += data.width();
            parts.push(self.turned(id, &data, part.place)?);
        }
        let width = Self::checked_width(width, place)?.width;
        let joined = match parts[..] {
            [part] => self.with_sign(part, false, place)?,
            _ => self.folded(Node::Concat(parts.into()), width, false, place)?,
        };
        let slice = self.slice_width(scope, stream)?;
        self.sliced(joined, stream.turns.then_some(slice), place)
    }

    fn slice_width(&mut self, scope: ScopeId, stream: &Stream) -> Checked<u32> {
        let Some(slice) = &stream.slice else { return Ok(1) };
        match self.type_named(scope, slice)? {
            Some(data) => Ok(data.width().min(u64::from(WIDEST)) as u32),
            None => self.cast_width(scope, slice),
        }
    }

    fn sliced(&mut self, value: ExprId, slice: Option<u32>, place: Place) -> Checked<ExprId> {
        let width = self.design.expr(value).width;
        let Some(slice) = slice.filter(|slice| *slice < width) else { return Ok(value) };
        self.kept_once(value, place, |this, value| {
            let mut parts = Vec::new();
            for low in (0..width).step_by(slice as usize) {
                parts.push(this.cut(value, low, slice.min(width - low), place)?);
            }
            this.folded(Node::Concat(parts.into()), width, false, place)
        })
    }

    /// A stream for something of `width` bits, which it fills from the left.
    fn stream_for(
        &mut self,
        scope: ScopeId,
        stream: &Stream,
        width: u32,
        place: Place,
    ) -> Checked<ExprId> {
        let value = self.stream(scope, stream, place)?;
        let own = self.design.expr(value).width;
        if own > width {
            let message = format!("this stream has {own} bits, and only {width} have a place");
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        }
        if own == width {
            return Ok(value);
        }
        let rest = self.constant(Bits::zero(width - own), false, place)?;
        self.folded(Node::Concat([value, rest].into()), width, false, place)
    }

    /// The value for the parts of a stream that is assigned to, which have `width` bits together.
    pub(super) fn streamed(
        &mut self,
        scope: ScopeId,
        stream: &Stream,
        value: &Expr,
        width: u32,
    ) -> Checked<ExprId> {
        let place = value.place;
        let data = self.type_of(scope, value)?;
        let id = if data.is_single() { self.alone(scope, value)? } else { self.raw(scope, value)? };
        let id = self.turned(id, &data, place)?;
        let own = self.design.expr(id).width;
        if own < width {
            let message = format!("the parts have {width} bits, and this value has only {own}");
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        }
        let id = self.cut(id, own - width, width, place)?;
        let slice = self.slice_width(scope, stream)?;
        if !stream.turns || slice >= width {
            return Ok(id);
        }
        // The first slice of the value belongs to the right end, and the last one may be shorter.
        self.kept_once(id, place, |this, id| {
            let mut parts = Vec::new();
            let mut left = width;
            while left > 0 {
                let count = slice.min(left);
                parts.push(this.cut(id, left - count, count, place)?);
                left -= count;
            }
            parts.reverse();
            this.folded(Node::Concat(parts.into()), width, false, place)
        })
    }

    /// `value inside {a, [b:c]}`
    fn inside_set(
        &mut self,
        scope: ScopeId,
        value: &Expr,
        set: &[Choice],
        place: Place,
    ) -> Checked<ExprId> {
        if self.is_text(scope, value)? {
            return self.inside_texts(scope, value, set, place);
        }
        let mut size = self.size(scope, value)?;
        let mut members = Vec::new();
        for choice in set {
            match choice {
                Choice::One(expr) => {
                    let data = self.kind_of(scope, expr)?.filter(|data| !data.is_single());
                    match data {
                        None => size = size.with(self.size(scope, expr)?),
                        Some(data) => {
                            let (Data::Array { element, .. } | Data::List { element, .. }) = &*data
                            else {
                                return Err(Self::wrong_type(expr.place, &data, &Data::BIT));
                            };
                            size = size.with(Self::size_of_data(element, expr.place)?);
                        }
                    }
                }
                Choice::Range(low, high) => {
                    size = size.with(self.size(scope, low)?).with(self.size(scope, high)?);
                }
                _ => {}
            }
            members.push(choice);
        }
        let id = self.lower(scope, value, size)?;
        self.kept_once(id, place, |this, id| {
            let mut found = Vec::new();
            for choice in members {
                this.member_tests(scope, (id, size), choice, &mut found)?;
            }
            this.balanced(Binary::OrElse, found, place)
        })
    }

    fn member_tests(
        &mut self,
        scope: ScopeId,
        (value, size): (ExprId, Size),
        choice: &Choice,
        found: &mut Vec<ExprId>,
    ) -> Checked<()> {
        let place = choice.place();
        match choice {
            Choice::One(expr) => {
                let data = self.kind_of(scope, expr)?;
                if let Some(Data::List { element, .. }) = data.as_deref() {
                    found.push(self.is_in_list(scope, value, expr, element, place)?);
                    return Ok(());
                }
                let mut items = Vec::new();
                match data.as_deref() {
                    Some(Data::Array { extent, element }) if element.is_single() => {
                        let array = self.raw(scope, expr)?;
                        let width = element.width() as u32;
                        for at in 0..extent.count() as u32 {
                            let part = self.cut(array, at * width, width, place)?;
                            items.push(self.resized(part, size.width, element.signed(), place)?);
                        }
                    }
                    _ => items.push(self.lower(scope, expr, size)?),
                }
                for item in items {
                    found.push(self.compared(Binary::Fits, value, item, size, place)?);
                }
            }
            Choice::Range(low, high) => {
                let low = self.lower(scope, low, size)?;
                let high = self.lower(scope, high, size)?;
                let above = self.compared(Binary::GreaterEqual, value, low, size, place)?;
                let below = self.compared(Binary::LessEqual, value, high, size, place)?;
                found.push(self.binary(Binary::AndAlso, above, below, false, place)?);
            }
            _ => return Err(Problem::unsupported(place, "this member of a set").into()),
        }
        Ok(())
    }

    /// The same for a text, which can be one of others, between two of them, or in a list.
    fn inside_texts(
        &mut self,
        scope: ScopeId,
        value: &Expr,
        set: &[Choice],
        place: Place,
    ) -> Checked<ExprId> {
        let id = self.text(scope, value)?;
        let text = Arc::new(Data::Text);
        let mut found = Vec::new();
        for choice in set {
            match choice {
                Choice::One(expr)
                    if self.kind_of(scope, expr)?.is_some_and(|data| !data.is_single()) =>
                {
                    found.push(self.is_in_list(scope, id, expr, &text, place)?);
                }
                Choice::One(expr) => {
                    let other = self.text(scope, expr)?;
                    found.push(self.binary(Binary::Equal, id, other, false, place)?);
                }
                Choice::Range(low, high) => {
                    let pair = [value.clone(), low.clone()];
                    let above = self.comparison(scope, Binary::GreaterEqual, &pair, place)?;
                    let pair = [value.clone(), high.clone()];
                    let below = self.comparison(scope, Binary::LessEqual, &pair, place)?;
                    found.push(self.binary(Binary::AndAlso, above, below, false, place)?);
                }
                _ => return Err(Problem::unsupported(place, "this member of a set").into()),
            }
        }
        self.balanced(Binary::OrElse, found, place)
    }

    fn compared(
        &mut self,
        operator: Binary,
        a: ExprId,
        b: ExprId,
        size: Size,
        place: Place,
    ) -> Checked<ExprId> {
        if size.is_real {
            return self.real_test(
                if operator == Binary::Fits { Binary::Equal } else { operator },
                a,
                b,
                place,
            );
        }
        self.binary(operator, a, b, size.signed, place)
    }

    /// Joins many values with few of them below each other.
    pub(super) fn balanced(
        &mut self,
        operator: Binary,
        mut list: Vec<ExprId>,
        place: Place,
    ) -> Checked<ExprId> {
        while list.len() > 1 {
            let mut next = Vec::with_capacity(list.len().div_ceil(2));
            for pair in list.chunks(2) {
                next.push(match *pair {
                    [a, b] => self.binary(operator, a, b, false, place)?,
                    _ => pair[0],
                });
            }
            list = next;
        }
        match list.first() {
            Some(id) => Ok(*id),
            None => self.constant(Bits::zero(1), false, place),
        }
    }

    /// Lets `build` use a value several times, which is calculated once.
    pub(super) fn kept_once(
        &mut self,
        value: ExprId,
        place: Place,
        build: impl FnOnce(&mut Self, ExprId) -> Checked<ExprId>,
    ) -> Checked<ExprId> {
        let node = &self.design.expr(value).node;
        let is_cheap = match node {
            Node::Constant(_) | Node::Signal(_) => true,
            Node::Read(location) => location.fixed().is_some(),
            _ => false,
        };
        if is_cheap {
            return build(self, value);
        }
        let (width, signed) = (self.design.expr(value).width, self.design.expr(value).signed);
        let outer = std::mem::take(&mut self.locals);
        let argument = self.hidden(width, place)?;
        let given = self.node(Node::Signal(argument), width, signed, place)?;
        let result = build(self, given)?;
        let (width, signed) = (self.design.expr(result).width, self.design.expr(result).signed);
        let out = self.hidden(width, place)?;
        self.locals = outer;
        let mut code = Code::default();
        code.push(Op::Assign(Box::new(super::statement::whole(out, width)), result), place);
        code.push(Op::End, place);
        let height = self.design.height_of_code(&code) + super::routine::CALL;
        self.design.codes.push(code);
        self.design.functions.push(Function {
            arguments: vec![argument],
            result: out,
            signed,
            locals: None,
            code: CodeId(self.design.codes.len() as u32 - 1),
            height,
            varies: true,
        });
        let id = crate::design::FunctionId(self.design.functions.len() as u32 - 1);
        self.folded(Node::Call(id, [value].into()), width, signed, place)
    }

    fn hidden(&mut self, width: u32, place: Place) -> Checked<crate::design::SignalId> {
        self.signal(u64::from(width), crate::design::Fill::Unknown, None, place)
    }

    /// `scope.function(...)`, if the name in front is that of a scope.
    pub(super) fn scoped_call(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Option<Expr>> {
        let ExprKind::Method(base, name, arguments) = &expr.kind else { return Ok(None) };
        let ExprKind::Name(word, choices) = &base.kind else { return Ok(None) };
        if self.scope_of(scope, base)?.is_none() {
            return Ok(None);
        }
        let (word, _) = self.joined(scope, word, choices)?;
        let text = format!("{}.{}", word.text, name.text).into();
        let kind = ExprKind::Call(Word { text, place: name.place }, arguments.clone());
        Ok(Some(Expr { kind, ..expr.clone() }))
    }

    /// The type of something with a method of this name.
    fn data_with_methods(
        &mut self,
        scope: ScopeId,
        base: &Expr,
        name: &Word,
    ) -> Checked<Arc<Data>> {
        let data = self.kind_of(scope, base)?;
        let fits = match data.as_deref() {
            Some(Data::Enum(_)) => {
                matches!(&*name.text, "first" | "last" | "next" | "prev" | "num" | "name")
            }
            Some(
                Data::Array { .. }
                | Data::List { .. }
                | Data::Map { .. }
                | Data::Text
                | Data::Handle(_),
            ) => true,
            _ => false,
        };
        data.filter(|_| fits).ok_or_else(|| {
            let message = format!("there is no function `{}` for this", name.text);
            Problem::error(code::UNKNOWN_NAME, name.place, message)
                .with_help(
                    "an enumeration has `first`, `last`, `next`, `prev`, `num` and `name`, and \
                     strings and arrays have functions too",
                )
                .into()
        })
    }

    fn method(
        &mut self,
        scope: ScopeId,
        base: &Expr,
        name: &Word,
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        if let Some(index) = self.item_index(scope, base, name)? {
            let (data, part) = (self.data_of_view(&index), Self::whole_target(&index));
            let location = part.parts.into_iter().next();
            let location = location.ok_or_else(|| Problem::unsupported(place, "this index"))?;
            return self.value_at(location, &data, place);
        }
        let data = self.data_with_methods(scope, base, name)?;
        let is_step = matches!(&*name.text, "next" | "prev") && matches!(*data, Data::Enum(_));
        // The elements of an array have fixed places, which needs no list.
        let is_simple = matches!(&*data, Data::Array { element, .. }
            if element.is_bits() && arguments.is_empty() && reduction(&name.text).is_some());
        match &*data {
            Data::Text => return self.text_method(scope, base, name, arguments),
            Data::Handle(class) => {
                return self.object_method(scope, (base, class), (name, arguments));
            }
            Data::List { .. } | Data::Map { .. } | Data::Array { .. } if !is_simple => {
                return self.list_method(scope, (base, &data), (name, arguments), None);
            }
            _ => {}
        }
        if arguments.len() > usize::from(is_step) {
            let message = format!("`{}` takes fewer arguments", name.text);
            return Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into());
        }
        match &*data {
            Data::Enum(names) => self.enum_method(scope, base, (&data, names), name, arguments),
            Data::Array { extent, element } => {
                let array = self.raw(scope, base)?;
                let width = element.width() as u32;
                let operator = reduction(&name.text).unwrap_or(Binary::Add);
                let mut parts = Vec::new();
                for at in 0..extent.count() as u32 {
                    parts.push(self.cut(array, at * width, width, place)?);
                }
                let id = self.balanced(operator, parts, place)?;
                self.with_sign(id, element.signed(), place)
            }
            _ => Err(Problem::unsupported(place, "this method").into()),
        }
    }

    /// `first`, `next` and the other functions of an enumeration.
    fn enum_method(
        &mut self,
        scope: ScopeId,
        base: &Expr,
        (data, names): (&Data, &Names),
        name: &Word,
        arguments: &[Expr],
    ) -> Checked<ExprId> {
        let place = name.place;
        let (members, signed) = (&names.members, names.base.signed());
        let fixed = match &*name.text {
            "first" => members.first().map(|(_, value)| value.clone()),
            "last" => members.last().map(|(_, value)| value.clone()),
            "num" => Some(Bits::number(INTEGER, members.len() as u64)),
            _ => None,
        };
        if let Some(bits) = fixed {
            return self.constant(bits, signed || &*name.text == "num", place);
        }
        // Something that is not among the names has the first value of its type, or no name.
        let (results, other): (Vec<Bits>, Bits) = if &*name.text == "name" {
            let width = Self::name_width(names, place)?.width;
            let text = |(name, _): &Member| Bits::text(name).resized(width, false);
            (members.iter().map(text).collect(), Bits::zero(width))
        } else {
            let steps = match arguments.first() {
                Some(steps) => self.whole_constant(scope, steps)?,
                None => 1,
            };
            let count = members.len() as i64;
            let steps = if &*name.text == "next" { steps % count } else { -(steps % count) };
            let to = |at: i64| members[(at + steps).rem_euclid(count) as usize].1.clone();
            ((0..count).map(to).collect(), data.first_bits())
        };
        let value = self.alone(scope, base)?;
        self.kept_once(value, place, |this, value| {
            this.looked_up(value, (members, &results, other), signed, place)
        })
    }

    /// The size of the longest name of an enumeration.
    fn name_width(names: &Names, place: Place) -> Checked<Size> {
        let longest = names.members.iter().map(|(name, _)| name.len()).max();
        Self::checked_width(longest.unwrap_or(1) as u64 * 8, place)
    }

    /// The result beside the member that is equal to a value.
    fn looked_up(
        &mut self,
        value: ExprId,
        (members, results, other): (&[Member], &[Bits], Bits),
        signed: bool,
        place: Place,
    ) -> Checked<ExprId> {
        let width = other.width();
        let zero = self.constant(Bits::zero(width), false, place)?;
        let (mut found, mut chosen) = (Vec::new(), Vec::new());
        for ((_, member), result) in members.iter().zip(results) {
            let member = self.constant(member.clone(), false, place)?;
            let is_it = self.binary(Binary::Same, value, member, false, place)?;
            let result = self.constant(result.clone(), false, place)?;
            found.push(is_it);
            chosen.push(self.node(
                Node::Conditional([is_it, result, zero]),
                width,
                false,
                place,
            )?);
        }
        let is_member = self.balanced(Binary::Or, found, place)?;
        let result = self.balanced(Binary::Or, chosen, place)?;
        let other = self.constant(other, false, place)?;
        self.node(Node::Conditional([is_member, result, other]), width, signed, place)
    }

    /// The ranges of a type from the left, and how many of them are unpacked.
    pub(super) fn dimensions(data: &Data) -> (Vec<Extent>, usize) {
        let (mut found, mut unpacked) = (Vec::new(), 0);
        let mut at = Some(Arc::new(data.clone()));
        while let Some(data) = at {
            at = match &*data {
                Data::Array { extent, element } => {
                    unpacked += 1;
                    found.push(*extent);
                    Some(element.clone())
                }
                Data::Packed { extent, element, .. } => {
                    found.push(*extent);
                    Some(element.clone())
                }
                Data::Bits { extent, .. } => {
                    found.extend(*extent);
                    None
                }
                Data::Record(members) if members.is_packed => {
                    found.push(Extent { left: data.width() as i64 - 1, right: 0 });
                    None
                }
                Data::Enum(names) => Some(names.base.clone()),
                _ => None,
            };
        }
        (found, unpacked)
    }

    /// The size of a system function that only SystemVerilog has.
    pub(super) fn query_size(name: &str, arguments: &[Expr]) -> Option<Size> {
        match (name, arguments.len()) {
            ("$bits" | "$countones", 1) => Some(Size::WHOLE),
            ("$onehot" | "$onehot0" | "$isunknown", 1) => Some(Size::BIT),
            (name, 1 | 2) if QUERIES.contains(&name) => Some(Size::WHOLE),
            _ => None,
        }
    }

    pub(super) fn query(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        let value = &arguments[0];
        let number = |this: &mut Self, value: i64| {
            this.constant(Bits::number(64, value as u64).resized(INTEGER, true), true, place)
        };
        match &*word.text {
            "$bits" => {
                let data = self.type_of(scope, value)?;
                if data.is_pooled() {
                    let what = format!("`$bits` of {}", data.name());
                    return Err(Problem::unsupported(place, what).into());
                }
                return number(self, data.width() as i64);
            }
            "$countones" | "$onehot" | "$onehot0" => {
                let value = self.alone(scope, value)?;
                let count = self.unary(Unary::Ones, value, place)?;
                let operator = match &*word.text {
                    "$countones" => return Ok(count),
                    "$onehot" => Binary::Equal,
                    _ => Binary::LessEqual,
                };
                let one = number(self, 1)?;
                return self.binary(operator, count, one, true, place);
            }
            "$isunknown" => {
                let value = self.alone(scope, value)?;
                let odd = self.unary(Unary::Xor, value, place)?;
                let unknown = self.constant(Bits::unknown(1), false, place)?;
                return self.binary(Binary::Same, odd, unknown, false, place);
            }
            _ => {}
        }
        let data = self.type_of(scope, value)?;
        if matches!(*data, Data::List { .. }) && arguments.len() == 1 {
            return self.list_query(scope, word, value);
        }
        if data.is_pooled() && !matches!(*data, Data::Array { .. }) {
            let what = format!("`{}` of {}", word.text, data.name());
            return Err(Problem::unsupported(place, what).into());
        }
        let (extents, unpacked) = Self::dimensions(&data);
        match &*word.text {
            "$dimensions" => return number(self, extents.len() as i64),
            "$unpacked_dimensions" => return number(self, unpacked as i64),
            _ => {}
        }
        let at = match arguments.get(1) {
            Some(at) => self.whole_constant(scope, at)?,
            None => 1,
        };
        let extent = usize::try_from(at - 1).ok().and_then(|at| extents.get(at));
        let Some(extent) = extent else {
            let message = format!("this has {} dimensions, and no number {at}", extents.len());
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        };
        let (left, right) = (extent.left, extent.right);
        number(
            self,
            match &*word.text {
                "$left" => left,
                "$right" => right,
                "$low" => left.min(right),
                "$high" => left.max(right),
                "$increment" => i64::from(left >= right) * 2 - 1,
                _ => extent.count() as i64,
            },
        )
    }
}
