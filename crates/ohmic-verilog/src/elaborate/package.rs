//! Packages, interfaces and names of types, IEEE 1800-2017, chapters 25 and 26.

use std::borrow::Cow;
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::array::Element;
use super::data::Data;
use super::module::Given;
use super::scope::{Role, ScopeId, Symbol, View};
use super::{Elaborator, Value};
use crate::problem::Checked;
use crate::tree::{
    Connections, Declared, Direction, Expr, ExprKind, Form, Instance, Item, Modport, Module, Shape,
    Type, Word,
};

/// The interface that a port asks for.
#[derive(Clone, Debug)]
pub(super) struct Socket {
    /// Any interface fits without a name.
    name: Option<Arc<str>>,
    view: Option<Word>,
}

impl<'a> Elaborator<'a> {
    /// Writes out all packages, and what stands outside of modules, in the order of the text.
    pub(super) fn packages(&mut self) {
        let around = self.around;
        if let Some(module) = around.modules.first().filter(|_| around.is_system) {
            self.standard_package(module);
        }
        for (number, module) in around.modules.iter().enumerate() {
            let scope = match (module.form, self.state.unit) {
                (Form::Unit, Some(unit)) => unit,
                (Form::Unit | Form::Package, _) => {
                    self.module_scope(module, module.name.text.to_string())
                }
                _ => continue,
            };
            self.scopes[scope.0].module = number;
            if module.form == Form::Unit {
                self.state.unit = Some(scope);
            } else {
                self.state.package_scopes.insert(module.name.text.clone(), scope);
            }
            let mut given = Given::nothing();
            self.header(scope, module, &mut given);
            self.body(scope, &module.items);
        }
    }

    /// Notes an `import`.
    pub(super) fn import(&mut self, scope: ScopeId, list: &[(Word, Option<Word>)]) -> Checked<()> {
        for (package, name) in list {
            let Some(from) = self.state.package_scopes.get(&package.text).copied() else {
                let message = format!("there is no package `{}` before this", package.text);
                return Err(Problem::error(code::UNKNOWN_NAME, package.place, message).into());
            };
            if let Some(name) = name {
                if self.find_in(from, &name.text).is_none() {
                    let message = format!("the package `{}` has no `{}`", package.text, name.text);
                    return Err(Problem::error(code::UNKNOWN_NAME, name.place, message).into());
                }
                let is_other = self
                    .scope(scope)
                    .imports
                    .iter()
                    .any(|(other, known)| known.as_ref() == Some(&name.text) && *other != from);
                if is_other || self.scope(scope).names.contains_key(&name.text) {
                    let message = format!("`{}` has a meaning here already", name.text);
                    return Err(Problem::error(code::NAME_TAKEN, name.place, message).into());
                }
            }
            let name = name.as_ref().map(|name| name.text.clone());
            self.scopes[scope.0].imports.push((from, name));
        }
        Ok(())
    }

    /// What a scope has under a name, or gets from a package.
    pub(super) fn find_in(&self, scope: ScopeId, name: &str) -> Option<(ScopeId, &Symbol)> {
        let own = self.scope(scope);
        if let Some(symbol) = own.names.get(name) {
            return Some((scope, symbol));
        }
        let of =
            |package: ScopeId| self.scope(package).names.get(name).map(|symbol| (package, symbol));
        let named = own.imports.iter().find(|(_, known)| known.as_deref() == Some(name));
        if let Some((package, _)) = named {
            return of(*package);
        }
        let mut all = own.imports.iter().filter(|(_, known)| known.is_none());
        let found = all.find_map(|(package, _)| of(*package))?;
        // Two packages with the same name leave it open.
        let is_clear = all.all(|(package, _)| *package == found.0 || of(*package).is_none());
        is_clear.then_some(found)
    }

    /// `typedef`
    pub(super) fn name_type(
        &mut self,
        scope: ScopeId,
        kind: &Type,
        declared: &Declared,
    ) -> Checked<()> {
        let data = self.data(scope, kind)?;
        let data = self.arrayed(scope, &declared.array, data)?;
        self.enter(scope, &declared.name, Symbol::Type(data))
    }

    /// `parameter type`
    pub(super) fn type_parameters(
        &mut self,
        scope: ScopeId,
        values: &[(Word, Option<Type>)],
        mut given: impl FnMut(&Word) -> Option<Value>,
    ) -> Checked<()> {
        for (word, kind) in values {
            let data = match (given(word), kind) {
                (Some(Value::Type(data)), _) => data,
                (Some(_), _) => {
                    return Err(Self::wrong_kind(word.place, &word.text, "a number, but a type"));
                }
                (None, Some(kind)) => self.data(scope, kind)?,
                (None, None) => {
                    let message = format!("the type `{}` has no value", word.text);
                    return Err(Problem::error(code::BAD_ARGUMENTS, word.place, message).into());
                }
            };
            self.enter(scope, word, Symbol::Type(data))?;
        }
        Ok(())
    }

