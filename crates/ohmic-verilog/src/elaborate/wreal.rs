//! Nets with real numbers (LRM 2.4, 3.7 and 6.5.3): which wires become them, and how ports join
//! them. In the store such a net is a vector with the 64 bits of its number; a range makes an
//! array of them.

use std::borrow::Cow;
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::declare::PortType;
use super::drive::Drive;
use super::module::for_each_item;
use super::scope::{Extent, Role, ScopeId, Symbol, View};
use crate::design::{Element, Node};
use crate::problem::Checked;
use crate::tree::{
    Choice, Declaration, Direction, Expr, ExprKind, Item, Kind, Module, NetKind, Type, Word,
};

pub(super) const NUMBER: Kind = Kind::Net(NetKind::Real);
/// The bits of a number.
pub(super) const BITS: Extent = Extent { left: 63, right: 0 };

/// Whether a file has nets or ports with real numbers at all.
pub(super) fn has_numbers(modules: &[Module]) -> bool {
    let mut found = false;
    for module in modules {
        for_each_item(&module.items, &mut |item| {
            let Item::Declaration(Declaration::Signals { kind, names, .. }) = item else { return };
            let is_port = || {
                let mut ports = module.ports.iter();
                ports.any(|port| names.iter().any(|declared| declared.name.text == port.text))
            };
            found |= kind.kind == Some(NUMBER) || kind.kind == Some(Kind::Real) && is_port();
        });
    }
    found
}

impl PortType {
    pub(super) fn has_number(&self) -> bool {
        self.kind == NUMBER || self.kind == Kind::Real
    }

    /// The same as a net with real numbers, whose range counts numbers.
    fn into_number(self) -> Self {
        Self { kind: NUMBER, signed: true, vector: Some(BITS), elements: self.vector, ..self }
    }
}

