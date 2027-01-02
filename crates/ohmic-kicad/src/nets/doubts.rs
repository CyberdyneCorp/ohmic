//! Nets with more than one name that KiCad connects in another way than the drawing says.
//!
//! On one sheet, all names of a net connect. Across sheets KiCad follows the strongest one, and a
//! weaker one can connect too much or too little. What it does depends on the order of its work, so
//! such a drawing gets a warning.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use super::{Node, Sets, Signal, Strength, Use};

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
    buses: (&[Node], &[Signal]),
    names: &HashMap<Node, (String, usize)>,
) -> Vec<Doubt> {
    let mut doubts = elsewhere(sets, uses, names);
    doubts.extend(shared(sets, uses, names));
    doubts.extend(on_buses(sets, uses, buses, names));
    doubts
}

/// Second names of nets that go through the pin of a sheet in a bus, if they have a global name, or
/// two names on one sheet that are signals of buses or go through another pin. A name for each
/// sheet is no trouble, and neither is a second one below in a net that is [`followed`]. A label with
/// the text of a global name is a second name too: `/D1` beside `D1`.
fn on_buses(
    sets: &mut Sets,
    uses: &[Use],
    (through, signals): (&[Node], &[Signal]),
    names: &HashMap<Node, (String, usize)>,
) -> Vec<Doubt> {
    let mut suspects: HashSet<Node> = HashSet::new();
    // The first name of each net on a sheet.
    let mut texts: HashMap<(usize, Node), &str> = HashMap::new();
    for (sheet, name, text) in signals {
        let net = sets.root(*name);
        if *texts.entry((*sheet, net)).or_insert(text) != text {
            suspects.insert(net);
        }
    }
    let pins = uses.iter().filter(|one| one.strength == Strength::SheetPin);
    let on_pin: HashSet<Node> = pins.map(|one| sets.root(one.node)).collect();
    let followed = followed(sets, uses, signals);
    for one in uses.iter().filter(|one| one.strength != Strength::SheetPin) {
        let net = sets.root(one.node);
        let is_second = *texts.entry((one.sheet, net)).or_insert(&one.text) != one.text;
        let is_followed = followed.get(&net).is_some_and(|top| *top != one.sheet);
        if one.strength == Strength::Shared || is_second && on_pin.contains(&net) && !is_followed {
            suspects.insert(net);
        }
    }
    let through: HashSet<Node> = through.iter().map(|name| sets.root(*name)).collect();
    let mut found = Vec::new();
    // Names with another text say more, so they go first.
    for with_same_text in [false, true] {
        for one in uses.iter().filter(|one| one.strength != Strength::SheetPin) {
            let net = sets.root(one.node);
            let Some((name, _)) = names.get(&net) else { continue };
            let is_other = if with_same_text {
                one.strength == Strength::Label && *name == one.text
            } else {
                !is_name(&one.text, name)
            };
            if through.contains(&net) && is_other && suspects.remove(&net) {
                found.push(doubt(one, net, names, DoubtKind::Bus));
            }
        }
    }
    found
}

/// The nets that `KiCad` follows through a bus even if they have second names below, with their
/// uppermost sheet: they are signals of a bus there, and have one part on each sheet, so that no other
/// sheet connects what is apart on one.
fn followed(sets: &mut Sets, uses: &[Use], signals: &[Signal]) -> HashMap<Node, usize> {
    let labels = uses.iter().map(|one| (one.sheet, one.node));
    let of_buses = signals.iter().map(|(sheet, node, _)| (*sheet, *node));
    let mut parts: HashMap<(usize, Node), Node> = HashMap::new();
    let mut divided = HashSet::new();
    let mut tops: HashMap<Node, usize> = HashMap::new();
    for (sheet, node) in labels.chain(of_buses.clone()) {
        let (net, part) = (sets.root(node), sets.parts.root(node));
        if *parts.entry((sheet, net)).or_insert(part) != part {
            divided.insert(net);
        }
        // A sheet has a greater number than the one that it is on.
        let top = tops.entry(net).or_insert(sheet);
        *top = sheet.min(*top);
    }
    let on_buses: HashSet<_> = of_buses.map(|(sheet, node)| (sets.root(node), sheet)).collect();
    tops.retain(|net, top| !divided.contains(net) && on_buses.contains(&(*net, *top)));
    tops
}

/// Whether a label with this text can give a net its name, which may have a sheet before it.
fn is_name(text: &str, net: &str) -> bool {
    net.strip_suffix(text).is_some_and(|sheet| sheet.is_empty() || sheet.ends_with('/'))
}

