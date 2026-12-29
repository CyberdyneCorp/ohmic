//! Dynamic arrays, queues and associative arrays, IEEE 1800-2017, 7.5 to 7.10.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::data::Data;
use super::scope::{Role, ScopeId};
use crate::bits::Bits;
use crate::design::{Effect, ExprId, Location, Node, Op, SignalId, Target};
use crate::number::INTEGER;
use crate::pooled::{ArrayShape, Hop, HopKind, NUMBER_WIDTH, Pooled, Pop, SearchKind, Step, Walk};
use crate::problem::Checked;
use crate::tree::{Binary, Choice, Expr, ExprKind, Key, Range, RangeForm, Unary, Word};

/// `int`
const WHOLE: (u32, bool) = (INTEGER, true);

/// The way to a part of a signal, perhaps through numbers of the pool.
pub(super) struct Way {
    /// The part in what the last number stands for, or in the signal itself.
    pub(super) here: Location,
    /// What came before, and the hops, whose last one leads to `here`.
    before: Option<Location>,
}

impl Way {
    pub(super) const fn new(here: Location) -> Self {
        Self { here, before: None }
    }

    /// Goes on in an element of the list, map or text that is here.
    fn hop(&mut self, kind: HopKind, index: ExprId, missing: Bits) {
        let mut here = std::mem::replace(&mut self.here, Location::whole(SignalId(0), 0));
        (here.vector, here.width) = (NUMBER_WIDTH, NUMBER_WIDTH);
        let hop = Hop { kind, index, inside: Location::whole(SignalId(0), 0), missing };
        match &mut self.before {
            Some(before) => {
                if let Some(last) = before.hops.last_mut() {
                    last.inside = here;
                }
                before.hops.push(hop);
            }
            None => {
                here.hops.push(hop);
                self.before = Some(here);
            }
        }
    }

    /// The whole way as one location.
    pub(super) fn location(self) -> Location {
        let Some(mut before) = self.before else { return self.here };
        before.width = self.here.width;
        if let Some(last) = before.hops.last_mut() {
            last.inside = self.here;
        }
        before
    }

    /// Where the number is that stands here.
    fn number(&self) -> Location {
        let mut here = self.here.clone();
        (here.vector, here.width) = (NUMBER_WIDTH, NUMBER_WIDTH);
        Self { here, before: self.before.clone() }.location()
    }
}

/// The function that a method of a list or map is.
pub(super) fn searches(name: &str) -> Option<SearchKind> {
    Some(match name {
        "find" => SearchKind::All,
        "find_first" => SearchKind::First,
        "find_last" => SearchKind::Last,
        "find_index" => SearchKind::AllIndices,
        "find_first_index" => SearchKind::FirstIndex,
        "find_last_index" => SearchKind::LastIndex,
        "min" => SearchKind::Least,
        "max" => SearchKind::Greatest,
        "unique" => SearchKind::Unique,
        "unique_index" => SearchKind::UniqueIndices,
        "sum" => SearchKind::Fold(Binary::Add),
        "product" => SearchKind::Fold(Binary::Multiply),
        "and" => SearchKind::Fold(Binary::And),
        "or" => SearchKind::Fold(Binary::Or),
        "xor" => SearchKind::Fold(Binary::Xor),
        _ => return None,
    })
}

/// What a message about an unknown method says.
const fn methods(data: &Data) -> &'static str {
    match data {
        Data::Text => {
            "a string has `len`, `getc`, `substr`, `toupper`, `tolower`, `compare`, `icompare`, `atoi` and its \
             relatives, and as statements `putc`, `itoa` and its relatives"
        }
        _ => {
            "`size`, `find` and its relatives, `min`, `max`, `unique`, `sum`, `product`, `and`, `or` and `xor` \
             have a value. `delete`, `insert`, `push_back`, `push_front`, `reverse`, `sort`, `rsort` and `shuffle` \
             are statements. A queue has `pop_front` and `pop_back` too, and an associative array `num`, `exists`, \
             `first`, `last`, `next` and `prev`"
        }
    }
}

