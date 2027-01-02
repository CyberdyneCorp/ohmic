//! Reads `.faults`, and makes the list of faults from it.

use ohmic_base::Diagnostic;
use ohmic_circuit::{Change, Part, PartChange};
use ohmic_syntax::Value;
use ohmic_syntax::settings::{
    Line, Read, UNKNOWN_NAME, assignments, number, refuse, refuse_value, share, single, word,
};

use super::{Fault, FaultKind};
use crate::pattern::{Pattern, any_fits};

/// Large for the parts on a board, and small for the leakage that the solver adds (`gmin`).
const OPEN: f64 = 1e9;
/// A bridge of solder.
const SHORT: f64 = 10e-3;

/// Sources and ideal helpers, which nobody solders.
const IDEAL: [char; 9] = ['v', 'i', 'e', 'f', 'g', 'h', 'b', 'k', 'a'];

/// `.faults [open=ohms] [short=ohms] [drift=share,...] [inside=names] [only=names]
/// [without=names] [sources=yes]`
#[derive(Clone, Debug)]
pub struct FaultRules {
    /// The resistance of an open pin.
    pub open: f64,
    /// The resistance of a short.
    pub short: f64,
    /// How far values drift in both directions, as shares.
    pub drift: Vec<f64>,
    /// Whether sources and ideal elements fail too.
    pub sources: bool,
    inside: Vec<Pattern>,
    only: Vec<Pattern>,
    without: Vec<Pattern>,
}

impl Default for FaultRules {
    fn default() -> Self {
        Self {
            open: OPEN,
            short: SHORT,
            drift: Vec::new(),
            sources: false,
            inside: Vec::new(),
            only: Vec::new(),
            without: Vec::new(),
        }
    }
}

pub(crate) fn fault_rules(line: &Line<'_>) -> Read<FaultRules> {
    let mut rules = FaultRules::default();
    for (key, values) in assignments(&line.command.args)? {
        let names = || values.iter().map(Pattern::read).collect::<Read<Vec<_>>>();
        match key.text.as_str() {
            "open" | "short" => {
                let found = single(key, values)?;
                let ohms = number(found)?;
                if ohms <= 0.0 {
                    return refuse_value("the resistance must be above zero", found.span);
                }
                *(if key.text == "open" { &mut rules.open } else { &mut rules.short }) = ohms;
            }
            "drift" => rules.drift = values.iter().map(drift).collect::<Read<_>>()?,
            "inside" => rules.inside = names()?,
            "only" => rules.only = names()?,
            "without" => rules.without = names()?,
            "sources" => {
                let found = single(key, values)?;
                rules.sources = match found.text.as_str() {
                    "yes" => true,
                    "no" => false,
                    _ => return refuse_value("`sources` is `yes` or `no`", found.span),
                };
            }
            _ => {
                let known = "`.faults` has open, short, drift, inside, only, without and sources";
                return refuse(known, key.span);
            }
        }
    }
    if rules.short >= rules.open {
        let message = "the resistance of a short must be below that of an open pin";
        return refuse_value(message, line.command.name.span);
    }
    Ok(rules)
}

fn drift(value: &Value) -> Read<f64> {
    let found = word(value)?;
    match share(found).filter(|share| *share > 0.0 && *share < 1.0) {
        Some(share) => Ok(share),
        None => refuse_value(
            "a drift is a share between 0 and 100 %, and goes in both directions",
            found.span,
        ),
    }
}

/// The faults of a circuit, and the parts that have none.
#[derive(Default)]
pub(super) struct Planned {
    pub(super) faults: Vec<Fault>,
    pub(super) left_out: Vec<String>,
    pub(super) without_drift: Vec<String>,
}

/// The elements whose value could drift if it is a number.
const WITH_VALUE: [char; 5] = ['r', 'c', 'l', 'v', 'i'];

/// The elements with two pins through which not the same current must flow, as there can be a ground
/// inside.
const WITH_GROUND: [char; 2] = ['x', 'n'];

