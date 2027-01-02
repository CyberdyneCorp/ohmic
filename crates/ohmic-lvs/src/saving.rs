//! Estimates whether comparing cells once saves enough to try it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::Dialect;
use ohmic_syntax::{Arg, Element, Node, Statement, Subcircuit, Value};

use crate::read::top;
use crate::rules::Rules;
use crate::{Netlist, Side};

/// How much smaller the circuits must be with each cell once.
const SHARE: f64 = 4.0;
/// What share of the flat circuits an attempt may look at. Devices at the border of a cell, and
/// cells that do not match, are looked at again in each circuit that calls them.
const ATTEMPT: f64 = 0.5;
/// Deeper circuits are refused by the flat comparison.
const MAX_DEPTH: usize = 64;

/// What one circuit has itself. The name `None` is that of the whole circuit.
#[derive(Default)]
struct Own<'t> {
    devices: f64,
    /// How often it calls each subcircuit whose inside counts.
    calls: BTreeMap<&'t str, f64>,
}

/// One side with all subcircuits that it uses.
struct Count<'t> {
    top: Own<'t>,
    cells: HashMap<&'t str, Own<'t>>,
}

/// How many devices may be looked at for a comparison by cells, or nothing if it is not worth it.
pub(crate) fn room(netlists: [Netlist<'_>; 2], rules: &Rules) -> Option<usize> {
    // Nothing can be called where the cell to compare is the only one.
    let count = |netlist: &Netlist<'_>| {
        let nodes = &netlist.parsed.tree().nodes;
        nodes.iter().filter(|node| matches!(node, Node::Subcircuit(_))).take(2).count()
    };
    if netlists.iter().any(|netlist| count(netlist) == 0)
        || netlists.iter().all(|netlist| count(netlist) == 1)
    {
        return None;
    }
    let definitions = netlists.map(definitions);
    let sides = [(0, Side::Layout), (1, Side::Schematic)];
    let [layout, schematic] =
        sides.map(|(at, side)| Count::new(netlists[at], side, rules, &definitions[at]));
    let sides = [(layout?, Side::Layout), (schematic?, Side::Schematic)];
    let names = sides.each_ref().map(|(count, side)| {
        count.cells.keys().map(|name| rules.common_name(*side, name)).collect::<HashSet<_>>()
    });
    let (mut flat, mut once) = (0.0, 0.0);
    for (count, side) in &sides {
        let is_shared = |cell: &str| {
            let name = rules.common_name(*side, cell);
            names.iter().all(|names| names.contains(name))
        };
        flat += count.total(&|_| false)?;
        once += count.total(&is_shared)?;
    }
    (flat >= SHARE * once).then_some((flat * ATTEMPT) as usize)
}

fn definitions(netlist: Netlist<'_>) -> HashMap<String, Arc<Subcircuit>> {
    let nodes = netlist.parsed.tree().nodes.iter();
    let cells = nodes.filter_map(|node| match node {
        Node::Subcircuit(cell) => Some((cell.name.text.clone(), cell.clone())),
        _ => None,
    });
    cells.collect()
}

impl<'t> Count<'t> {
    fn new(
        netlist: Netlist<'t>,
        side: Side,
        rules: &Rules,
        definitions: &'t HashMap<String, Arc<Subcircuit>>,
    ) -> Option<Self> {
        let dialect = netlist.parsed.dialect();
        let is_device = |cell: &Subcircuit| {
            let name = &cell.name.text;
            let common = rules.common_name(side, name);
            cell.body.is_empty()
                || rules.traits(common, None).is_some()
                || rules.leaves_out(side, name)
                || rules.leaves_out(side, common)
        };
        // Whether the inside of each subcircuit counts.
        let is_open = definitions.iter().map(|(name, cell)| (&name[..], !is_device(cell)));
        let is_open: HashMap<&str, bool> = is_open.collect();
        let own = |nodes: &'t [Node]| {
            let mut own = Own::default();
            own.add(nodes, &is_open, dialect);
            own
        };
        let cell = top(netlist.parsed, side, definitions, netlist.cell).ok()?;
        let nodes = match cell {
            Some(cell) => &definitions.get(&cell.name.text)?.body,
            None => &netlist.parsed.tree().nodes,
        };
        let top = own(nodes);
        let mut cells = HashMap::new();
        let mut open: Vec<&str> = top.calls.keys().copied().collect();
        while let Some(name) = open.pop() {
            if !cells.contains_key(name) {
                let found = own(&definitions.get(name)?.body);
                open.extend(found.calls.keys());
                cells.insert(name, found);
            }
        }
        Some(Self { top, cells })
    }

    /// How many devices there are if each of the cells `once` is there only once, with a device
    /// in each place where it is called. Nothing if the calls nest too deeply.
    fn total(&self, once: &dyn Fn(&str) -> bool) -> Option<f64> {
        let mut known = HashMap::new();
        let mut total = self.size(&self.top, once, &mut known, 0)?;
        for (name, cell) in self.cells.iter().filter(|(name, _)| once(name)) {
            total += match known.get(name) {
                Some(size) => *size,
                None => self.size(cell, once, &mut known, 0)?,
            };
        }
        Some(total)
    }

    fn size(
        &self,
        own: &Own<'t>,
        once: &dyn Fn(&str) -> bool,
        known: &mut HashMap<&'t str, f64>,
        depth: usize,
    ) -> Option<f64> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut size = own.devices;
        for (name, times) in &own.calls {
            let inside = if once(name) {
                1.0
            } else if let Some(inside) = known.get(name) {
                *inside
            } else {
                let inside = self.size(self.cells.get(name)?, once, known, depth + 1)?;
                known.insert(name, inside);
                inside
            };
            size += times * inside;
        }
        Some(size)
    }
}

impl<'t> Own<'t> {
    fn add(&mut self, nodes: &'t [Node], is_open: &HashMap<&str, bool>, dialect: Dialect) {
        for node in nodes {
            match node {
                Node::Statement(Statement::Element(element)) => {
                    let times = copies(element, dialect);
                    match called(element).filter(|name| is_open.get(name) == Some(&true)) {
                        Some(name) => *self.calls.entry(name).or_default() += times,
                        None => self.devices += 1.0,
                    }
                }
                Node::If(conditional) => {
                    conditional.branches.iter().for_each(|(_, body)| {
                        self.add(body, is_open, dialect);
                    });
                }
                _ => {}
            }
        }
    }
}

/// The last word of an instance, which is the name of its subcircuit.
fn called(element: &Element) -> Option<&str> {
    let words = element.args.iter().rev().filter(|_| element.letter() == 'x');
    let mut words = words.filter_map(|arg| match arg {
        Arg::Value(Value::Word(word)) if word.text != "params:" => Some(&word.text[..]),
        _ => None,
    });
    words.next()
}

/// The number behind `m=`, which is mostly a plain one.
fn copies(element: &Element, dialect: Dialect) -> f64 {
    let number = |arg: &Arg| match arg {
        Arg::Assign(key, values) if key.name.text == "m" => match values.first()? {
            Value::Word(word) => dialect.parse_number(&word.text),
            _ => None,
        },
        _ => None,
    };
    element.args.iter().find_map(number).unwrap_or(1.0)
}