fn doubt(found: &Use, net: Node, names: &HashMap<Node, (String, usize)>, kind: DoubtKind) -> Doubt {
    let net = names.get(&net).map(|(name, _)| name.clone()).unwrap_or_default();
    Doubt { sheet: found.sheet, place: found.place.clone(), net, other: found.text.clone(), kind }
}

/// Second names on a sheet that also name another net: that of a sheet's pin there, or a global one.
/// The name that a net on one sheet only has in the end is no trouble.
fn elsewhere(sets: &mut Sets, uses: &[Use], names: &HashMap<Node, (String, usize)>) -> Vec<Doubt> {
    let mut texts: HashMap<(usize, Node), HashSet<&str>> = HashMap::new();
    let mut pins: HashMap<(usize, &str), Vec<Node>> = HashMap::new();
    let mut globals: HashMap<&str, Node> = HashMap::new();
    let mut sheets: HashMap<Node, BTreeSet<usize>> = HashMap::new();
    for one in uses {
        let net = sets.root(one.node);
        sheets.entry(net).or_default().insert(one.sheet);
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
        let is_first = names.get(&net).is_some_and(|(name, _)| is_name(text, name));
        if is_first && sheets[&net].len() == 1 || texts[&(one.sheet, net)].len() < 2 {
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

/// The global names on one wire of a net, with the piece of the net and the sheet that it is on.
#[derive(Default)]
struct Wire<'a> {
    piece: Node,
    sheet: usize,
    names: BTreeSet<&'a str>,
}

/// Whether all global names of a net meet on a wire, as where a drawing ties `VCC` to `+3V3`, while
/// other wires have one of them, and none is below the uppermost sheet of its piece. `KiCad`
/// connects such a net as it is drawn.
fn is_tied_once(wires: &HashMap<Node, Wire<'_>>, sheets: &HashMap<Node, BTreeSet<usize>>) -> bool {
    let all: BTreeSet<&str> = wires.values().flat_map(|wire| wire.names.iter().copied()).collect();
    // A sheet has a greater number than the one that it is on.
    let is_on_top = |wire: &Wire<'_>| sheets[&wire.piece].first() == Some(&wire.sheet);
    wires.values().any(|wire| wire.names == all)
        && wires
            .values()
            .all(|wire| is_on_top(wire) && (wire.names.len() == 1 || wire.names == all))
}

/// Second global names of nets that go through pins of sheets or have a third one. Two names that
/// meet on one sheet are no trouble, and neither is a net that holds together without global names,
/// nor one whose names are [tied](is_tied_once) in one way.
fn shared(sets: &mut Sets, uses: &[Use], names: &HashMap<Node, (String, usize)>) -> Vec<Doubt> {
    let mut sheets: HashMap<Node, BTreeSet<usize>> = HashMap::new();
    for one in uses {
        sheets.entry(sets.pieces.root(one.node)).or_default().insert(one.sheet);
    }
    let mut wires: HashMap<Node, HashMap<Node, Wire<'_>>> = HashMap::new();
    let mut seconds: HashMap<Node, BTreeMap<&str, &Use>> = HashMap::new();
    for one in uses.iter().filter(|one| one.strength == Strength::Shared) {
        let (net, piece) = (sets.root(one.node), sets.pieces.root(one.node));
        let wire = sets.wires.root(one.node);
        let wire = wires.entry(net).or_default().entry(wire).or_default();
        (wire.piece, wire.sheet) = (piece, one.sheet);
        wire.names.insert(&one.text);
        if names.get(&net).is_some_and(|(name, _)| *name != one.text) {
            seconds.entry(net).or_default().entry(&one.text).or_insert(one);
        }
    }
    let mut found = Vec::new();
    for (net, others) in seconds {
        let wires = &wires[&net];
        let pieces: HashSet<Node> = wires.values().map(|wire| wire.piece).collect();
        let is_wide = pieces.iter().any(|piece| sheets[piece].len() > 1);
        if pieces.len() > 1 && (others.len() > 1 || is_wide) && !is_tied_once(wires, &sheets) {
            found.extend(others.values().map(|one| doubt(one, net, names, DoubtKind::Division)));
        }
    }
    found.sort_by(|a, b| {
        (a.sheet, a.place.start, &a.other).cmp(&(b.sheet, b.place.start, &b.other))
    });
    found
}
