//! Puts the units of each symbol together and gives its pins the names of their nets.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ohmic_base::{Diagnostic, Span};

use crate::hierarchy::Instance;
use crate::names::{self, natural};
use crate::nets::{Names, Node, Wired};
use crate::part::Part;
use crate::report::Reports;
use crate::sheet::{Field, Symbol, field};
use crate::{Net, code};

/// Where a symbol is.
pub(crate) struct Place {
    pub(crate) name: String,
    pub(crate) span: Span,
}

/// One unit of a symbol on the drawing.
struct Unit<'a> {
    symbol: &'a Symbol,
    instance: &'a Instance,
    unit: u32,
    pins: &'a [(String, Node)],
}

impl Unit<'_> {
    fn place(&self, reference: &str) -> Place {
        Place {
            name: format!("the symbol `{reference}` on the sheet `{}`", self.instance.path),
            span: Reports::span(self.instance.file, &self.symbol.place),
        }
    }

    fn is_excluded(&self) -> bool {
        let is = |name: &str, off: &[&str]| {
            field(&self.symbol.fields, name).is_some_and(|value| off.contains(&value))
        };
        self.symbol.is_excluded
            || self.instance.is_excluded
            || is("Sim.Enable", &["0"])
            || is("Spice_Netlist_Enabled", &["N", "n", "0"])
    }
}

/// Compares names as people do.
#[derive(PartialEq, Eq)]
struct Natural<'a>(&'a str);

impl Ord for Natural<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        natural(self.0, other.0).then_with(|| self.0.cmp(other.0))
    }
}

impl PartialOrd for Natural<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// What is wrong with a symbol, and what helps.
struct Problem(&'static str, String, &'static str);

/// The symbols for the netlist, in the order of their references.
pub(crate) fn parts(
    instances: &[Instance],
    wired: &[Wired],
    nets: &Names,
    variables: &HashMap<String, String>,
    reports: &mut Reports,
) -> Vec<(Part, Place)> {
    let mut parts = Vec::new();
    let mut unfitted: Vec<(&str, Span)> = Vec::new();
    let mut taken = Taken { names: HashMap::new() };
    for (Natural(reference), units) in by_reference(instances, wired) {
        let place = units[0].place(reference);
        let error = |Problem(code, message, help): Problem| {
            let message = format!("{}: {message}", place.name);
            Diagnostic::error(code, message, place.span).with_help(help)
        };
        let pins = match checked(reference, &units, nets) {
            Ok(pins) => pins,
            Err(problem) => {
                reports.push(error(problem));
                continue;
            }
        };
        let symbol = units[0].symbol;
        let is_model = |field: &Field| field.name.starts_with("Sim.") && !field.value.is_empty();
        if pins.is_empty() && !symbol.fields.iter().any(is_model) {
            // A logo or a hole.
            continue;
        }
        if !symbol.is_fitted {
            unfitted.push((reference, place.span));
        }
        let (pins, clashes) = taken.named(pins, nets);
        clashes.into_iter().for_each(|problem| reports.push(error(problem)));
        let fields = resolved(&symbol.fields, reference, variables);
        parts.push((Part { reference: reference.to_owned(), fields, pins }, place));
    }
    if let Some((_, span)) = unfitted.first() {
        let names: Vec<&str> = unfitted.iter().map(|(name, _)| *name).collect();
        let message = format!(
            "these parts are marked as not on the board, but the simulation has them, as in KiCad: {}",
            names.join(", ")
        );
        let problem = Diagnostic::warning(code::IGNORED, message, *span);
        reports.push(problem.with_help("`Exclude from simulation` leaves them out"));
    }
    parts
}

/// The units of each symbol that takes part, in their order.
fn by_reference<'a>(
    instances: &'a [Instance],
    wired: &'a [Wired],
) -> BTreeMap<Natural<'a>, Vec<Unit<'a>>> {
    let mut units: BTreeMap<Natural<'_>, Vec<Unit<'_>>> = BTreeMap::new();
    for (instance, wired) in instances.iter().zip(wired) {
        for placed in &wired.symbols {
            let symbol = &instance.sheet.symbols[placed.symbol];
            let (reference, _) = symbol.on(&instance.identifiers);
            let unit = Unit { symbol, instance, unit: placed.unit, pins: &placed.pins };
            // A `#` marks what is no part, such as a power symbol.
            if !reference.starts_with('#') && !unit.is_excluded() {
                units.entry(Natural(reference)).or_default().push(unit);
            }
        }
    }
    units.values_mut().for_each(|units| units.sort_by_key(|unit| unit.unit));
    units
}