impl Elaborator<'_> {
    /// The key of `[int]`, if a range has a type.
    fn key_type(&mut self, scope: ScopeId, range: &Range) -> Checked<Option<Arc<Data>>> {
        if range.form != RangeForm::Length || !self.around.is_system {
            return Ok(None);
        }
        let ExprKind::Binary(_, operands) = &range.right.kind else { return Ok(None) };
        let Some(key) = self.type_named(scope, &operands[0])? else { return Ok(None) };
        if !key.is_bits() && *key != Data::Text {
            let what = format!("an associative array whose keys are {}", key.name());
            return Err(Problem::unsupported(operands[0].place, what).into());
        }
        Ok(Some(key))
    }

    /// Whether a range has no fixed number of elements.
    pub(super) fn is_dynamic(&mut self, scope: ScopeId, range: &Range) -> Checked<bool> {
        Ok(matches!(range.form, RangeForm::Open | RangeForm::Queue { .. })
            || self.key_type(scope, range)?.is_some())
    }

    /// An unpacked array of any kind.
    pub(super) fn array_of(
        &mut self,
        scope: ScopeId,
        range: &Range,
        element: Arc<Data>,
    ) -> Checked<Data> {
        if let Some(key) = self.key_type(scope, range)? {
            return Ok(Data::Map { key, element });
        }
        let queue = match range.form {
            RangeForm::Open => None,
            RangeForm::Queue { is_bounded: false } => Some(None),
            RangeForm::Queue { is_bounded: true } => {
                let last = self.whole_constant(scope, &range.right)?;
                let count = u32::try_from(last).ok().filter(|last| *last < 1 << 22);
                let Some(last) = count else {
                    let message = "the greatest index of a queue is a number from 0 to 4194303";
                    let place = range.right.place;
                    return Err(Problem::error(code::BAD_CONSTANT, place, message).into());
                };
                Some(Some(last + 1))
            }
            _ => return Ok(Data::Array { extent: self.extent(scope, range)?, element }),
        };
        Ok(Data::List { element, queue })
    }

    /// The way through an index into a list, a map or a text.
    pub(super) fn hop_into(
        &mut self,
        scope: ScopeId,
        way: &mut Way,
        data: &Data,
        choice: &Choice,
    ) -> Checked<()> {
        let Choice::One(index) = choice else {
            let what = format!("a part of {} here", data.name());
            return Err(Problem::unsupported(choice.place(), what).into());
        };
        let place = index.place;
        match data {
            Data::Map { key, element } => {
                let index = self.for_data(scope, index, key)?;
                way.hop(HopKind::Map(key.keys()), index, element.first_bits());
            }
            Data::List { element, queue } => {
                self.state.lasts.push(way.number());
                let index = self.alone(scope, index);
                self.state.lasts.pop();
                let kind = queue.map_or(HopKind::Element, HopKind::Queue);
                way.hop(kind, index?, element.first_bits());
            }
            _ => {
                let index = self.inside(place, |this| this.alone(scope, index))?;
                way.hop(HopKind::Character, index, Bits::zero(8));
            }
        }
        Ok(())
    }

    /// `$` in an index: the number of the last element.
    pub(super) fn last_index(&mut self, place: Place) -> Checked<ExprId> {
        let Some(location) = self.state.lasts.last().cloned() else {
            let message = "`$` is the last element in the index of a queue";
            return Err(Problem::error(code::NOT_HERE, place, message).into());
        };
        let list = self.node(Node::Read(Box::new(location)), NUMBER_WIDTH, false, place)?;
        let size = self.pooled(Pooled::Size, vec![list], WHOLE, place)?;
        let one = self.constant(Bits::number(INTEGER, 1), true, place)?;
        self.binary(Binary::Subtract, size, one, true, place)
    }

    /// `queue[a:b]`, if the last brackets choose a part of a list.
    pub(super) fn list_part(
        &mut self,
        scope: ScopeId,
        word: &Word,
        choices: &[Choice],
        place: Place,
    ) -> Checked<Option<ExprId>> {
        let Some((Choice::Range(from, to), before)) = choices.split_last() else {
            return Ok(None);
        };
        if !matches!(*self.data_of_name(scope, word, before)?, Data::List { .. }) {
            return Ok(None);
        }
        let list = self.read_part(scope, word, before, place)?;
        let location = match &self.design.expr(list).node {
            Node::Signal(signal) => Location::whole(*signal, NUMBER_WIDTH),
            Node::Read(location) => (**location).clone(),
            _ => return Err(Problem::unsupported(place, "a part of this list").into()),
        };
        self.state.lasts.push(location);
        let ends = [self.alone(scope, from), self.alone(scope, to)];
        self.state.lasts.pop();
        let [from, to] = ends;
        let operands = vec![list, from?, to?];
        self.pooled(Pooled::Slice, operands, (NUMBER_WIDTH, false), place).map(Some)
    }

    /// An empty list.
    fn nothing(&mut self, place: Place) -> Checked<ExprId> {
        self.constant(Bits::zero(NUMBER_WIDTH), false, place)
    }

    fn list_node(&mut self, op: Pooled, operands: Vec<ExprId>, place: Place) -> Checked<ExprId> {
        self.pooled(op, operands, (NUMBER_WIDTH, false), place)
    }

    /// A list that has no more elements than its type allows.
    fn shortened(&mut self, id: ExprId, to: &Data, place: Place) -> Checked<ExprId> {
        match to {
            Data::List { queue: Some(Some(most)), .. } => {
                self.list_node(Pooled::Limit(*most), vec![id], place)
            }
            _ => Ok(id),
        }
    }

    /// The value of an expression as a list.
    pub(super) fn list(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        (to, element): (&Data, &Arc<Data>),
    ) -> Checked<ExprId> {
        let place = expr.place;
        let id = match &expr.kind {
            ExprKind::Pattern(pattern) if pattern.kind.is_none() => {
                if pattern.items.iter().any(|(key, _)| !matches!(key, Key::Next)) {
                    let what = "a key in the pattern of a list";
                    return Err(Problem::unsupported(place, what).into());
                }
                let mut values = Vec::new();
                for value in self.in_order(scope, pattern)? {
                    values.push(self.for_data(scope, value, element)?);
                }
                let spreads = vec![false; values.len()].into();
                self.list_node(Pooled::List(spreads), values, place)?
            }
            ExprKind::Concat(parts) => {
                let (mut values, mut spreads) = (Vec::new(), Vec::new());
                for part in parts {
                    let own = self.kind_of(scope, part)?;
                    let is_one = own.as_ref().is_some_and(|own| own.fits(element));
                    let spread =
                        own.filter(|_| !is_one).and_then(|own| Self::spread_of(&own, element));
                    spreads.push(spread.is_some());
                    values.push(match spread {
                        Some(list) => self.for_data(scope, part, &list)?,
                        None => self.for_data(scope, part, element)?,
                    });
                }
                self.list_node(Pooled::List(spreads.into()), values, place)?
            }
            ExprKind::New(count, old) if matches!(to, Data::List { queue: None, .. }) => {
                let mut operands = vec![self.alone(scope, count)?];
                if let Some(old) = old {
                    let list = Arc::new(Data::List { element: element.clone(), queue: None });
                    operands.push(self.for_data(scope, old, &list)?);
                }
                self.list_node(Pooled::Sized(element.first_bits()), operands, place)?
            }
            _ => match self.kind_of(scope, expr)?.as_deref() {
                Some(own @ Data::List { .. }) if own.fits(to) => self.raw(scope, expr)?,
                Some(Data::Array { extent, element: part }) if part.fits(element) => {
                    let shape =
                        ArrayShape { count: extent.count() as u32, width: part.width() as u32 };
                    let array = self.raw(scope, expr)?;
                    self.list_node(Pooled::OfArray(shape), vec![array], place)?
                }
                Some(own) => return Err(Self::wrong_type(place, own, to)),
                None => {
                    let message = format!("this is a single value, and {} belongs here", to.name());
                    return Err(Problem::error(code::WRONG_TYPE, place, message).into());
                }
            },
        };
        self.shortened(id, to, place)
    }

    /// The list that a part between braces gives all elements of.
    fn spread_of(own: &Data, element: &Arc<Data>) -> Option<Arc<Data>> {
        match own {
            Data::List { element: part, .. } | Data::Array { element: part, .. }
                if part.fits(element) =>
            {
                Some(Arc::new(Data::List { element: element.clone(), queue: Some(None) }))
            }
            _ => None,
        }
    }

    /// The value of an expression as an associative array.
    pub(super) fn map(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        (to, key, element): (&Data, &Arc<Data>, &Arc<Data>),
    ) -> Checked<ExprId> {
        let place = expr.place;
        let ExprKind::Pattern(pattern) = &expr.kind else {
            return match self.kind_of(scope, expr)? {
                Some(own) if own.fits(to) => self.raw(scope, expr),
                Some(own) => Err(Self::wrong_type(place, &own, to)),
                None => {
                    let message = "an associative array belongs here, or a pattern with its keys";
                    Err(Problem::error(code::WRONG_TYPE, place, message).into())
                }
            };
        };
        let (mut values, mut other) = (Vec::new(), None);
        for (at, value) in &pattern.items {
            let value = self.for_data(scope, value, element)?;
            match at {
                Key::Of(at) => values.extend([self.for_data(scope, at, key)?, value]),
                Key::Default => other = Some(value),
                Key::Next => {
                    let message = "every value of an associative array needs its key";
                    return Err(Problem::error(code::BAD_ARGUMENTS, place, message)
                        .with_help("write `'{\"a\": 1, \"b\": 2}`")
                        .into());
                }
            }
        }
        let op = Pooled::Map(key.keys(), other.is_some());
        let operands = other.into_iter().chain(values).collect();
        self.list_node(op, operands, place)
    }

    /// The elements of a list for an array that has as many.
    pub(super) fn array_of_list(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        to: &Data,
    ) -> Checked<Option<ExprId>> {
        let Data::Array { extent, element } = to else { return Ok(None) };
        let own = self.kind_of(scope, expr)?;
        let Some(Data::List { element: part, .. }) = own.as_deref() else { return Ok(None) };
        if !part.fits(element) {
            return Ok(None);
        }
        let list = self.raw(scope, expr)?;
        self.fixed_array(list, extent.count() as u32, element, expr.place).map(Some)
    }

    fn fixed_array(
        &mut self,
        list: ExprId,
        count: u32,
        element: &Data,
        place: Place,
    ) -> Checked<ExprId> {
        let shape = ArrayShape { count, width: element.width() as u32 };
        self.pooled(Pooled::ToArray(shape), vec![list], (shape.count * shape.width, false), place)
    }

    /// The type of what a method of a list, a map or an array gives, or nothing if it has none.
    pub(super) fn method_of_list(
        &mut self,
        scope: ScopeId,
        data: &Data,
        (name, arguments): (&Word, &[Expr]),
        with: Option<&Expr>,
    ) -> Checked<Option<Arc<Data>>> {
        let int = || Some(Arc::new(Data::int()));
        let queue = |element: &Arc<Data>| {
            Some(Arc::new(Data::List { element: element.clone(), queue: Some(None) }))
        };
        let (element, key) = match data {
            Data::List { element, .. } | Data::Array { element, .. } => {
                (element, Arc::new(Data::int()))
            }
            Data::Map { key, element } => (element, key.clone()),
            _ => return Ok(None),
        };
        let found = match (&*name.text, data) {
            ("size", Data::List { .. } | Data::Map { .. }) => int(),
            ("pop_front" | "pop_back", Data::List { queue: Some(_), .. }) => Some(element.clone()),
            ("num" | "exists" | "first" | "last" | "next" | "prev", Data::Map { .. }) => int(),
            (other, _) => match searches(other) {
                Some(SearchKind::Fold(_)) => match with {
                    Some(with) => Some(self.with_type(scope, data, arguments.first(), with)?),
                    None => Some(element.clone()),
                },
                Some(
                    SearchKind::AllIndices
                    | SearchKind::FirstIndex
                    | SearchKind::LastIndex
                    | SearchKind::UniqueIndices,
                ) => queue(&key),
                Some(_) => queue(element),
                None => None,
            },
        };
        Ok(found)
    }

    pub(super) fn no_method(name: &Word, data: &Data) -> Box<Problem> {
        let message = format!("{} has no method `{}`", data.name(), name.text);
        Problem::error(code::UNKNOWN_NAME, name.place, message).with_help(methods(data)).into()
    }

    fn takes(name: &Word, arguments: &[Expr], count: usize) -> Checked<()> {
        if arguments.len() == count {
            return Ok(());
        }
        let message = format!("`{}` takes {count} arguments, not {}", name.text, arguments.len());
        Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into())
    }

    /// The value of a method of a list, a map or an array.
    pub(super) fn list_method(
        &mut self,
        scope: ScopeId,
        (base, data): (&Expr, &Data),
        (name, arguments): (&Word, &[Expr]),
        with: Option<&Expr>,
    ) -> Checked<ExprId> {
        let place = name.place;
        if let Some(kind) = searches(&name.text) {
            return self.search(scope, (base, data), (kind, name, arguments), with);
        }
        if with.is_some() {
            let message = format!("`{}` takes no `with`", name.text);
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        match (&*name.text, data) {
            ("size" | "num", Data::List { .. } | Data::Map { .. }) => {
                Self::takes(name, arguments, 0)?;
                let list = self.raw(scope, base)?;
                self.pooled(Pooled::Size, vec![list], WHOLE, place)
            }
            ("exists", Data::Map { key, .. }) => {
                Self::takes(name, arguments, 1)?;
                let list = self.raw(scope, base)?;
                let at = self.for_data(scope, &arguments[0], key)?;
                self.pooled(Pooled::Has(key.keys()), vec![list, at], WHOLE, place)
            }
            ("pop_front" | "pop_back", Data::List { element, queue: Some(_) }) => {
                Self::takes(name, arguments, 0)?;
                let queue = self.raw(scope, base)?;
                let target = self.target(scope, base, Role::Variable)?;
                let is_front = &*name.text == "pop_front";
                let pop = Pop { queue, target, is_front, missing: element.first_bits() };
                let node = Node::Effect(Arc::new(Effect::Pop(pop)));
                self.node(node, element.width() as u32, element.signed(), place)
            }
            ("first" | "last" | "next" | "prev", Data::Map { key, .. }) => {
                Self::takes(name, arguments, 1)?;
                let step = match &*name.text {
                    "first" => Step::First,
                    "last" => Step::Last,
                    "next" => Step::Next,
                    _ => Step::Previous,
                };
                let own = self.kind_of(scope, &arguments[0])?;
                if !own.as_ref().is_some_and(|own| own.fits(key)) {
                    let message = "the variable for the key needs the type of the keys";
                    let place = arguments[0].place;
                    return Err(Problem::error(code::WRONG_TYPE, place, message).into());
                }
                let map = self.raw(scope, base)?;
                let target = self.target(scope, &arguments[0], Role::Variable)?;
                let from = self.for_data(scope, &arguments[0], key)?;
                let walk = Walk { map, keys: key.keys(), from, target, step };
                self.node(Node::Effect(Arc::new(Effect::Walk(walk))), WHOLE.0, WHOLE.1, place)
            }
            (
                "delete" | "insert" | "push_back" | "push_front" | "reverse" | "sort" | "rsort"
                | "shuffle",
                _,
            ) => {
                let message = format!("`{}` has no value, and is a statement", name.text);
                Err(Problem::error(code::NOT_HERE, place, message).into())
            }
            _ => Err(Self::no_method(name, data)),
        }
    }

    /// A method as a statement: one that changes its list, map or text. Returns whether it is one.
    pub(super) fn method_statement(&mut self, scope: ScopeId, expr: &Expr) -> Checked<bool> {
        let other = self.named(scope, expr)?;
        let expr = other.as_ref().unwrap_or(expr);
        let (call, with) = match &expr.kind {
            ExprKind::With(call, with) => (&**call, Some(&**with)),
            _ => (expr, None),
        };
        let ExprKind::Method(base, name, arguments) = &call.kind else { return Ok(false) };
        if self.scope_of(scope, base)?.is_some() {
            return Ok(false);
        }
        let Some(data) = self.kind_of(scope, base)? else { return Ok(false) };
        let place = name.place;
        match &*data {
            Data::Text if self.changed_text(scope, base, name, arguments)? => return Ok(true),
            Data::Handle(class)
                if self.object_statement(scope, (base, class), (name, arguments))? =>
            {
                return Ok(true);
            }
            Data::List { .. } | Data::Map { .. } | Data::Array { .. } => {
                if let Some((value, target)) =
                    self.changed(scope, (base, &data), (name, arguments), with)?
                {
                    self.push(Op::Assign(Box::new(target), value), place)?;
                    return Ok(true);
                }
            }
            _ => {}
        }
        // The value of a function is lost.
        let value = self.alone_or_list(scope, expr)?;
        let width = self.design.expr(value).width;
        let lost = self.signal(u64::from(width), crate::design::Fill::Unknown, None, place)?;
        let target = Box::new(super::statement::whole(lost, width));
        self.push(Op::Assign(target, value), place)?;
        Ok(true)
    }

    fn alone_or_list(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        match self.kind_of(scope, expr)? {
            Some(data) => self.for_data(scope, expr, &data),
            None => self.alone(scope, expr),
        }
    }

    /// The new value of a list or map after a method that changes it.
    fn changed(
        &mut self,
        scope: ScopeId,
        (base, data): (&Expr, &Arc<Data>),
        (name, arguments): (&Word, &[Expr]),
        with: Option<&Expr>,
    ) -> Checked<Option<(ExprId, Target)>> {
        let place = name.place;
        let is_queue = matches!(**data, Data::List { queue: Some(_), .. });
        let is_order = matches!(&*name.text, "reverse" | "sort" | "rsort" | "shuffle");
        let is_known = match (&*name.text, &**data) {
            ("delete", Data::List { .. } | Data::Map { .. }) => true,
            ("insert" | "push_back" | "push_front", _) => is_queue,
            (_, Data::List { .. } | Data::Array { .. }) => is_order,
            _ => false,
        };
        if !is_known {
            return Ok(None);
        }
        let target = self.target(scope, base, Role::Variable)?;
        if &*name.text == "delete" && arguments.is_empty() {
            return Ok(Some((self.nothing(place)?, target)));
        }
        let own = self.raw(scope, base)?;
        let value = match &**data {
            Data::Map { key, .. } => {
                Self::takes(name, arguments, 1)?;
                let at = self.for_data(scope, &arguments[0], key)?;
                self.list_node(Pooled::Forget(key.keys()), vec![own, at], place)?
            }
            Data::Array { extent, element } => {
                Self::takes(name, arguments, 0)?;
                let count = extent.count() as u32;
                let shape = ArrayShape { count, width: element.width() as u32 };
                let list = self.list_node(Pooled::OfArray(shape), vec![own], place)?;
                let list = self.ordered(scope, (list, data), name, with)?;
                self.fixed_array(list, count, element, place)?
            }
            _ if is_order => {
                Self::takes(name, arguments, 0)?;
                self.ordered(scope, (own, data), name, with)?
            }
            Data::List { element, .. } => {
                let zero = self.constant(Bits::zero(INTEGER), true, place)?;
                let count = if &*name.text == "insert" { 2 } else { 1 };
                Self::takes(name, arguments, count)?;
                let (op, operands) = match &*name.text {
                    "delete" if !is_queue => {
                        let message = "a dynamic array can only delete all of its elements";
                        return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
                    }
                    "delete" => (Pooled::Remove, vec![own, self.alone(scope, &arguments[0])?]),
                    "insert" => {
                        let at = self.alone(scope, &arguments[0])?;
                        let value = self.for_data(scope, &arguments[1], element)?;
                        (Pooled::Insert, vec![own, at, value])
                    }
                    "push_front" => {
                        let value = self.for_data(scope, &arguments[0], element)?;
                        (Pooled::Insert, vec![own, zero, value])
                    }
                    _ => {
                        let value = self.for_data(scope, &arguments[0], element)?;
                        (Pooled::Push, vec![own, value])
                    }
                };
                let list = self.list_node(op, operands, place)?;
                self.shortened(list, data, place)?
            }
            _ => return Ok(None),
        };
        Ok(Some((value, target)))
    }

    fn ordered(
        &mut self,
        scope: ScopeId,
        (list, data): (ExprId, &Data),
        name: &Word,
        with: Option<&Expr>,
    ) -> Checked<ExprId> {
        let op = match &*name.text {
            "reverse" => Pooled::Reverse,
            "shuffle" => Pooled::Shuffle,
            order => {
                let kind = SearchKind::Sort { falls: order == "rsort" };
                let search = self.search_of(scope, data, (kind, name, &[]), with)?;
                return self.list_node(Pooled::Search(Arc::new(search.0)), vec![list], name.place);
            }
        };
        if with.is_some() {
            let message = format!("`{}` takes no `with`", name.text);
            return Err(Problem::error(code::SYNTAX, name.place, message).into());
        }
        self.list_node(op, vec![list], name.place)
    }

    /// Whether a value is an element of a list.
    pub(super) fn is_in_list(
        &mut self,
        scope: ScopeId,
        value: ExprId,
        list: &Expr,
        element: &Arc<Data>,
        place: Place,
    ) -> Checked<ExprId> {
        let whole = Data::List { element: element.clone(), queue: Some(None) };
        let list = self.for_data(scope, list, &Arc::new(whole))?;
        let (item, index) = self.iterator(element, &Data::int(), place)?;
        let item_value =
            self.value_at(Self::whole_target(&item).parts.remove(0), element, place)?;
        let expr = self.design.expr(value);
        let (width, signed) = (expr.width, expr.signed && element.signed());
        let own = self.design.expr(item_value).width;
        let width = width.max(own);
        let a = self.resized(value, width, signed, place)?;
        let b = self.resized(item_value, width, signed, place)?;
        let operator = if **element == Data::Text { Binary::Equal } else { Binary::Fits };
        let test = self.binary(operator, a, b, signed, place)?;
        let search = crate::pooled::Search {
            kind: SearchKind::First,
            item: item.signal,
            index: index.signal,
            with: Some(test),
            order: crate::pooled::Order::Number(false),
            keys: None,
        };
        let found = self.list_node(Pooled::Search(Arc::new(search)), vec![list], place)?;
        let count = self.pooled(Pooled::Size, vec![found], WHOLE, place)?;
        self.unary(Unary::Or, count, place)
    }

    /// `$size`, `$left` and the like of a list, whose first index is 0.
    pub(super) fn list_query(
        &mut self,
        scope: ScopeId,
        name: &Word,
        list: &Expr,
    ) -> Checked<ExprId> {
        let place = name.place;
        let number = |this: &mut Self, value: i64| {
            this.constant(Bits::number(64, value as u64).resized(INTEGER, true), true, place)
        };
        let back = match &*name.text {
            "$size" => 0,
            "$right" | "$high" => 1,
            "$left" | "$low" => return number(self, 0),
            "$increment" => return number(self, -1),
            _ => {
                let what = format!("`{}` of something whose size changes", name.text);
                return Err(Problem::unsupported(place, what).into());
            }
        };
        let list = self.raw(scope, list)?;
        let size = self.pooled(Pooled::Size, vec![list], WHOLE, place)?;
        let back = number(self, back)?;
        self.binary(Binary::Subtract, size, back, true, place)
    }
}
