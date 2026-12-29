//! Writes modules with instances of others out as one flat module.
//!
//! The rest of the compiler knows no hierarchy. The names of an instance get its own name in
//! front, as `x1.gain`, its ports become the nodes that they are connected to, and its
//! parameters are local ones with the values from outside. So a value of the outer module still
//! decides about all inner ones when a device is made. `ohmic-verilog` does the same with the
//! tokens of modules that have digital parts.

mod copy;
mod net;

use std::collections::{HashMap, HashSet};

use crate::limits::HIERARCHY;
use crate::names::{Name, Names};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::tree::{AliasTarget, Instance, Instances, Item, Links, Module, NodeId, Tree, Word};
use copy::Copier;

pub(crate) use net::name_nets;

/// The modules of a file that place others, from the innermost ones on.
#[derive(Debug, Default)]
pub(crate) struct Order {
    /// The first module with each name.
    numbers: HashMap<Name, usize>,
    /// Every module that others need comes before them.
    sorted: Vec<usize>,
}

/// The instances of a module with the statements that they are in.
fn instances(module: &Module) -> impl Iterator<Item = (&Instances, &Instance)> {
    let lists = module.items.iter().filter_map(|item| match item {
        Item::Instances(instances) => Some(instances),
        _ => None,
    });
    lists.flat_map(|instances| instances.list.iter().map(move |instance| (instances, instance)))
}

/// Whether a module places others.
pub(crate) fn has_instances(module: &Module) -> bool {
    module.items.iter().any(|item| matches!(item, Item::Instances(_) | Item::Overrides(_)))
}

/// What is known about a module with everything in it.
#[derive(Clone, Copy, Debug)]
struct Extent {
    /// How deep modules lie in each other there.
    depth: usize,
    /// How many names it declares.
    size: usize,
}

/// What finds the order of modules.
struct Search<'a> {
    tree: &'a Tree,
    names: &'a Names,
    /// The largest size of all modules together.
    limit: usize,
    extents: Vec<Option<Extent>>,
    /// The modules around the present one.
    path: Vec<usize>,
}

impl Order {
    /// Finds which modules place which others. Fails if this has no end, is too deep, or
    /// makes more than `limit` names.
    pub(crate) fn new(tree: &Tree, names: &Names, limit: usize) -> Checked<Self> {
        let mut order = Self::default();
        for (index, module) in tree.modules.iter().enumerate() {
            order.numbers.entry(module.name.name).or_insert(index);
        }
        let extents = vec![None; tree.modules.len()];
        let mut search = Search { tree, names, limit, extents, path: Vec::new() };
        for index in 0..tree.modules.len() {
            order.visit(&mut search, index)?;
        }
        Ok(order)
    }

    /// Finds how large a module is, and enters it after the modules inside it.
    fn visit(&mut self, search: &mut Search<'_>, index: usize) -> Checked<Extent> {
        if let Some(extent) = search.extents[index] {
            return Ok(extent);
        }
        let module = &search.tree.modules[index];
        let mut extent = Extent { depth: 0, size: module.ports.len() };
        extent.size +=
            module.items.iter().map(|item| 1 + copy::declared(item).len()).sum::<usize>();
        search.path.push(index);
        for (placed, _) in instances(module) {
            let error = |code, message: String| -> Box<Problem> {
                Problem::error(code, placed.module.place, message).into()
            };
            let number = self.find(placed.module, search.names)?;
            if search.path.contains(&number) {
                let name = search.names.text(placed.module.name);
                return Err(error(code::NOT_HERE, format!("the module `{name}` lies in itself")));
            }
            // The first test keeps the search from going too deep, too.
            let is_too_deep = |depth: usize| depth >= HIERARCHY;
            let too_deep = || {
                let message = format!("modules lie in each other more than {HIERARCHY} deep");
                error(code::TOO_LARGE, message)
            };
            if is_too_deep(search.path.len()) {
                return Err(too_deep());
            }
            let inner = self.visit(search, number)?;
            extent.depth = extent.depth.max(inner.depth + 1);
            extent.size += inner.size;
            if is_too_deep(extent.depth) {
                return Err(too_deep());
            }
            if extent.size > search.limit {
                return Err(too_large(placed.module.place));
            }
        }
        search.path.pop();
        search.extents[index] = Some(extent);
        if has_instances(module) {
            self.sorted.push(index);
            // All of them are written out.
            search.limit = search.limit.saturating_sub(extent.size);
        }
        Ok(extent)
    }

    fn find(&self, module: Word, names: &Names) -> Checked<usize> {
        self.numbers.get(&module.name).copied().ok_or_else(|| {
            let message = format!("there is no module `{}` in this file", names.text(module.name));
            Problem::error(code::UNKNOWN_NAME, module.place, message)
                .with_help(
                    "a module inside another one is in the same file, or in one that it includes",
                )
                .into()
        })
    }
}

fn too_large(place: Place) -> Box<Problem> {
    let message = "the modules inside each other are too large";
    Problem::error(code::TOO_LARGE, place, message).into()
}

