//! `R`, `C` and `L` whose value, charge or flux is an expression of voltages,
//! currents or time.
//!
//! As in ngspice, a value stands for `v = R i`, `i = C dv/dt` and `v = L di/dt`.
//! A charge or flux stands for `i = dq/dt` and `v = d(flux)/dt`.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Unknown};
use ohmic_device::{ParamSet, ParamValue};
use ohmic_syntax::expr::{Combine, SLOPE};
use ohmic_syntax::{Expr, Value};

use super::controlled::sum_of_terms;
use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Gives;

/// Names of the value of a capacitor.
const CAPACITANCE: [&str; 3] = ["c", "cap", "capacitance"];
/// Names of the value of an inductor.
const INDUCTANCE: [&str; 2] = ["l", "inductance"];
/// What may stand in place of the value.
const CHARGE: &str = "q";
const FLUX: &str = "flux";
/// The voltage of a capacitor or current of an inductor in `LTspice`.
const OWN_VARIABLE: &str = "x";

/// What an element takes when its value is an expression.
const VARYING: Accepted =
    Accepted { numbers: &["tc1", "tc2", "temp", "dtemp", "m"], lists: &[], flags: &[] };
/// The same with an initial voltage or current.
const STARTING: Accepted =
    Accepted { numbers: &["tc1", "tc2", "temp", "dtemp", "m", "ic"], lists: &[], flags: &[] };

/// What the expression of a capacitor or inductor stands for.
enum Varying {
    /// The value in farads or henries.
    Size(Arc<Expr>),
    /// The charge or flux.
    Content(Arc<Expr>),
}

impl Elaborator {
    /// The value of a passive element, if it depends on voltages, currents or time.
    pub(super) fn varying_value(&self, parts: &Parts<'_>, names: &[&str]) -> Option<Arc<Expr>> {
        let assigned = parts.args.assigned.iter().find(|(key, _)| super::is_plain(key, names));
        let value = match assigned {
            Some((_, [value])) => value,
            _ => parts.args.positional.peek(2)?,
        };
        match value {
            Value::Expr(expr) if self.scopes.varies(parts.scope, expr) => Some(expr.clone()),
            _ => None,
        }
    }

    /// A resistor whose value is an expression: the current is the voltage
    /// over that value. As in ngspice, it has noise only if `noisy=1` or the script asks for it.
    pub(super) fn varying_resistor(&mut self, mut parts: Parts<'_>, ohms: &Expr) -> Option<()> {
        let current = self.across(&parts)?.combine(Combine::Divide, ohms);
        let ends = self.nodes(&mut parts)?;
        let is_noisy = self.is_noisy(&mut parts)?;
        let mut params = self.varying_params(&mut parts, &["r", "resistance"], &VARYING)?;
        // The temperature coefficients are those of the resistance.
        params.set("reciproctc", ParamValue::Number(1.0));
        if is_noisy {
            params.set("noisy", ParamValue::Number(1.0));
        }
        self.multiply(&parts, &mut params)?;
        self.add_expression(parts, ends, Arc::new(current), Gives::Current, params)
    }

    /// Whether such a resistor has noise.
    fn is_noisy(&mut self, parts: &mut Parts<'_>) -> Option<bool> {
        let Some((key, values)) = self.take(parts, &["noisy"]) else {
            return Some(self.scopes.changes.noisy_expressions);
        };
        if let [value] = values {
            return Some(self.scopes.number(parts.scope, value)? != 0.0);
        }
        self.scopes.error(code::BAD_VALUE, "`noisy` is one number", key.name.span);
        None
    }

