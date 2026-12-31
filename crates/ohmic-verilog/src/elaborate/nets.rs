//! Which nets of a mixed module are analog, and what they are called in the flat module.
//!
//! LRM 2.4, 7.4: a discipline decides. A net without one is digital if digital code uses it.
//! One that only connects instances is analog if a port at one of them is.

use std::collections::BTreeSet;
use std::sync::Arc;

use ohmic_veriloga::text::{Kind as Lexeme, Token};
use ohmic_veriloga::{Place, Problem, code};

use super::declare::PortType;
use super::module::{connected, for_each_item};
use super::scope::{Extent, Net, ScopeId, Symbol};
use super::{Elaborator, declarations};
use crate::problem::Checked;
use crate::tree::{
    Choice, Declaration, Direction, Expr, ExprKind, Item, Kind, Module, NetKind, Type, Word,
};

impl<'a> Elaborator<'a> {
    /// The continuous discipline of a net in the module with this number, or nothing if the
    /// net is digital.
    pub(super) fn discipline_of(
        &mut self,
        module: usize,
        name: &Arc<str>,
        place: Place,
    ) -> Checked<Option<Arc<str>>> {
        if !self.around.is_mixed {
            return Ok(None);
        }
        let key = (module, name.clone());
        if let Some(known) = self.disciplines.get(&key) {
            return Ok(known.clone());
        }
        // A module inside of itself is an error elsewhere.
        self.disciplines.insert(key.clone(), None);
        let found = self.inside(place, |this| this.found_discipline(module, name, place))?;
        self.disciplines.insert(key, found.clone());
        Ok(found)
    }

    fn found_discipline(
        &mut self,
        module: usize,
        name: &Arc<str>,
        place: Place,
    ) -> Checked<Option<Arc<str>>> {
        let around = self.around;
        let known = &around.modules[module];
        let mut is_wire = true;
        let mut given = None;
        for_each_item(&known.items, &mut |item| {
            let Item::Declaration(Declaration::Signals { kind, names, .. }) = item else { return };
            if names.iter().any(|declared| declared.name.text == *name) {
                is_wire &= matches!(kind.kind, None | Some(Kind::Net(NetKind::Wire)));
                given = kind.discipline.clone().or(given.take());
            }
        });
        if let Some((discipline, is_continuous)) = given {
            return Ok(is_continuous.then_some(discipline));
        }
        if !is_wire || known.used.contains(name) {
            return Ok(None);
        }
        let mut found = BTreeSet::new();
        for (inner, port) in self.ports_at(module, name) {
            found.extend(self.discipline_of(inner, &port, place)?);
        }
        let found: Vec<Arc<str>> = found.into_iter().collect();
        match &found[..] {
            [] => Ok(None),
            [one] => Ok(Some(one.clone())),
            _ => {
                self.warn_of_rules(&found, name, place);
                self.resolved(&found, name, place).map(Some)
            }
        }
    }

    /// The ports of instances in a module that a net is connected to, with the numbers of their
    /// modules.
    pub(super) fn ports_at(&self, module: usize, name: &Arc<str>) -> Vec<(usize, Arc<str>)> {
        let modules = self.around.modules;
        let mut ports = Vec::new();
        for_each_item(&modules[module].items, &mut |item| {
            let Item::Instances { module, instances, .. } = item else { return };
            let inner = modules.iter().position(|other| other.name.text == module.text);
            let Some(inner) = inner else { return };
            for instance in instances {
                let Ok(ends) = connected(&modules[inner], instance) else { continue };
                let ends = modules[inner].ports.iter().zip(ends);
                let ours = ends.filter(|(_, expr)| expr.is_some_and(|expr| mentions(expr, name)));
                ports.extend(ours.map(|(port, _)| (inner, port.text.clone())));
            }
        });
        ports
    }

