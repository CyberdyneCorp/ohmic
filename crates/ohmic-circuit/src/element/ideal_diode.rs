//! The diode of `LTspice` that is made of straight lines: a `d` model with
//! `ron`, `roff`, `vfwd`, `vrev` or `rrev`.

use std::sync::Arc;

use ohmic_base::{Dialect, Span, Unknown};
use ohmic_device::{ModelCard, ParamSet};
use ohmic_syntax::Expr;
use ohmic_syntax::expr::Combine::{Add, Multiply};

use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Gives;

/// Any of these makes a diode ideal.
const MARKS: [&str; 5] = ["ron", "roff", "vfwd", "vrev", "rrev"];
/// What may stand beside them.
const SMOOTHING: [&str; 2] = ["epsilon", "revepsilon"];

const ACCEPTED: Accepted = Accepted { numbers: &["m"], lists: &[], flags: &["off"] };

/// A bend from the line of the open diode to a steeper one.
struct Bend {
    /// Where the lines meet, in the direction of the steeper one.
    volts: f64,
    /// Conductance beyond that of the open diode.
    siemens: f64,
    /// Width of the parabola that rounds the bend.
    width: f64,
}

impl Bend {
    /// The current that the bend adds at `voltage`.
    fn current(&self, voltage: Expr, span: Span) -> Expr {
        let number = |value| Expr::number(value, span);
        let past = voltage.combine(Add, &number(-self.volts));
        let line = |past: &Expr, shift: f64| {
            Expr::call("uramp", [past.clone().combine(Add, &number(shift))], span)
        };
        if self.width == 0.0 {
            return line(&past, 0.0).combine(Multiply, &number(self.siemens));
        }
        // A parabola touches both lines when it is centred where they meet.
        let half = self.width / 2.0;
        let inside = Expr::call("min", [line(&past, half), number(self.width)], span);
        let parabola = inside.clone().combine(Multiply, &inside);
        let parabola = parabola.combine(Multiply, &number(0.5 / self.width));
        parabola.combine(Add, &line(&past, -half)).combine(Multiply, &number(self.siemens))
    }
}

impl Elaborator {
    /// Whether the model of a diode asks for straight lines.
    pub(super) fn is_ideal_diode(&self, model: &ModelCard) -> bool {
        self.scopes.dialect == Dialect::Ltspice
            && model.kind == "d"
            && MARKS.iter().any(|name| model.params.get(name).is_some())
    }

    /// Adds an ideal diode as a source of current.
    pub(super) fn ideal_diode(
        &mut self,
        mut parts: Parts<'_>,
        names: [String; 2],
        ends: [Unknown; 2],
        model: &ModelCard,
    ) -> Option<()> {
        let span = parts.span;
        let known = |name: &str| {
            MARKS.contains(&name)
                || SMOOTHING.contains(&name)
                || ohmic_models::is_informational(name)
        };
        if let Some((name, _)) = model.params.iter().find(|(name, _)| !known(name)) {
            let message = format!(
                "the ideal diode `{}` has no parameter `{name}` here; it knows {} and {}",
                model.name,
                MARKS.map(|mark| format!("`{mark}`")).join(", "),
                SMOOTHING.map(|name| format!("`{name}`")).join(", "),
            );
            self.scopes.error(code::UNKNOWN_PARAMETER, message, span);
            return None;
        }
        let bends = self.bends(model, span)?;
        let mut params: ParamSet = self.params(&mut parts, &ACCEPTED)?;
        self.multiply(&parts, &mut params)?;
        let across = Expr::voltage(&names[0], &names[1], span);
        let reverse = across.clone().combine(Multiply, &Expr::number(-1.0, span));
        let [forward, backward] = bends.1;
        let open = across.clone().combine(Multiply, &Expr::number(bends.0, span));
        let mut current = open.combine(Add, &forward.current(across, span));
        if backward.volts.is_finite() {
            let back = backward.current(reverse, span).combine(Multiply, &Expr::number(-1.0, span));
            current = current.combine(Add, &back);
        }
        self.add_expression(parts, ends, Arc::new(current), Gives::Current, params)
    }

    /// The conductance of the open diode, and its bends forward and backward.
    fn bends(&mut self, model: &ModelCard, span: Span) -> Option<(f64, [Bend; 2])> {
        let value = |name: &str, default: f64| model.params.number(name).unwrap_or(default);
        let ron = value("ron", 1.0);
        let gmin = self.options.gmin;
        let open = model.params.number("roff").map_or(gmin, |ohms| 1.0 / ohms);
        let rrev = value("rrev", ron);
        let (forward, backward) = (value("epsilon", 0.0), value("revepsilon", 0.0));
        let is_possible = ron > 0.0
            && rrev > 0.0
            && open.is_finite()
            && open >= 0.0
            && forward >= 0.0
            && backward >= 0.0;
        if !is_possible {
            let message = format!(
                "the ideal diode `{}` needs resistances above zero and widths that are not negative",
                model.name
            );
            self.scopes.error(code::BAD_VALUE, message, span);
            return None;
        }
        let bend = |volts, ohms: f64, width| Bend { volts, siemens: 1.0 / ohms - open, width };
        let forward = bend(value("vfwd", 0.0), ron, forward);
        Some((open, [forward, bend(value("vrev", f64::INFINITY), rrev, backward)]))
    }
}
