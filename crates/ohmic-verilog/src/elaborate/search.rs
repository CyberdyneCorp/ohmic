//! The methods of arrays, lists and maps that go through all elements, IEEE 1800-2017, 7.12.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::data::Data;
use super::declare::Shape;
use super::scope::{ScopeId, Symbol, View};
use crate::design::ExprId;
use crate::pooled::{ArrayShape, NUMBER_WIDTH, Order, Pooled, Search, SearchKind};
use crate::problem::Checked;
use crate::tree::{Expr, ExprKind, Kind, Word};

/// The element of a search, whose name is `item` if the text gives no other.
#[derive(Clone)]
pub(super) struct Iterated {
    index: View,
    /// Whether its index is the number of the element.
    is_plain: bool,
}

impl Elaborator<'_> {
    /// Signals for an element and its index.
    pub(super) fn iterator(
        &mut self,
        element: &Arc<Data>,
        key: &Data,
        place: Place,
    ) -> Checked<(View, View)> {
        Ok((
            self.private_variable(element, place)?,
            self.private_variable(&Arc::new(key.clone()), place)?,
        ))
    }

    /// A variable of any type that no other process sees.
    pub(super) fn private_variable(&mut self, data: &Arc<Data>, place: Place) -> Checked<View> {
        let typed = Self::typed_data(data.clone(), None)?;
        let shape = Shape {
            kind: typed.kind.unwrap_or(Kind::Reg),
            signed: typed.signed,
            vector: typed.vector,
            arrays: typed.arrays,
            data: typed.data,
        };
        let view = self.shaped(&shape, place)?;
        self.state.private.insert(view.signal);
        Ok(view)
    }

    /// Lets `work` see the element of a search under its name.
    fn within<T>(
        &mut self,
        scope: ScopeId,
        data: &Data,
        name: Option<&Expr>,
        place: Place,
        work: impl FnOnce(&mut Self, ScopeId) -> Checked<T>,
    ) -> Checked<(View, View, T)> {
        let word = match name {
            None => Word { text: "item".into(), place },
            Some(Expr { kind: ExprKind::Name(word, choices), .. }) if choices.is_empty() => {
                word.clone()
            }
            Some(other) => {
                let message = "a name for the element belongs here";
                return Err(Problem::error(code::SYNTAX, other.place, message).into());
            }
        };
        let (element, key, is_plain) = match data {
            Data::Array { extent, element } => {
                (element, Arc::new(Data::int()), extent.left == 0 && extent.right >= 0)
            }
            Data::List { element, .. } => (element, Arc::new(Data::int()), true),
            Data::Map { key, element } => (element, key.clone(), true),
            other => return Err(Self::no_method(&word, other)),
        };
        let (item, index) = self.iterator(element, &key, place)?;
        let inner = self.inner_scope(scope, &word.text, place)?;
        self.enter(inner, &word, Symbol::Signal(item.clone()))?;
        let iterated = Iterated { index: index.clone(), is_plain };
        self.state.iterators.insert(item.signal, iterated);
        let result = work(self, inner)?;
        Ok((item, index, result))
    }

    /// The index of the present element, if a method is `index` of one.
    pub(super) fn item_index(
        &mut self,
        scope: ScopeId,
        base: &Expr,
        name: &Word,
    ) -> Checked<Option<View>> {
        let ExprKind::Name(word, choices) = &base.kind else { return Ok(None) };
        if &*name.text != "index" || !choices.is_empty() {
            return Ok(None);
        }
        let Some((_, Symbol::Signal(view))) = self.find(scope, &word.text) else { return Ok(None) };
        let Some(iterated) = self.state.iterators.get(&view.signal).cloned() else {
            return Ok(None);
        };
        if !iterated.is_plain {
            let what = "the index in an array whose first index is not 0";
            return Err(Problem::unsupported(name.place, what).into());
        }
        Ok(Some(iterated.index))
    }

    /// The type of the expression after `with`.
    pub(super) fn with_type(
        &mut self,
        scope: ScopeId,
        data: &Data,
        name: Option<&Expr>,
        with: &Expr,
    ) -> Checked<Arc<Data>> {
        let key = (scope, with.place);
        if let Some(known) = self.state.with_kinds.get(&key) {
            return Ok(known.clone());
        }
        let (.., found) =
            self.within(scope, data, name, with.place, |this, inner| this.type_of(inner, with))?;
        self.state.with_kinds.insert(key, found.clone());
        Ok(found)
    }

    pub(super) fn search_of(
        &mut self,
        scope: ScopeId,
        data: &Data,
        (kind, name, arguments): (SearchKind, &Word, &[Expr]),
        with: Option<&Expr>,
    ) -> Checked<(Search, Arc<Data>)> {
        let place = name.place;
        let needs_test = matches!(
            kind,
            SearchKind::All
                | SearchKind::First
                | SearchKind::Last
                | SearchKind::AllIndices
                | SearchKind::FirstIndex
                | SearchKind::LastIndex
        );
        if needs_test && with.is_none() {
            let message = format!("`{}` needs a condition: `with (item > 3)`", name.text);
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        if arguments.len() > 1 {
            let what = "a second name for the index of an element";
            return Err(Problem::unsupported(place, what).into());
        }
        if !arguments.is_empty() && with.is_none() {
            let message = format!("`{}` takes a name only in front of `with`", name.text);
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        let wants_index = matches!(
            kind,
            SearchKind::AllIndices
                | SearchKind::FirstIndex
                | SearchKind::LastIndex
                | SearchKind::UniqueIndices
        );
        if wants_index
            && let Data::Array { extent, .. } = data
            && (extent.left != 0 || extent.right < 0)
        {
            let what = format!("`{}` in an array whose first index is not 0", name.text);
            return Err(Problem::unsupported(place, what).into());
        }
        let (item, index, value) =
            self.within(scope, data, arguments.first(), place, |this, inner| {
                let Some(with) = with else { return Ok(None) };
                if needs_test {
                    return this.condition(inner, with).map(|id| Some((id, Arc::new(Data::BIT))));
                }
                let own = this.type_of(inner, with)?;
                this.for_data(inner, with, &own).map(|id| Some((id, own)))
            })?;
        let own = match &value {
            Some((_, own)) => own.clone(),
            None => self.data_of_view(&item),
        };
        let is_unique = matches!(kind, SearchKind::Unique | SearchKind::UniqueIndices);
        if !needs_test && !own.is_single() && (!is_unique || own.is_pooled()) {
            let message = format!("`{}` compares single values, not {}", name.text, own.name());
            return Err(Problem::error(code::WRONG_TYPE, place, message)
                .with_help("`with (item.member)` says what counts")
                .into());
        }
        let order = match &*own {
            Data::Real => Order::Real,
            Data::Text => Order::Text,
            other => Order::Number(other.signed()),
        };
        let keys = if let Data::Map { key, .. } = data { Some(key.keys()) } else { None };
        let (item, index) = (item.signal, index.signal);
        let with = value.map(|(id, _)| id);
        Ok((Search { kind, item, index, with, order, keys }, own))
    }

    pub(super) fn search(
        &mut self,
        scope: ScopeId,
        (base, data): (&Expr, &Data),
        (kind, name, arguments): (SearchKind, &Word, &[Expr]),
        with: Option<&Expr>,
    ) -> Checked<ExprId> {
        let place = name.place;
        let own = self.raw(scope, base)?;
        let list = if let Data::Array { extent, element } = data {
            let shape = ArrayShape { count: extent.count() as u32, width: element.width() as u32 };
            self.pooled(Pooled::OfArray(shape), vec![own], (NUMBER_WIDTH, false), place)?
        } else {
            own
        };
        let (search, value) = self.search_of(scope, data, (kind, name, arguments), with)?;
        let size = match kind {
            SearchKind::Fold(operator) => {
                let is_sum =
                    matches!(operator, crate::tree::Binary::Add | crate::tree::Binary::Multiply);
                if *value == Data::Text || *value == Data::Real && !is_sum {
                    let message = format!("`{}` does not take {}", name.text, value.name());
                    return Err(Problem::error(code::WRONG_TYPE, place, message).into());
                }
                (value.width() as u32, value.signed())
            }
            _ => (NUMBER_WIDTH, false),
        };
        self.pooled(Pooled::Search(Arc::new(search)), vec![list], size, place)
    }
}