    /// The rules `connect a, b resolveto c;` for these disciplines. Those with no others go first.
    fn resolving(&self, found: &[Arc<str>]) -> Vec<&'a crate::tree::Resolve> {
        let around = self.around;
        let has_all = |rule: &&crate::tree::Resolve| {
            found.iter().all(|discipline| rule.disciplines.contains(discipline))
        };
        let mut rules: Vec<_> = around.resolves.iter().filter(has_all).collect();
        let is_exact = |rule: &crate::tree::Resolve| rule.disciplines.len() == found.len();
        if rules.iter().any(|rule| is_exact(rule)) {
            rules.retain(|rule| is_exact(rule));
        }
        rules
    }

    fn warn_of_rules(&mut self, found: &[Arc<str>], name: &str, place: Place) {
        let rules = self.resolving(found);
        if rules.iter().any(|rule| rule.to != rules[0].to) {
            let all = found.join("` and `");
            self.warn(
                place,
                format!("several rules resolve `{all}` at `{name}`; the first counts"),
            );
        }
    }

    /// The discipline for a net where several meet.
    fn resolved(&mut self, found: &[Arc<str>], name: &str, place: Place) -> Checked<Arc<str>> {
        let result = self.resolving(found).first().and_then(|rule| rule.to.clone());
        result.ok_or_else(|| {
            let message = format!("the disciplines `{}` meet at `{name}`", found.join("` and `"));
            Problem::error(code::WRONG_TYPE, place, message)
                .with_help("a `connect ... resolveto` can say which one the net gets")
                .into()
        })
    }

    /// Whether a declaration makes analog nets, and of which discipline.
    pub(super) fn net_discipline(
        &mut self,
        scope: ScopeId,
        kind: &Type,
        word: &Word,
    ) -> Checked<Option<Arc<str>>> {
        match &kind.discipline {
            Some((discipline, true)) => Ok(Some(discipline.clone())),
            Some(_) => Ok(None),
            None if matches!(kind.kind, None | Some(Kind::Net(NetKind::Wire))) => {
                let module = self.scope(scope).module;
                self.discipline_of(module, &word.text, word.place)
            }
            None => Ok(None),
        }
    }

    /// The discipline of a port, if it is analog.
    pub(super) fn port_discipline(
        &mut self,
        scope: ScopeId,
        word: &Word,
        port: &PortType,
    ) -> Checked<Option<Arc<str>>> {
        let discipline = port.discipline.clone();
        let kind = Type { discipline, ..Type::of(port.kind) };
        self.net_discipline(scope, &kind, word)
    }

    /// Declares an analog net with nodes of its own.
    pub(super) fn new_net(
        &mut self,
        scope: ScopeId,
        word: &Word,
        vector: Option<Extent>,
        discipline: Arc<str>,
    ) -> Checked<Net> {
        self.half.is_used = true;
        let base = self.flat(scope, &word.text);
        let names: Vec<Arc<str>> = match vector {
            None => vec![base.into()],
            Some(extent) => {
                self.count(extent.count() as usize, word.place)?;
                let index =
                    |at: i64| if extent.falls() { extent.left - at } else { extent.left + at };
                let count = extent.count() as i64;
                (0..count).map(|at| format!("{base}[{}]", index(at)).into()).collect()
            }
        };
        for name in &names {
            let write =
                |text: &Arc<str>| Token { kind: Lexeme::Word(text.clone()), place: word.place };
            let end = Token { kind: Lexeme::Sign(";"), place: word.place };
            self.half.nodes.push((name.clone(), [write(&discipline), write(name), end]));
        }
        Ok(Net { nodes: names.into(), vector, discipline })
    }

    /// The nodes that an expression names, from the left, or nothing if it is digital.
    pub(super) fn nodes_of(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
    ) -> Checked<Option<Vec<Arc<str>>>> {
        match &expr.kind {
            ExprKind::Name(word, choices) => {
                let Some((_, Symbol::Node(net))) = self.find(scope, &word.text) else {
                    return Ok(None);
                };
                let net = net.clone();
                self.chosen(scope, &net, word, choices).map(Some)
            }
            ExprKind::Concat(parts) => {
                let mut nodes = Vec::new();
                for (index, part) in parts.iter().enumerate() {
                    match self.nodes_of(scope, part)? {
                        Some(found) if nodes.is_empty() == (index == 0) => nodes.extend(found),
                        None if nodes.is_empty() => {}
                        _ => {
                            let what = "analog and digital nets in one pair of braces";
                            return Err(Problem::unsupported(expr.place, what).into());
                        }
                    }
                }
                Ok((!nodes.is_empty()).then_some(nodes))
            }
            ExprKind::Slice(expr, low, width) => Ok(self.nodes_of(scope, expr)?.map(|nodes| {
                let end = nodes.len() - *low as usize;
                nodes[end - *width as usize..end].to_vec()
            })),
            _ => Ok(None),
        }
    }

    fn chosen(
        &mut self,
        scope: ScopeId,
        net: &Net,
        word: &Word,
        choices: &[Choice],
    ) -> Checked<Vec<Arc<str>>> {
        let Some(choice) = choices.first() else { return Ok(net.nodes.to_vec()) };
        let Some(extent) = net.vector.filter(|_| choices.len() == 1) else {
            return Err(Self::too_many_choices(word));
        };
        let (first, last) = match choice {
            Choice::One(index) => {
                let index = self.whole_constant(scope, index)?;
                (index, index)
            }
            Choice::Range(left, right) => {
                (self.whole_constant(scope, left)?, self.whole_constant(scope, right)?)
            }
            Choice::Field(field) => {
                return Err(Self::wrong_kind(field.place, &word.text, "a structure"));
            }
            Choice::Up(base, _) | Choice::Down(base, _) => {
                let width = i64::from(self.choice_width(scope, choice)?) - 1;
                let base = self.whole_constant(scope, base)?;
                let far =
                    if matches!(choice, Choice::Up(..)) { base + width } else { base - width };
                if (base > far) == extent.falls() { (base, far) } else { (far, base) }
            }
        };
        let at = |index: i64| {
            let index = if extent.falls() {
                extent.left.checked_sub(index)
            } else {
                index.checked_sub(extent.left)
            };
            index.and_then(|at| usize::try_from(at).ok()).filter(|at| *at < net.nodes.len())
        };
        match (at(first), at(last)) {
            (Some(first), Some(last)) if first <= last => Ok(net.nodes[first..=last].to_vec()),
            _ => {
                let message = format!("`{}` has no such elements", word.text);
                Err(Problem::error(code::BAD_CONSTANT, word.place, message).into())
            }
        }
    }

    /// Connects a port where one side at least is analog. Returns whether that is so.
    pub(super) fn connect_analog(
        &mut self,
        (outer, inner): (ScopeId, ScopeId),
        word: &Word,
        port: &PortType,
        expr: Option<&Expr>,
    ) -> Checked<bool> {
        if !self.around.is_mixed {
            return Ok(false);
        }
        let discipline = self.port_discipline(inner, word, port)?;
        let nodes = match expr {
            Some(expr) => self.nodes_of(outer, expr)?,
            None => None,
        };
        let extent = if port.has_number() { port.elements } else { port.vector };
        let width = extent.unwrap_or(Extent::BIT).count();
        if let Some((nodes, expr)) = nodes.as_ref().zip(expr)
            && nodes.len() as u64 != width
        {
            let message = format!(
                "the port `{}` has {width} nodes, and what is connected to it has {}",
                word.text,
                nodes.len()
            );
            return Err(Problem::error(code::WRONG_KIND, expr.place, message).into());
        }
        match (discipline, nodes, expr) {
            (None, None, _) => Ok(false),
            (Some(discipline), Some(nodes), Some(expr)) => {
                self.same_discipline(outer, expr, &discipline, word)?;
                let net = Net { nodes: nodes.into(), vector: port.vector, discipline };
                self.enter(inner, word, Symbol::Node(net))?;
                Ok(true)
            }
            (Some(discipline), _, None) => {
                let net = self.new_net(inner, word, port.vector, discipline)?;
                self.enter(inner, word, Symbol::Node(net))?;
                Ok(true)
            }
            (Some(discipline), _, Some(expr)) => {
                let net = self.new_net(inner, word, port.vector, discipline)?;
                self.enter(inner, word, Symbol::Node(net.clone()))?;
                self.meet_outside(outer, inner, word, port, &net, expr)?;
                Ok(true)
            }
            (None, Some(nodes), _) => {
                let own = self.own_port(inner, word, port)?;
                let discipline = self.discipline_at(outer, expr);
                self.meet_inside(inner, word, port, &own, (nodes, discipline))?;
                Ok(true)
            }
        }
    }

    /// The discipline of the net that an expression names first.
    fn discipline_at(&self, scope: ScopeId, expr: Option<&Expr>) -> Arc<str> {
        let mut expr = expr;
        loop {
            match expr.map(|expr| &expr.kind) {
                Some(ExprKind::Concat(parts)) => expr = parts.first(),
                Some(ExprKind::Name(word, _)) => {
                    return match self.find(scope, &word.text) {
                        Some((_, Symbol::Node(net))) => net.discipline.clone(),
                        _ => "".into(),
                    };
                }
                _ => return "".into(),
            }
        }
    }

    fn same_discipline(
        &mut self,
        outer: ScopeId,
        expr: &Expr,
        inside: &Arc<str>,
        word: &Word,
    ) -> Checked<()> {
        let outside = self.discipline_at(outer, Some(expr));
        if outside == *inside {
            return Ok(());
        }
        let mut both = [outside, inside.clone()];
        both.sort();
        self.resolved(&both, &word.text, expr.place).map(drop)
    }
}

fn mentions(expr: &Expr, name: &Arc<str>) -> bool {
    match &expr.kind {
        ExprKind::Name(word, _) => word.text == *name,
        ExprKind::Concat(parts) => parts.iter().any(|part| mentions(part, name)),
        _ => false,
    }
}

/// The direction of a port, and its discipline if it has one.
pub(super) fn port_of(module: &Module, word: &Word) -> Option<(Direction, Option<Arc<str>>)> {
    let mut found = (None, None);
    for declaration in declarations(&module.items) {
        let Declaration::Signals { direction, kind, names, .. } = declaration else { continue };
        if names.iter().any(|declared| declared.name.text == word.text) {
            found.0 = direction.or(found.0);
            found.1 = kind.discipline.as_ref().map(|(name, _)| name.clone()).or(found.1.take());
        }
    }
    found.0.map(|direction| (direction, found.1))
}

/// Whether a port takes something from outside, and whether it gives something.
pub(super) const fn ways(direction: Direction) -> (bool, bool) {
    match direction {
        Direction::Input => (true, false),
        Direction::Output => (false, true),
        Direction::Inout => (true, true),
    }
}
