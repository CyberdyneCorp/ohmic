//! `.alter` of HSPICE: the netlist again with other statements.
//!
//! The statements of a block replace those before it that have the same name,
//! or ask for the same analysis. The others are added. A block starts from the
//! netlist as the one before left it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use ohmic_syntax::Card;

/// One statement: its file, its place there, and the library it came from.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub(crate) file: usize,
    pub(crate) card: usize,
    /// The outermost `.lib` that led to it, as an index into the calls.
    pub(crate) library: Option<usize>,
}

/// `.alter` to the next one, or to the end.
pub(crate) struct Block {
    /// The text after `.alter`, which may be empty.
    pub(crate) title: String,
    pub(crate) places: Vec<Place>,
    /// The libraries that `.del lib` takes out.
    pub(crate) deleted: Vec<usize>,
}

/// Statements of which a netlist has one: another one replaces it.
const SINGLE: [&str; 16] = [
    ".op", ".dc", ".tran", ".ac", ".noise", ".tf", ".sens", ".pz", ".sp", ".disto", ".stb", ".pss",
    ".hb", ".temp", ".step", ".four",
];

/// A statement on its own or a whole definition.
struct Unit {
    /// What it defines. Units without one never replace anything.
    key: Option<String>,
    range: Range<usize>,
}

impl Block {
    /// Changes the statements in `order` as this block asks.
    pub(crate) fn apply<'a>(&self, order: &mut Vec<Place>, card: impl Fn(&Place) -> &'a Card) {
        order.retain(|place| !place.library.is_some_and(|call| self.deleted.contains(&call)));
        let new = units(&self.places, &card);
        let mut by_key: HashMap<&str, Vec<Range<usize>>> = HashMap::new();
        for unit in &new {
            if let Some(key) = &unit.key {
                by_key.entry(key).or_default().push(unit.range.clone());
            }
        }
        let mut result = Vec::with_capacity(order.len() + self.places.len());
        let mut replaced: HashSet<&str> = HashSet::new();
        for Unit { key, range } in units(order, &card) {
            let Some((key, ranges)) = key.and_then(|key| by_key.get_key_value(&*key)) else {
                result.extend_from_slice(&order[range]);
                continue;
            };
            // The new ones take the place of the first, which keeps the order
            // of the results.
            if replaced.insert(key) {
                let new = ranges.iter().flat_map(|range| &self.places[range.clone()]);
                result.extend(new.copied());
            }
        }
        for Unit { key, range } in &new {
            if !key.as_ref().is_some_and(|key| replaced.contains(&**key)) {
                result.extend_from_slice(&self.places[range.clone()]);
            }
        }
        *order = result;
    }
}

/// Splits statements at the outermost level, so that a subcircuit stays whole.
fn units<'a>(places: &[Place], card: &impl Fn(&Place) -> &'a Card) -> Vec<Unit> {
    let mut found: Vec<Unit> = Vec::new();
    let mut depth = 0_usize;
    for (index, place) in places.iter().enumerate() {
        let card = card(place);
        let keyword = card.keyword();
        if depth == 0 {
            found.push(Unit { key: key(&keyword, card.text()), range: index..index });
        }
        match keyword.as_str() {
            ".subckt" | ".macro" | ".if" => depth += 1,
            ".ends" | ".eom" | ".endif" => depth = depth.saturating_sub(1),
            _ => {}
        }
        if let Some(unit) = found.last_mut() {
            unit.range.end = index + 1;
        }
    }
    found
}

/// What a statement defines, in one word.
fn key(keyword: &str, text: &str) -> Option<String> {
    let mut words = text.split(|c: char| c.is_whitespace() || c == '(').skip(1);
    let mut name = || words.find(|word| !word.is_empty()).map(str::to_ascii_lowercase);
    let kind = match keyword {
        ".subckt" | ".macro" => ".subckt",
        ".model" | ".data" => keyword,
        ".meas" | ".measure" => {
            let first = name()?;
            let name = if crate::command::is_measured(&first) { name()? } else { first };
            return Some(format!(".meas {name}"));
        }
        _ if SINGLE.contains(&keyword) => return Some(keyword.to_owned()),
        _ if keyword.starts_with('.') => return None,
        _ => return Some(keyword.to_owned()),
    };
    Some(format!("{kind} {}", name()?))
}