impl FaultRules {
    /// Names that fit no part.
    pub(crate) fn problems(&self, parts: &[Part]) -> Vec<Diagnostic> {
        let unknown = |pattern: &&Pattern| !parts.iter().any(|part| pattern.fits(&part.name));
        let is_everything = |pattern: &&Pattern| pattern.text != "*";
        let inside = self.inside.iter().filter(is_everything);
        let names = self.only.iter().chain(&self.without).chain(inside).filter(unknown);
        let error = |name: &Pattern| {
            let message = format!("the netlist has no element `{}`", name.text);
            Diagnostic::error(UNKNOWN_NAME, message, name.span)
        };
        let within = |name: &&Pattern| {
            let mut own = parts.iter().filter(|part| name.fits(&part.name));
            own.all(|part| part.letter != 'x')
        };
        let no_subcircuit = |name: &Pattern| {
            let message = format!("`{}` is no subcircuit, so nothing is inside of it", name.text);
            Diagnostic::error(UNKNOWN_NAME, message, name.span)
        };
        let known = self.inside.iter().filter(is_everything).filter(|name| !unknown(name));
        names.map(error).chain(known.filter(within).map(no_subcircuit)).collect()
    }

    /// Whether the part is in the main circuit, in a subcircuit that is to be looked into, or named.
    fn is_reached(&self, part: &Part) -> bool {
        let is_inside = |pattern: &Pattern| pattern.text == "*" || pattern.fits(&part.instance);
        part.instance.is_empty()
            || self.inside.iter().any(is_inside)
            || any_fits(&self.only, &part.name)
    }

    fn is_left_out(&self, part: &Part) -> bool {
        let is_ideal = !self.sources && IDEAL.contains(&part.letter);
        let is_named = any_fits(&self.only, &part.name);
        (is_ideal && !is_named)
            || (!self.only.is_empty() && !is_named)
            || any_fits(&self.without, &part.name)
    }

    /// Every fault, one part after the other.
    pub(super) fn plan(&self, parts: &[Part]) -> Planned {
        let mut planned = Planned::default();
        for part in parts.iter().filter(|part| self.is_reached(part)) {
            let before = planned.faults.len();
            if !self.is_left_out(part) {
                self.add(part, &mut planned.faults);
                let has_value = part.value.is_some_and(|value| value != 0.0);
                if !self.drift.is_empty() && !has_value && WITH_VALUE.contains(&part.letter) {
                    planned.without_drift.push(part.name.clone());
                }
            }
            if planned.faults.len() == before {
                planned.left_out.push(part.name.clone());
            }
        }
        planned
    }

    fn add(&self, part: &Part, faults: &mut Vec<Fault>) {
        let mut push = |kind, change| {
            let change = PartChange { element: part.name.clone(), change };
            faults.push(Fault { part: part.name.clone(), kind, change });
        };
        // A bulk at the source is no pin of its own: both are joined within the part.
        let is_joined = |pin: usize| {
            let same = |other: usize| part.pins.get(other).map(|pin| &pin.node);
            part.letter == 'm' && pin == 3 && same(3) == same(2)
        };
        let pins: Vec<usize> = (0..part.pins.len())
            .filter(|pin| !part.pins[*pin].is_digital && !is_joined(*pin))
            .filter(|pin| !part.pins[*pin].is_temperature)
            .collect();
        let electrical = part.pins.iter().filter(|pin| !pin.is_temperature).count();
        let has_two = electrical == 2 && !WITH_GROUND.contains(&part.letter);
        // The same current flows through both pins, so one of them is enough.
        for &pin in pins.iter().take(if has_two { 1 } else { pins.len() }) {
            let name = (!has_two).then(|| part.pins[pin].name.clone());
            push(FaultKind::Open(name), Change::Open { pin, ohms: self.open, to_ground: false });
        }
        for (place, &first) in pins.iter().enumerate() {
            for &second in &pins[place + 1..] {
                let ends = [&part.pins[first], &part.pins[second]];
                if ends[0].node == ends[1].node {
                    continue;
                }
                let names = (!has_two).then(|| ends.map(|pin| pin.name.clone()));
                let change = Change::Short { pins: [first, second], ohms: self.short };
                push(FaultKind::Short(names), change);
            }
        }
        for share in self.drift.iter().filter(|_| part.value.is_some_and(|value| value != 0.0)) {
            for share in [*share, -share] {
                push(FaultKind::Drift(share), Change::Value(1.0 + share));
            }
        }
    }
}
