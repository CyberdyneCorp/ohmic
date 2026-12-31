//! Nets with more than one name that KiCad connects in another way than the drawing says.
//!
//! On one sheet, all names of a net connect. Across sheets KiCad follows the strongest one, and a
//! weaker one can connect too much or too little. What it does depends on the order of its work, so
//! such a drawing gets a warning.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use super::{Node, Sets, Strength, Use};

/// A place where KiCad may connect something else.
#[derive(Debug)]
pub(crate) struct Doubt {
    /// The number of the use of a sheet, and the place in its file.
    pub(crate) sheet: usize,
    pub(crate) place: Range<usize>,
    /// The name of the net, and the other name that it has.
    pub(crate) net: String,
    pub(crate) other: String,
    pub(crate) kind: DoubtKind,
}

/// What KiCad may do with the other name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DoubtKind {
    /// It connects the pin of a sheet that has this name.
    Pin,
    /// It connects the net that has this name on all sheets.
    Global,
    /// It leaves out a connection through this name.
    Division,
    /// It leaves out a connection through a bus.
    Bus,
    /// The names are those of two buses without labels that share signals. It connects the labels
    /// of the sheet to one of them.
    Overlap,
}

pub(super) fn find(
    sets: &mut Sets,
    uses: &[Use],
    buses: [&[(usize, Node)]; 2],
    names: &HashMap<Node, (String, usize)>,
) -> Vec<Doubt> {
    let mut doubts = elsewhere(sets, uses, names);
    doubts.extend(shared(sets, uses, names));
    doubts.extend(on_buses(sets, uses, buses, names));
    doubts
}

/// Second names of nets that go through the pin of a sheet in a bus, if they have a global name, or
/// two names on one sheet that are signals of buses or go through another pin. A name for each
/// sheet is no trouble.
fn on_buses(
    sets: &mut Sets,
    uses: &[Use],
    [through, signals]: [&[(usize, Node)]; 2],
    names: &HashMap<Node, (String, usize)>,
) -> Vec<Doubt> {
    let mut suspects: HashSet<Node> = HashSet::new();
    let mut signal: HashMap<(usize, Node), Node> = HashMap::new();
    for (sheet, name) in signals {
        let net = sets.root(*name);
        if signal.entry((*sheet, net)).or_insert(*name) != name {
            suspects.insert(net);
        }
    }
    let pins = uses.iter().filter(|one| one.strength == Strength::SheetPin);
    let on_pin: HashSet<Node> = pins.map(|one| sets.root(one.node)).collect();
    let mut texts: HashMap<(usize, Node), &str> = HashMap::new();
    for one in uses.iter().filter(|one| one.strength != Strength::SheetPin) {
        let net = sets.root(one.node);
        let is_second = *texts.entry((one.sheet, net)).or_insert(&one.text) != one.text;
        if one.strength == Strength::Shared || is_second && on_pin.contains(&net) {
            suspects.insert(net);
        }
    }
    let through: HashSet<Node> = through.iter().map(|(_, name)| sets.root(*name)).collect();
    let mut found = Vec::new();
    for one in uses.iter().filter(|one| one.strength != Strength::SheetPin) {
        let net = sets.root(one.node);
        let is_other = names.get(&net).is_some_and(|(name, _)| !name.ends_with(&one.text));
        if through.contains(&net) && is_other && suspects.remove(&net) {
            found.push(doubt(one, net, names, DoubtKind::Bus));
        }
    }
    found
}

fn doubt(found: &Use, net: Node, names: &HashMap<Node, (String, usize)>, kind: DoubtKind) -> Doubt {
    let net = names.get(&net).map(|(name, _)| name.clone()).unwrap_or_default();
    Doubt { sheet: found.sheet, place: found.place.clone(), net, other: found.text.clone(), kind }
}

/// Second names on a sheet that also name another net: that of a sheet's pin there, or a global one.
fn elsewhere(sets: &mut Sets, uses: &[Use], names: &HashMap<Node, (String, usize)>) -> Vec<Doubt> {
    let mut texts: HashMap<(usize, Node), HashSet<&str>> = HashMap::new();
    let mut pins: HashMap<(usize, &str), Vec<Node>> = HashMap::new();
    let mut globals: HashMap<&str, Node> = HashMap::new();
    for one in uses {
        let net = sets.root(one.node);
        if one.strength == Strength::SheetPin {
            pins.entry((one.sheet, &one.text)).or_default().push(net);
            continue;
        }
        texts.entry((one.sheet, net)).or_default().insert(&one.text);
        if one.strength == Strength::Shared {
            globals.insert(&one.text, net);
        }
    }
    let with_global: HashSet<Node> = globals.values().copied().collect();
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for one in uses.iter().filter(|one| one.strength != Strength::SheetPin) {
        let (net, text) = (sets.root(one.node), one.text.as_str());
        if texts[&(one.sheet, net)].len() < 2 {
            continue;
        }
        let is_other = |other: &Node| *other != net;
        let kind = if pins.get(&(one.sheet, text)).is_some_and(|nets| nets.iter().any(is_other)) {
            DoubtKind::Pin
        } else if with_global.contains(&net) && globals.get(text).is_some_and(is_other) {
            DoubtKind::Global
        } else {
            continue;
        };
        if seen.insert((net, text)) {
            found.push(doubt(one, net, names, kind));
        }
    }
    found
}

/// Second global names of nets that go through pins of sheets or have a third one. Two names that
/// meet on one sheet are no trouble, and neither is a net that holds together without global names.
fn shared(sets: &mut Sets, uses: &[Use], names: &HashMap<Node, (String, usize)>) -> Vec<Doubt> {
    let mut sheets: HashMap<Node, HashSet<usize>> = HashMap::new();
    for one in uses {
        sheets.entry(sets.pieces.root(one.node)).or_default().insert(one.sheet);
    }
    let mut pieces: HashMap<Node, HashSet<Node>> = HashMap::new();
    let mut seconds: HashMap<Node, BTreeMap<&str, &Use>> = HashMap::new();
    for one in uses.iter().filter(|one| one.strength == Strength::Shared) {
        let (net, piece) = (sets.root(one.node), sets.pieces.root(one.node));
        pieces.entry(net).or_default().insert(piece);
        if names.get(&net).is_some_and(|(name, _)| *name != one.text) {
            seconds.entry(net).or_default().entry(&one.text).or_insert(one);
        }
    }
    let mut found = Vec::new();
    for (net, others) in seconds {
        let pieces = &pieces[&net];
        let is_wide = pieces.iter().any(|piece| sheets[piece].len() > 1);
        if pieces.len() > 1 && (others.len() > 1 || is_wide) {
            found.extend(others.values().map(|one| doubt(one, net, names, DoubtKind::Division)));
        }
    }
    found.sort_by_key(|one| (one.sheet, one.place.start));
    found
}