    /// A capacitor with an expression as its value or charge. Gives the
    /// element back when it is another one.
    pub(super) fn varying_capacitor<'a>(
        &mut self,
        mut parts: Parts<'a>,
    ) -> Option<Result<(), Parts<'a>>> {
        let Some(value) = self.varying(&parts, &CAPACITANCE, CHARGE)? else {
            return Some(Err(parts));
        };
        let voltage = self.across(&parts)?;
        let ends = self.nodes(&mut parts)?;
        let (expr, gives, accepted) = match value {
            Varying::Size(farads) => {
                let slope = Expr::call(SLOPE, [voltage], parts.span);
                (Arc::new(slope.combine(Combine::Multiply, &farads)), Gives::Current, &VARYING)
            }
            Varying::Content(charge) => {
                (Arc::new(self.of_itself(&charge, &voltage)), Gives::Charge, &STARTING)
            }
        };
        let names = [&CAPACITANCE[..], &[CHARGE]].concat();
        let mut params = self.varying_params(&mut parts, &names, accepted)?;
        self.multiply(&parts, &mut params)?;
        self.add_expression(parts, ends, expr, gives, params).map(Ok)
    }

    /// The same for an inductor. Its current is an unknown.
    pub(super) fn varying_inductor<'a>(
        &mut self,
        mut parts: Parts<'a>,
    ) -> Option<Result<(), Parts<'a>>> {
        let Some(value) = self.varying(&parts, &INDUCTANCE, FLUX)? else {
            return Some(Err(parts));
        };
        let around = self.parasitics(&mut parts, &["rser", "rpar", "cpar"])?;
        let ends = self.nodes(&mut parts)?;
        let names = [&INDUCTANCE[..], &[FLUX]].concat();
        let mut params = self.varying_params(&mut parts, &names, &STARTING)?;
        // Each of `m` inductors in parallel has a part of the current.
        let copies = params.number("m").unwrap_or(1.0);
        self.positive(copies, "m", parts.span)?;
        params.remove("m");
        let own_name = &parts.name[self.scopes[parts.scope].path.len()..];
        let current = Expr::current(own_name, parts.span);
        let current = current.combine(Combine::Divide, &Expr::number(copies, parts.span));
        // In an expression of its own, the current of the inductor is that of one, too.
        let of_one = |expr: &Expr| match copies {
            1.0 => expr.clone(),
            _ => expr.replaced_current(own_name, &current),
        };
        let (expr, gives) = match value {
            Varying::Size(henries) => {
                let henries = of_one(&henries);
                let slope = Expr::call(SLOPE, [current.clone()], parts.span);
                (slope.combine(Combine::Multiply, &henries), Gives::Voltage)
            }
            Varying::Content(flux) => (self.of_itself(&of_one(&flux), &current), Gives::Flux),
        };
        // Those around it also count the copies of the subcircuit.
        let all = self.scopes[parts.scope].multiplier * copies;
        let ends = self.add_parasitics(&parts, ends, &around, Some(all))?;
        self.add_expression(parts, ends, Arc::new(expr), gives, params).map(Ok)
    }

    /// What varies in a capacitor or inductor. The inner `None` stands for an
    /// element with a constant value.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    fn varying(
        &mut self,
        parts: &Parts<'_>,
        sizes: &[&str],
        content: &'static str,
    ) -> Option<Option<Varying>> {
        let mut assigned = parts.args.assigned.iter();
        if let Some((key, values)) = assigned.find(|(key, _)| super::is_plain(key, &[content])) {
            let [Value::Expr(expr)] = values else {
                let message = format!("`{content}` needs an expression");
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
                return None;
            };
            return Some(Some(Varying::Content(expr.clone())));
        }
        Some(self.varying_value(parts, sizes).map(Varying::Size))
    }

    /// An expression of `LTspice` in which `x` stands for the voltage or current of
    /// the element itself.
    fn of_itself(&self, expr: &Expr, own: &Expr) -> Expr {
        match self.scopes.dialect {
            Dialect::Ltspice => expr.replaced(OWN_VARIABLE, own),
            _ => expr.clone(),
        }
    }

    /// The voltage between the nodes of the element, which are still to be read.
    fn across(&mut self, parts: &Parts<'_>) -> Option<Expr> {
        let positional = &parts.args.positional;
        let (Some(first), Some(second)) = (positional.word(0), positional.word(1)) else {
            self.too_short(parts);
            return None;
        };
        Some(Expr::voltage(first, second, parts.span))
    }

    /// Reads what follows the nodes of an element with an expression as its
    /// value. As in ngspice, a model and a size have no effect on it.
    fn varying_params(
        &mut self,
        parts: &mut Parts<'_>,
        value_names: &[&str],
        accepted: &Accepted,
    ) -> Option<ParamSet> {
        if self.take(parts, value_names).is_none() {
            parts.args.positional.next();
        }
        if let Some(Value::Word(word)) = parts.args.positional.peek(0)
            && self.scopes.has_model(parts.scope, &word.text)
        {
            let message = format!(
                "the value is an expression, so the model `{}` and a size have no effect",
                word.text
            );
            self.scopes.warn(code::INFORMATION_IGNORED, message, word.span);
            parts.args.positional.next();
            parts.args.assigned.retain(|(key, _)| !super::is_plain(key, &["l", "w"]));
        }
        if accepted.numbers.len() == VARYING.numbers.len()
            && let Some((key, _)) = self.take(parts, &["ic"])
        {
            let message = "`ic` beside a value that is an expression is not supported";
            let error = Diagnostic::error(code::UNSUPPORTED, message, key.name.span);
            let help =
                "give the voltage with `.ic v(node)=...`, or the charge instead of the value";
            self.scopes.reports.push(error.with_help(help));
            return None;
        }
        self.drop_descriptions(parts);
        let coefficients = self.temperature_coefficients(parts)?;
        let mut params = self.params(parts, accepted)?;
        for (name, coefficient) in ["tc1", "tc2"].into_iter().zip(coefficients) {
            params.set(name, ParamValue::Number(coefficient));
        }
        Some(params)
    }

    /// `C1 a b POLY c0 c1 ...` and `L1 a b POLY l0 l1 ...` of HSPICE: the value is
    /// `c0 + c1 x + c2 x^2 + ...`, where `x` is the voltage of the capacitor or the
    /// current of the inductor. So the charge or flux is its integral by `x`.
    pub(super) fn polynomial_storage<'a>(
        &mut self,
        mut parts: Parts<'a>,
    ) -> Option<Result<(), Parts<'a>>> {
        let is_polynomial = parts.args.positional.word(2) == Some("poly");
        if self.scopes.dialect != Dialect::Hspice || !is_polynomial {
            return Some(Err(parts));
        }
        let is_inductor = parts.letter == 'l';
        let own_name = parts.name[self.scopes[parts.scope].path.len()..].to_owned();
        let voltage = self.across(&parts)?;
        let ends: [Unknown; 2] = self.nodes(&mut parts)?;
        parts.args.positional.next();
        let values = self.remaining_numbers(&mut parts)?;
        if values.is_empty() {
            let message = "`poly` needs at least one coefficient";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        }
        let powers = values.iter().enumerate().map(|(power, value)| value / (power + 1) as f64);
        let coefficients: Vec<f64> = std::iter::once(0.0).chain(powers).collect();
        let mut params = self.params(&mut parts, &STARTING)?;
        let (variable, gives) = if is_inductor {
            let copies = params.number("m").unwrap_or(1.0);
            self.positive(copies, "m", parts.span)?;
            params.remove("m");
            let current = Expr::current(&own_name, parts.span);
            (current.combine(Combine::Divide, &Expr::number(copies, parts.span)), Gives::Flux)
        } else {
            self.multiply(&parts, &mut params)?;
            (voltage, Gives::Charge)
        };
        let content = sum_of_terms(&[variable], &coefficients, parts.span);
        self.add_expression(parts, ends, Arc::new(content), gives, params).map(Ok)
    }
}