impl Elaborator<'_> {
    /// Whether a net of a module has a real number: it is declared so, or is a `wire` at a port
    /// that is.
    fn is_number_net(&mut self, module: usize, name: &Arc<str>, place: Place) -> Checked<bool> {
        let key = (module, name.clone());
        if let Some(known) = self.numbers.get(&key) {
            return Ok(*known);
        }
        // A module inside of itself is an error elsewhere.
        self.numbers.insert(key.clone(), false);
        let found = self.inside(place, |this| this.found_number(module, name, place))?;
        self.numbers.insert(key, found);
        Ok(found)
    }

    fn found_number(&mut self, module: usize, name: &Arc<str>, place: Place) -> Checked<bool> {
        let known = &self.around.modules[module];
        let is_port = known.ports.iter().any(|port| port.text == *name);
        let (mut is_number, mut is_wire) = (false, true);
        for_each_item(&known.items, &mut |item| {
            let Item::Declaration(Declaration::Signals { kind, names, .. }) = item else { return };
            if names.iter().any(|declared| declared.name.text == *name) {
                is_number |= kind.kind == Some(NUMBER) || is_port && kind.kind == Some(Kind::Real);
                is_wire &= matches!(kind.kind, None | Some(Kind::Net(NetKind::Wire)));
            }
        });
        if is_number || !is_wire {
            return Ok(is_number);
        }
        if self.around.is_mixed && self.discipline_of(module, name, place)?.is_some() {
            // An analog net meets the numbers at the ports.
            return Ok(false);
        }
        for (inner, port) in self.ports_at(module, name) {
            if self.is_number_net(inner, &port, place)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether a port of a module has a real number.
    pub(super) fn is_number_port(&mut self, module: usize, word: &Word) -> Checked<bool> {
        Ok(self.has_numbers && self.is_number_net(module, &word.text, word.place)?)
    }

    /// The type of a net, which a port may make one with a real number.
    pub(super) fn net_type<'t>(
        &mut self,
        scope: ScopeId,
        kind: &'t Type,
        word: &Word,
    ) -> Checked<Cow<'t, Type>> {
        let is_wire = matches!(kind.kind, Some(Kind::Net(NetKind::Wire)));
        let module = self.scope(scope).module;
        if !self.has_numbers || !is_wire || !self.is_number_net(module, &word.text, word.place)? {
            return Ok(Cow::Borrowed(kind));
        }
        Ok(Cow::Owned(Type { kind: Some(NUMBER), signed: false, ..kind.clone() }))
    }

    /// The range that counts the numbers of a net.
    pub(super) fn elements_of(&mut self, scope: ScopeId, kind: &Type) -> Checked<Option<Extent>> {
        if kind.kind != Some(NUMBER) {
            return Ok(None);
        }
        self.vector_extent(scope, kind.range.as_ref())
    }

    /// Gives a port of a module its final type.
    pub(super) fn number_port(
        &mut self,
        scope: ScopeId,
        word: &Word,
        port: &mut PortType,
    ) -> Checked<()> {
        if !self.has_numbers {
            return Ok(());
        }
        if port.kind == Kind::Real && port.direction == Direction::Input {
            port.kind = NUMBER;
        }
        let module = self.scope(scope).module;
        if port.kind == Kind::Net(NetKind::Wire)
            && self.is_number_net(module, &word.text, word.place)?
        {
            *port = port.clone().into_number();
        }
        Ok(())
    }

    /// The type of a port as the net outside of it makes it.
    pub(super) fn port_at<'p>(
        &self,
        outer: ScopeId,
        port: &'p PortType,
        expr: &Expr,
    ) -> Cow<'p, PortType> {
        if port.kind == Kind::Net(NetKind::Wire) && self.names_number_net(outer, expr) {
            return Cow::Owned(port.clone().into_number());
        }
        Cow::Borrowed(port)
    }

    fn names_number_net(&self, scope: ScopeId, expr: &Expr) -> bool {
        let ExprKind::Name(word, _) = &expr.kind else { return false };
        let found = self.find(scope, &word.text);
        matches!(found, Some((_, Symbol::Signal(view))) if self.is_number(view))
    }

    /// Whether a view shows a net with real numbers.
    pub(super) fn is_number(&self, view: &View) -> bool {
        self.design.signal(view.signal).net == Some(NetKind::Real)
    }

    /// Refuses a port with levels on a net with a real number.
    pub(super) fn no_level(&self, outer: ScopeId, word: &Word, expr: &Expr) -> Checked<()> {
        if !self.names_number_net(outer, expr) {
            return Ok(());
        }
        let message = format!(
            "the port `{}` has levels, and what is connected to it is a net with a real number",
            word.text
        );
        Err(Problem::error(code::WRONG_KIND, expr.place, message)
            .with_help("a `wire` or a `wreal` port fits, or `$realtobits` and `$bitstoreal`")
            .into())
    }

    /// Connects a port with a real number to something digital outside.
    pub(super) fn connect_number(
        &mut self,
        (outer, inner): (ScopeId, ScopeId),
        word: &Word,
        port: &PortType,
        expr: &Expr,
    ) -> Checked<()> {
        if let Some(view) = self.shared_numbers(outer, port, expr)? {
            return self.enter(inner, word, Symbol::Signal(view));
        }
        let wrong = |message: String| -> Box<Problem> {
            Problem::error(code::WRONG_KIND, expr.place, message).into()
        };
        if port.elements.is_some() || port.direction == Direction::Inout {
            let count = port.elements.unwrap_or(Extent::BIT).count();
            return Err(wrong(format!(
                "the port `{}` needs {count} of the nets with real numbers under one name",
                word.text
            )));
        }
        let own = self.own_port(inner, word, port)?;
        if port.direction == Direction::Input {
            let value = self.real(outer, expr)?;
            if !self.size(outer, expr)?.is_real && !self.design.reads_nothing(value) {
                let message = format!(
                    "the port `{}` takes a real number, and this has levels; `$itor` makes a \
                     number of them",
                    word.text
                );
                return Err(wrong(message));
            }
            return self.drive(outer, &Drive::PLAIN, &Self::whole_target(&own), value, expr.place);
        }
        let target = self.target(outer, expr, Role::Net)?;
        if !self.goal_of(&target, expr.place)?.is_real {
            return Err(wrong(format!(
                "the port `{}` gives a real number, and needs a `wreal` net",
                word.text
            )));
        }
        let value = self.node(Node::Signal(own.signal), own.width(), true, expr.place)?;
        self.drive(outer, &Drive::PLAIN, &target, value, expr.place)
    }

    /// The nets outside as the port sees them, if they can be the same signal.
    fn shared_numbers(
        &mut self,
        outer: ScopeId,
        port: &PortType,
        expr: &Expr,
    ) -> Checked<Option<View>> {
        let ExprKind::Name(word, choices) = &expr.kind else { return Ok(None) };
        let Some((_, Symbol::Signal(view))) = self.find(outer, &word.text) else {
            return Ok(None);
        };
        let view = view.clone();
        let is_input = port.direction == Direction::Input;
        let fits = port.kind == NUMBER
            && self.is_real(view.signal)
            && (is_input || view.role == Role::Net);
        if !fits {
            return Ok(None);
        }
        let Some((start, count)) = self.numbers_in(outer, &view, word, choices)? else {
            return Ok(None);
        };
        let wanted = port.elements.unwrap_or(Extent::BIT).count();
        if count != wanted {
            let message = format!("the port has {wanted} real numbers, and this has {count}");
            return Err(Problem::error(code::WRONG_KIND, expr.place, message).into());
        }
        Ok(Some(View {
            signal: view.signal,
            start,
            vector: Some(BITS),
            arrays: port.elements.into_iter().collect(),
            signed: true,
            role: if view.role == Role::Net { Role::Net } else { Role::ReadOnly },
            data: None,
        }))
    }

    /// The first bit and the number of the neighbours that a name with brackets means, unless an
    /// index can change.
    pub(super) fn numbers_in(
        &mut self,
        scope: ScopeId,
        view: &View,
        word: &Word,
        choices: &[Choice],
    ) -> Checked<Option<(u32, u64)>> {
        let is_part = matches!(choices.last(), Some(Choice::Range(..)));
        if choices.len() == view.arrays.len() && !is_part {
            let location = self.location(scope, view, word, choices)?;
            return Ok(location.fixed().map(|start| (start, 1)));
        }
        let open = view.arrays.len().checked_sub(choices.len()).filter(|open| *open <= 1);
        let Some(open) = open else { return Err(Self::too_many_choices(word)) };
        if is_part && open == 1 {
            let what = "a part of an array of several dimensions";
            return Err(Problem::unsupported(word.place, what).into());
        }
        let mut stride =
            view.arrays.iter().map(|array| array.count()).product::<u64>() as u32 * view.width();
        let mut start = view.start;
        let mut count = 1;
        for (array, choice) in view.arrays.iter().zip(choices) {
            stride /= array.count() as u32;
            let ends = match choice {
                Choice::One(index) => [index, index],
                Choice::Range(left, right) => [left, right],
                Choice::Field(field) => {
                    return Err(Self::wrong_kind(field.place, &word.text, "a structure"));
                }
                Choice::Up(index, _) | Choice::Down(index, _) => {
                    let what = "`+:` or `-:` among real numbers";
                    return Err(Problem::unsupported(index.place, what).into());
                }
            };
            let [first, last] = ends.map(|end| self.element_at(scope, *array, end));
            let (first, last) = (first?, last?);
            if last < first {
                let message = "the ends of this part are the wrong way round";
                return Err(Problem::error(code::BAD_CONSTANT, word.place, message).into());
            }
            start += first * stride;
            count = u64::from(last - first) + 1;
        }
        if open == 1 {
            count = view.arrays.last().map_or(1, |array| array.count());
        }
        Ok(Some((start, count)))
    }

    /// The place of a constant index in an array, counted from the left.
    fn element_at(&mut self, scope: ScopeId, array: Extent, index: &Expr) -> Checked<u32> {
        let value = self.whole_constant(scope, index)?;
        let element = Element {
            index: crate::design::ExprId(0),
            first: array.left,
            falls: array.falls(),
            count: array.count() as u32,
            stride: 1,
        };
        element.of(value).ok_or_else(|| {
            let message = format!("there is no element {value}");
            Problem::error(code::BAD_CONSTANT, index.place, message).into()
        })
    }
}