    /// The interface that a type asks for, if it is one.
    pub(super) fn socket(&self, scope: ScopeId, kind: &Type) -> Option<Socket> {
        if !self.around.is_system {
            return None;
        }
        match &kind.shape {
            Some((Shape::Interface(name, view), _)) => {
                let name = name.as_ref().map(|name| name.text.clone());
                Some(Socket { name, view: view.clone() })
            }
            Some((Shape::Named(word), ranges)) if ranges.is_empty() => {
                let is_type = self.find(scope, &word.text).is_some();
                let is_interface = |module: &Module| {
                    module.form == Form::Interface && module.name.text == word.text
                };
                (!is_type && self.around.modules.iter().any(is_interface))
                    .then(|| Socket { name: Some(word.text.clone()), view: None })
            }
            _ => None,
        }
    }

    /// Gives the port of an instance the meaning of the interface outside.
    pub(super) fn connect_interface(
        &mut self,
        (outer, inner): (ScopeId, ScopeId),
        word: &Word,
        socket: &Socket,
        expr: Option<&Expr>,
        element: Option<Element>,
    ) -> Checked<()> {
        let wrong = |place: Place| -> Box<Problem> {
            let what = socket.name.as_ref().map_or("an interface".to_owned(), |name| {
                format!("an instance of the interface `{name}`")
            });
            let message = format!("the port `{}` needs {what}", word.text);
            Problem::error(code::WRONG_KIND, place, message).into()
        };
        let Some(Expr { kind: ExprKind::Name(name, choices), place, .. }) = expr else {
            return Err(wrong(expr.map_or(word.place, |expr| expr.place)));
        };
        let mut path = self.joined(outer, name, choices)?.0;
        let block = |this: &Self, name: &str| match this.find(outer, name) {
            Some((_, Symbol::Block(scope, _))) => Some(*scope),
            _ => None,
        };
        let mut view = None;
        let mut found = block(self, &path.text);
        if found.is_none()
            && let Some(Element { index, .. }) = element
        {
            found = block(self, &format!("{}[{index}]", path.text));
        }
        if found.is_none()
            && let Some((crate::tree::Choice::Field(last), before)) = choices.split_last()
        {
            // `bus.master` names the view as well.
            let used;
            (path, used) = self.joined(outer, name, before)?;
            view = Some(last.clone());
            found = block(self, &path.text).filter(|_| used == before.len());
        }
        let Some(found) = found else { return Err(wrong(*place)) };
        let around = self.around;
        let module = &around.modules[self.scope(found).module];
        let fits = module.form == Form::Interface
            && socket.name.as_ref().is_none_or(|name| *name == module.name.text);
        if !fits {
            return Err(wrong(*place));
        }
        self.enter(inner, word, Symbol::Block(found, word.place))?;
        let limits = match socket.view.clone().or(view) {
            Some(view) => Some(Self::modport(module, &view)?),
            None => self.limits_of(outer, &path.text),
        };
        if let Some(limits) = limits {
            self.scopes[inner.0].views.insert(word.text.clone(), limits);
        }
        Ok(())
    }

    fn modport(module: &Module, view: &Word) -> Checked<Arc<Modport>> {
        let lists = module.items.iter().filter_map(|item| match item {
            Item::Modports(list) => Some(list),
            _ => None,
        });
        let found = lists.flatten().find(|modport| modport.name.text == view.text);
        found.map(|modport| Arc::new(modport.clone())).ok_or_else(|| {
            let message =
                format!("the interface `{}` has no `modport {}`", module.name.text, view.text);
            Problem::error(code::UNKNOWN_NAME, view.place, message).into()
        })
    }

    /// What a module may do with the interface at one of its ports.
    fn limits_of(&self, scope: ScopeId, port: &str) -> Option<Arc<Modport>> {
        let mut at = Some(scope);
        while let Some(id) = at {
            if let Some(limits) = self.scope(id).views.get(port) {
                return Some(limits.clone());
            }
            if self.scope(id).names.contains_key(port) {
                return None;
            }
            at = self.scope(id).parent;
        }
        None
    }

    /// Looks whether a name goes through a view of an interface, and what that allows.
    pub(super) fn limited(&self, scope: ScopeId, word: &Word, view: View) -> Checked<View> {
        let is_input = self.listed(scope, word)? == Some(Direction::Input);
        Ok(View { role: if is_input { Role::ReadOnly } else { view.role }, ..view })
    }

    /// The direction that a view of an interface gives a name, if the name goes through one, which
    /// must list it then.
    pub(super) fn listed(&self, scope: ScopeId, word: &Word) -> Checked<Option<Direction>> {
        let Some((port, name)) = word.text.split_once('.') else { return Ok(None) };
        let Some(limits) = self.limits_of(scope, port) else { return Ok(None) };
        let found = limits.names.iter().find(|(direction, known)| {
            // A clocking block brings what is in it.
            let is_inside = |rest: &str| rest.starts_with('.') && direction.is_none();
            name.strip_prefix(&*known.text).is_some_and(|rest| rest.is_empty() || is_inside(rest))
        });
        found.map(|(direction, _)| *direction).ok_or_else(|| {
            let message = format!("`modport {}` does not have `{name}`", limits.name.text);
            Problem::error(code::WRONG_KIND, word.place, message).into()
        })
    }