/// The pins of a symbol if its units fit together.
fn checked(
    reference: &str,
    units: &[Unit<'_>],
    nets: &Names,
) -> Result<Vec<(String, Node)>, Problem> {
    if let Some(twin) = units.windows(2).find(|pair| pair[0].unit == pair[1].unit) {
        let sheet = &twin[1].instance.path;
        let message = format!("another symbol on the sheet `{sheet}` has the same name");
        let help = "`Annotate Schematic` in KiCad gives each its own number";
        return Err(Problem(code::BAD_SYMBOL, message, help));
    }
    if reference.ends_with('?') {
        let help = "`Annotate Schematic` in KiCad gives it one";
        return Err(Problem(code::BAD_SYMBOL, "it has no number yet".to_owned(), help));
    }
    let library = &units[0].symbol.library;
    if !units[0].instance.sheet.definitions.contains_key(library) {
        let message = format!("the file does not contain its drawing `{library}`");
        return Err(Problem(code::DAMAGED, message, "open it in KiCad and save it again"));
    }
    let help = "connect all pins with the same number to one net";
    pins(units, nets).map_err(|message| Problem(code::BAD_SYMBOL, message, help))
}

/// All pins of all symbols, by their nets. A pin that two units share counts once for each net.
pub(crate) fn nets(instances: &[Instance], wired: &[Wired], names: &Names) -> Vec<Net> {
    let mut found: HashMap<Node, BTreeSet<(Natural<'_>, Natural<'_>)>> = HashMap::new();
    for (instance, wired) in instances.iter().zip(wired) {
        for placed in &wired.symbols {
            let (reference, _) = instance.sheet.symbols[placed.symbol].on(&instance.identifiers);
            for (number, node) in placed.pins.iter().filter(|_| !reference.starts_with('#')) {
                let pins = found.entry(names.net(*node)).or_default();
                pins.insert((Natural(reference), Natural(number)));
            }
        }
    }
    let mut nets: Vec<Net> = found
        .into_iter()
        .map(|(net, pins)| Net {
            name: names.name(net).0.to_owned(),
            pins: pins.iter().map(|(a, b)| (a.0.to_owned(), b.0.to_owned())).collect(),
        })
        .collect();
    nets.sort_by(|a, b| natural(&a.name, &b.name).then_with(|| a.pins.cmp(&b.pins)));
    nets
}

/// The names of nets that are in use.
struct Taken {
    names: HashMap<String, (Node, String)>,
}

impl Taken {
    /// The pins with the names of their nets in a netlist.
    fn named(
        &mut self,
        pins: Vec<(String, Node)>,
        nets: &Names,
    ) -> (Vec<(String, String)>, Vec<Problem>) {
        let mut named = Vec::with_capacity(pins.len());
        let mut clashes = Vec::new();
        for (number, net) in pins {
            let (whole, _) = nets.name(net);
            let short = names::in_netlist(whole);
            if let Some(other) = self.clash(&short, whole, net) {
                clashes.push(Problem(
                    code::SAME_NAME,
                    format!("the nets `{whole}` and `{other}` have the same name in a netlist"),
                    "give one of them another name with a label; upper and lower case count as equal",
                ));
            }
            named.push((number, short));
        }
        (named, clashes)
    }

    /// Another net whose name a netlist cannot tell from this one.
    fn clash(&mut self, short: &str, whole: &str, net: Node) -> Option<String> {
        let key = short.to_lowercase();
        if matches!(key.as_str(), "0" | "gnd" | "/0" | "/gnd") {
            return None;
        }
        let (known, name) = self.names.entry(key).or_insert_with(|| (net, whole.to_owned()));
        (*known != net).then(|| name.clone())
    }
}

/// The nets of the pins of all units, in the order of their numbers. A pin that all units share
/// is drawn with each of them, but need not be connected everywhere.
fn pins(units: &[Unit<'_>], nets: &Names) -> Result<Vec<(String, Node)>, String> {
    let mut found: Vec<(String, Node)> = Vec::new();
    let mut known: HashMap<&str, usize> = HashMap::new();
    for (number, node) in units.iter().flat_map(|unit| unit.pins) {
        let net = nets.net(*node);
        let Some(index) = known.get(number.as_str()) else {
            known.insert(number, found.len());
            found.push((number.clone(), net));
            continue;
        };
        let other = found[*index].1;
        let (name, count) = nets.name(net);
        let (other_name, other_count) = nets.name(other);
        if other == net || count == 1 {
            continue;
        }
        if other_count > 1 {
            return Err(format!("the pin `{number}` is on the nets `{other_name}` and `{name}`"));
        }
        found[*index].1 = net;
    }
    found.sort_by(|a, b| natural(&a.0, &b.0));
    Ok(found)
}

/// The fields with the variables of the project and those of the symbol, such as `${VALUE}`.
fn resolved(fields: &[Field], reference: &str, variables: &HashMap<String, String>) -> Vec<Field> {
    let is_marked = |field: &Field| field.value.contains("${");
    let mut all = HashMap::new();
    if fields.iter().any(is_marked) {
        all = variables.clone();
        for field in fields.iter().filter(|field| !is_marked(field)) {
            let is_basic = matches!(field.name.as_str(), "Value" | "Footprint" | "Datasheet");
            let name = if is_basic { field.name.to_uppercase() } else { field.name.clone() };
            // In a text, upper and lower case mean the same field.
            all.entry(name.to_uppercase()).or_insert_with(|| field.value.clone());
            all.insert(name, field.value.clone());
        }
        all.insert("REFERENCE".to_owned(), reference.to_owned());
    }
    let resolve = |field: &Field| {
        // The library finds its variables in the environment.
        let is_open = field.name != "Sim.Library" && is_marked(field);
        let value =
            if is_open { names::with_variables(&field.value, &all) } else { field.value.clone() };
        Field { name: field.name.clone(), value }
    };
    fields.iter().map(resolve).collect()
}
