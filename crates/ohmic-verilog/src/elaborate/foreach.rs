//! `foreach` through what changes its size, IEEE 1800-2017, 12.7.3.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::data::Data;
use super::scope::{ScopeId, Symbol, View};
use crate::bits::Bits;
use crate::design::{Effect, Node, Op, Target};
use crate::number::INTEGER;
use crate::pooled::{Pooled, Step, Walk};
use crate::problem::Checked;
use crate::tree::{Binary, Choice, Expr, ExprKind, Statement, Word};

impl Elaborator<'_> {
    pub(super) fn for_each_changing(
        &mut self,
        scope: ScopeId,
        (array, data): (&Expr, &Arc<Data>),
        names: &[Option<Word>],
        body: &Statement,
        place: Place,
    ) -> Checked<()> {
        let other = self.named(scope, array)?;
        let array = other.as_ref().unwrap_or(array);
        if !matches!(array.kind, ExprKind::Name(..)) {
            let what = "`foreach` through something that is no variable";
            return Err(Problem::unsupported(array.place, what).into());
        }
        let inner = self.unnamed_scope(scope, (&[], false), place)?;
        self.breakable(|this| this.one_dimension(inner, (array, data), names, body, place))
    }

    /// The variable for an index, which only the loop changes.
    fn loop_variable(&mut self, scope: ScopeId, name: &Word, data: &Arc<Data>) -> Checked<View> {
        if let Some(Symbol::Signal(view)) = self.scope(scope).names.get(&name.text)
            && self.is_private(view)
        {
            return Ok(view.clone());
        }
        let view = self.private_variable(data, name.place)?;
        self.state.constants.insert(view.signal);
        self.enter(scope, name, Symbol::Signal(view.clone()))?;
        Ok(view)
    }

    fn one_dimension(
        &mut self,
        scope: ScopeId,
        (array, data): (&Expr, &Arc<Data>),
        names: &[Option<Word>],
        body: &Statement,
        place: Place,
    ) -> Checked<()> {
        let Some((name, rest)) = names.split_first() else {
            return self.loop_body(scope, body);
        };
        let Some(name) = name else {
            if rest.is_empty() {
                return self.loop_body(scope, body);
            }
            let what = "a `foreach` that leaves out an index in front of another one";
            return Err(Problem::unsupported(place, what).into());
        };
        let element = match &**data {
            Data::Text => Arc::new(Data::byte()),
            Data::List { element, .. }
            | Data::Map { element, .. }
            | Data::Array { element, .. } => element.clone(),
            other => {
                let message = format!("{} has no index for `{}`", other.name(), name.text);
                return Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into());
            }
        };
        let ExprKind::Name(word, choices) = &array.kind else { return Ok(()) };
        let index = Expr { kind: ExprKind::Name(name.clone(), Vec::new()), place, height: 0 };
        let mut choices = choices.clone();
        choices.push(Choice::One(index));
        let kind = ExprKind::Name(word.clone(), choices);
        let inner = Expr { kind, place: array.place, height: array.height.saturating_add(1) };
        if let Data::Map { key, .. } = &**data {
            let view = self.loop_variable(scope, name, key)?;
            return self.keys(scope, (array, key, &view), place, |this| {
                this.one_dimension(scope, (&inner, &element), rest, body, place)
            });
        }
        let view = self.loop_variable(scope, name, &Arc::new(Data::int()))?;
        self.numbers(scope, (array, data, &view), place, |this| {
            this.one_dimension(scope, (&inner, &element), rest, body, place)
        })
    }

    /// A loop through the numbers of all elements that are there at each turn.
    fn numbers(
        &mut self,
        scope: ScopeId,
        (array, data, view): (&Expr, &Data, &View),
        place: Place,
        work: impl FnOnce(&mut Self) -> Checked<()>,
    ) -> Checked<()> {
        let number = |this: &mut Self, value: i64| {
            this.constant(Bits::number(64, value as u64).resized(INTEGER, true), true, place)
        };
        let (first, end, step) = match data {
            Data::Array { extent, .. } => {
                let step = if extent.falls() { -1 } else { 1 };
                (extent.left, number(self, extent.right + step)?, step)
            }
            _ => {
                let list = self.raw(scope, array)?;
                let op = if *data == Data::Text {
                    self.design.exprs[list.index()].is_text = true;
                    Pooled::Length
                } else {
                    Pooled::Size
                };
                (0, self.pooled(op, vec![list], (INTEGER, true), place)?, 1)
            }
        };
        let index = self.node(Node::Signal(view.signal), INTEGER, true, place)?;
        let first = number(self, first)?;
        self.push(Op::Assign(Box::new(Self::whole_target(view)), first), place)?;
        let start = self.code.next();
        let is_inside = if step > 0 { Binary::Less } else { Binary::Greater };
        let is_inside = self.binary(is_inside, index, end, true, place)?;
        let out = self.push(Op::Unless(is_inside, 0), place)?;
        work(self)?;
        let step = number(self, step)?;
        let next = self.binary(Binary::Add, index, step, true, place)?;
        self.push(Op::Assign(Box::new(Self::whole_target(view)), next), place)?;
        self.push(Op::Jump(start), place)?;
        self.code.land(out);
        Ok(())
    }

    /// A loop through the keys of a map.
    fn keys(
        &mut self,
        scope: ScopeId,
        (array, key, view): (&Expr, &Data, &View),
        place: Place,
        work: impl FnOnce(&mut Self) -> Checked<()>,
    ) -> Checked<()> {
        let map = self.raw(scope, array)?;
        let target = Self::whole_target(view);
        let location = target.parts[0].clone();
        let from = self.value_at(location, key, place)?;
        let walk = |this: &mut Self, target: Target, step| {
            let walk = Walk { map, keys: key.keys(), from, target, step };
            this.node(Node::Effect(Arc::new(Effect::Walk(walk))), INTEGER, true, place)
        };
        let first = walk(self, target.clone(), Step::First)?;
        let next = walk(self, target, Step::Next)?;
        let out = self.push(Op::Unless(first, 0), place)?;
        let start = self.code.next();
        work(self)?;
        let end = self.push(Op::Unless(next, 0), place)?;
        self.push(Op::Jump(start), place)?;
        self.code.land(out);
        self.code.land(end);
        Ok(())
    }

    /// A port that a net has to carry cannot have a string or a list.
    pub(super) fn no_changing_port(data: Option<&Arc<Data>>, word: &Word) -> Checked<()> {
        match data.filter(|data| data.is_pooled()) {
            Some(data) => {
                let what = format!("{} as a port of a module", data.name());
                Err(Problem::unsupported(word.place, what)
                    .with_help(
                        "read the variable by its name in the hierarchy, or use an interface",
                    )
                    .into())
            }
            None => Ok(()),
        }
    }
}
