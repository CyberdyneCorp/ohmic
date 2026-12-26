//! The words that HSPICE puts before the controls of `E`, `F`, `G` and `H`,
//! and the limits of such a source.

use std::sync::Arc;

use ohmic_base::Dialect;
use ohmic_syntax::expr::Combine::Multiply;
use ohmic_syntax::{Expr, Value};

use super::Parts;
use crate::code;
use crate::elaborate::Elaborator;

/// Kinds of sources that this program does not have.
const UNSUPPORTED: [&str; 10] =
    ["opamp", "transformer", "delay", "vcr", "vccap", "pwl", "ppwl", "npwl", "spur", "foster"];

impl Elaborator {
    /// Drops the word that repeats what the letter says, such as `vcvs`, and
    /// reports those for something else.
    pub(super) fn source_kind(&mut self, parts: &mut Parts<'_>) -> Option<()> {
        if self.scopes.dialect != Dialect::Hspice {
            return Some(());
        }
        let own = match parts.letter {
            'e' => "vcvs",
            'f' => "cccs",
            'g' => "vccs",
            _ => "ccvs",
        };
        // A node may have the name of a kind, but then its partner and the
        // gain follow, and nothing else.
        let rest = &parts.args.positional;
        let has_more = rest.len() > 3
            || !rest.peek(2).is_some_and(|gain| self.scopes.is_numeric(parts.scope, gain));
        match parts.args.positional.word(0) {
            Some(word) if word == own => {
                parts.args.positional.next();
            }
            Some(word) if UNSUPPORTED.contains(&word) && has_more => {
                let message = format!("the `{word}` form of this source is not supported");
                self.scopes.error(code::UNSUPPORTED, message, parts.span);
                return None;
            }
            _ => {}
        }
        Some(())
    }

    /// Takes `max` and `min`. The outer `None` means a reported error, the
    /// inner one that there are no limits.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    pub(super) fn output_limits(&mut self, parts: &mut Parts<'_>) -> Option<Option<[f64; 2]>> {
        if self.scopes.dialect != Dialect::Hspice {
            return Some(None);
        }
        let mut limits = [f64::NEG_INFINITY, f64::INFINITY];
        let mut found = false;
        for (limit, name) in limits.iter_mut().zip(["min", "max"]) {
            if let Some((key, values)) = self.take(parts, &[name]) {
                let [value] = values else {
                    let message = format!("`{name}` takes one value");
                    self.scopes.error(code::BAD_VALUE, message, key.name.span);
                    return None;
                };
                *limit = self.scopes.number(parts.scope, value)?;
                found = true;
            }
        }
        if limits[0] > limits[1] {
            let message = "`min` is greater than `max`";
            self.scopes.error(code::BAD_VALUE, message, parts.span);
            return None;
        }
        Some(found.then_some(limits))
    }

    /// The controlling quantity of the linear form as an expression.
    pub(super) fn control_expression(parts: &Parts<'_>, control: &[Value]) -> Option<Expr> {
        match control {
            [Value::Word(first), Value::Word(second)] => {
                Some(Expr::voltage(&first.text, &second.text, parts.span))
            }
            [Value::Word(source)] => Some(Expr::current(&source.text, parts.span)),
            _ => None,
        }
    }
}

/// `gain * control`, kept between the limits.
pub(super) fn limited(control: &Expr, gain: f64, limits: [f64; 2]) -> Arc<Expr> {
    let span = control.span();
    let mut value = Expr::number(gain, span).combine(Multiply, control);
    for (limit, function) in limits.into_iter().zip(["max", "min"]) {
        if limit.is_finite() {
            value = Expr::call(function, [value, Expr::number(limit, span)], span);
        }
    }
    Arc::new(value)
}