    /// An instance with all ports that `.*` stands for.
    pub(super) fn completed<'i>(
        &self,
        scope: ScopeId,
        module: &Module,
        instance: &'i Instance,
    ) -> Checked<Cow<'i, Instance>> {
        let Connections::Rest(named, place) = &instance.connections else {
            return Ok(Cow::Borrowed(instance));
        };
        let mut list = named.clone();
        for port in &module.ports {
            if named.iter().any(|(name, _)| name.text == port.text) {
                continue;
            }
            if self.find(scope, &port.text).is_none() {
                let has_value = super::module::declarations(&module.items).any(|declaration| {
                    matches!(declaration, crate::tree::Declaration::Signals { names, .. }
                        if names.iter().any(|name| name.name.text == port.text && name.value.is_some()))
                });
                if has_value {
                    continue;
                }
                let message =
                    format!("`.*` finds no `{}` here for the port of this name", port.text);
                return Err(Problem::error(code::UNKNOWN_NAME, *place, message)
                    .with_help("connect it by its name, as in `.port(signal)` or `.port()`")
                    .into());
            }
            let word = Word { text: port.text.clone(), place: *place };
            let kind = ExprKind::Name(word.clone(), Vec::new());
            list.push((word, Some(Expr { kind, place: *place, height: 0 })));
        }
        let connections = Connections::Named(list);
        Ok(Cow::Owned(Instance { connections, ..instance.clone() }))
    }

    /// Connects a port of a type that needs more than bits, or something that is more.
    pub(super) fn connect_typed(
        &mut self,
        (outer, inner): (ScopeId, ScopeId),
        word: &Word,
        port: &super::declare::PortType,
        expr: &Expr,
    ) -> Checked<()> {
        let data = port.whole();
        if let Some(view) = self.same_signal(outer, port, &data, expr)? {
            return self.enter(inner, word, Symbol::Signal(view));
        }
        if port.direction == Direction::Inout {
            let message = "an `inout` port needs a net, or a part of one, of the same type";
            return Err(Problem::error(code::WRONG_KIND, expr.place, message).into());
        }
        let own = self.own_port(inner, word, port)?;
        let plain = super::drive::Drive::PLAIN;
        let inside = Self::whole_target(&own);
        if port.direction == Direction::Input {
            let value = self.for_data(outer, expr, &data)?;
            return self.drive(outer, &plain, &inside, value, expr.place);
        }
        let target = self.target(outer, expr, Role::Net)?;
        let value = self.out_of(outer, &own, expr, &target)?;
        self.drive(outer, &plain, &target, value, expr.place)
    }

    /// The signal outside, if it can be that of the port as well.
    fn same_signal(
        &mut self,
        outer: ScopeId,
        port: &super::declare::PortType,
        data: &Arc<Data>,
        expr: &Expr,
    ) -> Checked<Option<View>> {
        let wire = crate::tree::Kind::Net(crate::tree::NetKind::Wire);
        if port.kind != wire {
            return Ok(None);
        }
        if let Some(other) = self.named(outer, expr)? {
            return self.same_signal(outer, port, data, &other);
        }
        let ExprKind::Name(word, choices) = &expr.kind else { return Ok(None) };
        if !matches!(self.find(outer, &word.text), Some((_, Symbol::Signal(_)))) {
            return Ok(None);
        }
        let view = self.view(outer, word)?;
        let picked = self.pick(outer, &view, word, choices)?;
        let is_enum = matches!(**data, Data::Enum(_));
        let fits = data.fits(&picked.data) && (!is_enum || **data == *picked.data);
        if !fits || port.direction != Direction::Input && view.role != Role::Net {
            return Ok(None);
        }
        Ok(picked.location.fixed().map(|start| View {
            signal: picked.location.signal,
            start,
            vector: port.vector,
            arrays: port.arrays.clone(),
            signed: port.signed,
            role: if view.role == Role::Net { Role::Net } else { Role::ReadOnly },
            data: port.data.clone(),
        }))
    }
}

/// The parameters of a module that an instance can set, in their order.
pub(super) fn open_parameters(items: &[Item]) -> Vec<&Word> {
    let mut found = Vec::new();
    for declaration in super::module::declarations(items) {
        match declaration {
            crate::tree::Declaration::Parameters { is_local: false, values, .. } => {
                found.extend(values.iter().map(|preset| &preset.name));
            }
            crate::tree::Declaration::Types { is_local: false, values } => {
                found.extend(values.iter().map(|(name, _)| name));
            }
            _ => {}
        }
    }
    found
}