/// What connects the ports of a module, in their order.
fn connected<T: Copy>(
    owner: Word,
    known: &[Name],
    links: &Links<T>,
    (what, place): (&str, Place),
    names: &Names,
) -> Checked<Vec<Option<T>>> {
    let wrong = |place: Place, message: String| -> Box<Problem> {
        Problem::error(code::BAD_ARGUMENTS, place, message).into()
    };
    let owner = names.text(owner.name);
    let mut result = vec![None; known.len()];
    match links {
        Links::Ordered(list) => {
            if list.len() > known.len() {
                let (count, given) = (known.len(), list.len());
                let message = format!("`{owner}` has {count} {what}s, and {given} are given");
                return Err(wrong(place, message));
            }
            result[..list.len()].copy_from_slice(list);
        }
        Links::Named(list) => {
            let numbers: HashMap<Name, usize> =
                known.iter().enumerate().map(|(at, name)| (*name, at)).collect();
            let mut used = HashSet::new();
            for (word, value) in list {
                let name = names.text(word.name);
                let Some(&at) = numbers.get(&word.name) else {
                    return Err(wrong(word.place, format!("`{owner}` has no {what} `{name}`")));
                };
                if !used.insert(at) {
                    return Err(wrong(word.place, format!("the {what} `{name}` is given twice")));
                }
                result[at] = *value;
            }
        }
    }
    Ok(result)
}

/// The nodes at the ports of an instance.
fn ports_of(inner: &Module, instance: &Instance, names: &Names) -> Checked<Vec<Option<Word>>> {
    let known: Vec<Name> = inner.ports.iter().map(|port| port.name).collect();
    connected(inner.name, &known, &instance.ports, ("port", instance.name.place), names)
}

/// The values from outside for the parameters of an instance.
fn values_of(
    inner: &Module,
    (instances, instance): (&Instances, &Instance),
    names: &Names,
) -> Checked<HashMap<Name, NodeId>> {
    let mut known = Vec::new();
    let mut aliases = HashMap::new();
    for item in &inner.items {
        match item {
            Item::Parameters(group) if !group.is_local => {
                known.extend(group.list.iter().map(|parameter| parameter.name.name));
            }
            Item::Alias(alias, AliasTarget::Parameter(target)) => {
                aliases.insert(alias.name, target.name);
            }
            _ => {}
        }
    }
    let mut links = instances.parameters.clone();
    if let Links::Named(list) = &mut links {
        for (word, _) in list {
            if let Some(target) = aliases.get(&word.name) {
                word.name = *target;
            }
        }
    }
    let place = instance.name.place;
    let values = connected(inner.name, &known, &links, ("parameter", place), names)?;
    Ok(known.into_iter().zip(values).filter_map(|(name, value)| Some((name, value?))).collect())
}

/// Writes out every module that places others. Returns each with its number, in place of
/// instances with everything that is in them. At most `size` parts are made.
pub(crate) fn write_out(
    tree: &mut Tree,
    names: &mut Names,
    order: &Order,
    size: usize,
) -> Checked<Vec<(usize, Module)>> {
    let mut left = size;
    let mut flat: HashMap<usize, Module> = HashMap::new();
    for &index in &order.sorted {
        let Tree { modules, exprs, .. } = &mut *tree;
        let own = &modules[index];
        let is_own = |item: &&Item| !matches!(item, Item::Instances(_) | Item::Overrides(_));
        let mut items: Vec<Item> = own.items.iter().filter(is_own).cloned().collect();
        for (placed, instance) in instances(own) {
            let number = order.find(placed.module, names)?;
            let inner = &modules[number];
            let ports = ports_of(inner, instance, names)?;
            let values = values_of(inner, (placed, instance), names)?;
            let whole = flat.get(&number).unwrap_or(inner);
            let mut copier = Copier::new((&mut *exprs, &mut *names), instance.name, &mut left);
            copier.module(whole, &ports, &values, &mut items)?;
        }
        set_inside(&own.items, &mut items, names)?;
        flat.insert(index, Module { name: own.name, ports: own.ports.clone(), items });
    }
    let mut flat: Vec<_> = flat.into_iter().collect();
    flat.sort_by_key(|(index, _)| *index);
    Ok(flat)
}

/// Carries out every `defparam` of a module, whose value wins over that of the instance.
/// `items` has the parameters of the instances.
fn set_inside(own: &[Item], items: &mut [Item], names: &mut Names) -> Checked<()> {
    let overrides = own.iter().filter_map(|item| match item {
        Item::Overrides(list) => Some(list),
        _ => None,
    });
    let mut overrides = overrides.flatten().peekable();
    if overrides.peek().is_none() {
        return Ok(());
    }
    let mut aliases = HashMap::new();
    let mut open = HashMap::new();
    for item in items {
        match item {
            Item::Alias(alias, AliasTarget::Parameter(target)) => {
                aliases.insert(alias.name, target.name);
            }
            Item::Parameters(group) => {
                let inner = group.list.iter_mut();
                let inner = inner.filter(|one| one.inner.is_some_and(|inner| inner.is_open));
                open.extend(inner.map(|one| (one.name.name, one)));
            }
            _ => {}
        }
    }
    for (path, value) in overrides {
        let parts: Vec<&str> = path.iter().map(|word| names.text(word.name)).collect();
        let text = parts.join(".");
        let name = names.enter(&text);
        let name = aliases.get(&name).copied().unwrap_or(name);
        let Some(parameter) = open.get_mut(&name) else {
            let place = path.first().map_or(Place::START, |word| word.place);
            let message = format!("`defparam` finds no parameter `{text}` in an instance");
            return Err(Problem::error(code::UNKNOWN_NAME, place, message).into());
        };
        parameter.value = *value;
        if let Some(inner) = &mut parameter.inner {
            inner.is_given = true;
        }
    }
    Ok(())
}
