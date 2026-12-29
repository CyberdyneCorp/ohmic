//! What `LTspice` adds to an element: parasitic resistances, capacitances and
//! inductances, and words that only describe the part.

use ohmic_base::{Dialect, Unknown};
use ohmic_device::{ElementKind, Layout as _, ParamSet, ParamValue};

use super::Parts;
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Link;

/// Parameters that describe a part and do not change its behaviour.
const DESCRIPTIONS: [&str; 9] =
    ["mfg", "pn", "type", "tol", "pwr", "v", "irms", "ipk", "description"];

/// The parasitic elements of one element. They are left out where the netlist
/// does not give them or gives zero.
///
/// ```text
///       +-- rser -- element -- lser --+
///   +---+                 rlshunt --- +---+
///       +-------- rpar, cpar ---------+
/// ```
/// `rlshunt` is parallel to `lser`.
#[derive(Default)]
pub(super) struct Parasitics {
    rser: Option<f64>,
    /// `.option rseries`, which every inductor has once.
    rseries: Option<f64>,
    lser: Option<f64>,
    rlshunt: Option<f64>,
    rpar: Option<f64>,
    cpar: Option<f64>,
}

impl Elaborator {
    /// Takes those of the parasitics `names` that are given. Other dialects
    /// have none, so there they stay and are reported as unknown.
    pub(super) fn parasitics(
        &mut self,
        parts: &mut Parts<'_>,
        names: &[&str],
    ) -> Option<Parasitics> {
        let rseries = self.additions.series.filter(|_| parts.letter == 'l');
        let mut found = Parasitics { rseries, ..Parasitics::default() };
        if self.scopes.dialect != Dialect::Ltspice {
            return Some(found);
        }
        for &name in names {
            let Some((key, values)) = self.take(parts, &[name]) else { continue };
            let span = key.name.span;
            let [value] = values else {
                let message = format!("`{name}` takes one value");
                self.scopes.error(code::BAD_VALUE, message, span);
                return None;
            };
            let number = self.scopes.number(parts.scope, value)?;
            // Without any resistance the parallel path would be a short circuit.
            let is_parallel = matches!(name, "rpar" | "rlshunt");
            if number < 0.0 || is_parallel && number == 0.0 {
                let message = format!("`{name}` is {number}, which is not possible");
                self.scopes.error(code::BAD_VALUE, message, span);
                return None;
            }
            let place = match name {
                "rser" => &mut found.rser,
                "lser" => &mut found.lser,
                "rlshunt" => &mut found.rlshunt,
                "rpar" => &mut found.rpar,
                _ => &mut found.cpar,
            };
            *place = Some(number).filter(|number| *number > 0.0);
        }
        Some(found)
    }

    /// Removes the parameters that describe the part, with a warning.
    pub(super) fn drop_descriptions(&mut self, parts: &mut Parts<'_>) {
        if self.scopes.dialect != Dialect::Ltspice {
            return;
        }
        let mut names = Vec::new();
        parts.args.assigned.retain(|(key, _)| {
            let is_description = super::is_plain(key, &DESCRIPTIONS);
            if is_description {
                names.push(key.name.clone());
            }
            !is_description
        });
        for name in names {
            let message = format!("`{}` describes the part and has no effect", name.text);
            self.scopes.warn(code::INFORMATION_IGNORED, message, name.span);
        }
    }

    /// Adds the parasitic elements between `ends`, for `copies` in parallel.
    /// Returns the nodes that remain for the element itself.
    pub(super) fn add_parasitics(
        &mut self,
        parts: &Parts<'_>,
        ends: [Unknown; 2],
        parasitics: &Parasitics,
        copies: Option<f64>,
    ) -> Option<[Unknown; 2]> {
        let Parasitics { rser, rseries, lser, rlshunt, rpar, cpar } = *parasitics;
        let resistor = |ohms| ElementKind::Resistor { value: Some(ohms) };
        let mut inner = ends;
        if let Some(ohms) = rser {
            inner[0] = self.inner_node(parts, "rser", ends[0]);
            self.parasitic(parts, 'r', "rser", resistor(ohms), [ends[0], inner[0]], copies)?;
        }
        if let Some(ohms) = rseries {
            let outer =
                std::mem::replace(&mut inner[0], self.inner_node(parts, "rseries", ends[0]));
            let copies = Some(self.scopes[parts.scope].multiplier);
            self.parasitic(parts, 'r', "rseries", resistor(ohms), [outer, inner[0]], copies)?;
        }
        if let Some(henries) = lser {
            inner[1] = self.inner_node(parts, "lser", ends[1]);
            let across = [inner[1], ends[1]];
            let kind = ElementKind::Inductor { value: henries };
            self.parasitic(parts, 'l', "lser", kind, across, copies)?;
            if let Some(ohms) = rlshunt {
                self.parasitic(parts, 'r', "rlshunt", resistor(ohms), across, copies)?;
            }
        }
        if let Some(ohms) = rpar {
            self.parasitic(parts, 'r', "rpar", resistor(ohms), ends, copies)?;
        }
        if let Some(farads) = cpar {
            let kind = ElementKind::Capacitor { value: Some(farads) };
            self.parasitic(parts, 'c', "cpar", kind, ends, copies)?;
        }
        Some(inner)
    }

    fn inner_node(&mut self, parts: &Parts<'_>, name: &str, outer: Unknown) -> Unknown {
        let inner = self.layout.internal_node(&parts.name, name);
        self.layout.start_like(inner, outer);
        inner
    }

    /// Adds the element `letter` under the name `element#name`.
    fn parasitic(
        &mut self,
        parts: &Parts<'_>,
        letter: char,
        name: &str,
        kind: ElementKind,
        ends: [Unknown; 2],
        copies: Option<f64>,
    ) -> Option<()> {
        let name = format!("{}#{name}", parts.name);
        let own = Parts { name, letter, args: Default::default(), ..*parts };
        let mut params = ParamSet::default();
        if let Some(copies) = copies {
            params.set("m", ParamValue::Number(copies));
        }
        self.finish(own, kind, &ends, None, params, Link::None)
    }
}
