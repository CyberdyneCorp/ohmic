//! Nodes that instances are connected to.

use std::collections::{HashMap, HashSet};

use super::copy::declared;
use super::{Order, instances, ports_of};
use crate::form::Discipline;
use crate::names::{Name, Names};
use crate::problem::{Checked, Problem, code, warn};
use crate::tree::{Item, Module, Tree, Word};

/// The disciplines of the nodes in a module by their names.
fn disciplines_of(module: &Module) -> HashMap<Name, Word> {
    let mut found = HashMap::new();
    for item in &module.items {
        if let Item::Nodes(discipline, words) = item {
            found.extend(words.iter().map(|word| (word.name, *discipline)));
        }
    }
    found
}

/// The names in a module that stand for something else than a node or an instance.
fn others_of(module: &Module) -> HashSet<Name> {
    let mut found = HashSet::new();
    for item in &module.items {
        match item {
            Item::Ports(..) | Item::Nodes(..) | Item::Ground(_) => {}
            Item::Function(function) => _ = found.insert(function.name.name),
            item => found.extend(declared(item)),
        }
    }
    found
}

/// Gives the nodes that only connect instances the discipline of the ports there, and looks
/// whether all ports and nodes fit. `find` knows the disciplines of the file.
pub(crate) fn name_nets<'d>(
    tree: &mut Tree,
    names: &Names,
    order: &Order,
    find: impl Fn(Name) -> Option<&'d Discipline>,
    problems: &mut Vec<Problem>,
) -> Checked<()> {
    for &index in &order.sorted {
        let module = &tree.modules[index];
        let mut known = disciplines_of(module);
        let mut others = others_of(module);
        let ports: HashSet<Name> = module.ports.iter().map(|port| port.name).collect();
        for (_, instance) in instances(module) {
            let name = instance.name.name;
            if ports.contains(&name) || known.contains_key(&name) || !others.insert(name) {
                return Err(crate::check::taken(instance.name, names));
            }
        }
        // Each new node with the discipline, and those that a second port is connected to.
        let mut found: Vec<(Word, Word)> = Vec::new();
        let mut shared = HashSet::new();
        for (placed, instance) in instances(module) {
            let inner = &tree.modules[order.find(placed.module, names)?];
            let inside = disciplines_of(inner);
            for (port, node) in inner.ports.iter().zip(ports_of(inner, instance, names)?) {
                let Some(node) = node else { continue };
                // The module itself has an error then.
                let Some(own) = inside.get(&port.name) else { continue };
                if others.contains(&node.name) {
                    let message = format!("`{}` is no node", names.text(node.name));
                    let help = "a port is connected to a node of the module around it";
                    let problem = Problem::error(code::WRONG_KIND, node.place, message);
                    return Err(problem.with_help(help).into());
                }
                let Some(outer) = known.get(&node.name) else {
                    known.insert(node.name, *own);
                    found.push((node, *own));
                    continue;
                };
                shared.insert(node.name);
                let is_same = own.name == outer.name
                    || find(own.name)
                        .zip(find(outer.name))
                        .is_none_or(|(a, b)| a.potential == b.potential && a.flow == b.flow);
                if !is_same {
                    let [port, inner, own, node_name, outer] =
                        [port.name, inner.name.name, own.name, node.name, outer.name]
                            .map(|name| names.text(name));
                    let message = format!(
                        "the port `{port}` of `{inner}` is `{own}`, and `{node_name}` is `{outer}`"
                    );
                    return Err(Problem::error(code::BAD_DISCIPLINE, node.place, message).into());
                }
            }
        }
        for (node, _) in &found {
            if !shared.contains(&node.name) && !ports.contains(&node.name) {
                let name = names.text(node.name);
                let message =
                    format!("nothing declares `{name}`, and only one port is connected to it");
                warn(problems, Problem::warning(code::NO_EFFECT, node.place, message));
            }
        }
        let items = found.into_iter().map(|(node, discipline)| Item::Nodes(discipline, vec![node]));
        tree.modules[index].items.extend(items);
    }
    Ok(())
}
