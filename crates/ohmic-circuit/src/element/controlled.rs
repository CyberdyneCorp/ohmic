//! `E`, `F`, `G`, `H` and `B`.

use std::sync::Arc;

use ohmic_base::{Dialect, Span, Unknown};
use ohmic_device::{ElementKind, ParamSet};
use ohmic_event::next_product;
use ohmic_syntax::expr::Combine;
use ohmic_syntax::{Expr, Value};

use super::hspice_source::limited;
use super::{Accepted, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::{Gives, Link};

const VOLTAGE: Accepted = Accepted { numbers: &[], lists: &[], flags: &[] };
const CURRENT: Accepted = Accepted { numbers: &["m"], lists: &[], flags: &[] };
const BEHAVIORAL_VOLTAGE: Accepted =
    Accepted { numbers: &["tc1", "tc2", "temp", "dtemp"], lists: &[], flags: &[] };
const BEHAVIORAL_CURRENT: Accepted =
    Accepted { numbers: &["tc1", "tc2", "temp", "dtemp", "m"], lists: &[], flags: &[] };

/// Most controlling quantities of a polynomial. More is a typing error.
const MAX_DIMENSIONS: f64 = 1000.0;

impl Elaborator {
    /// `E` and `G`.
    pub(super) fn voltage_controlled(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let ends = self.nodes(&mut parts)?;
        self.source_kind(&mut parts)?;
        let mut parts = match self.table_over_frequency(parts, ends)? {
            Ok(()) => return Some(()),
            Err(parts) => parts,
        };
        let limits = self.output_limits(&mut parts)?;
        if let Some((input, function)) = self.filter_form(&mut parts)? {
            if limits.is_some() {
                let message = "limits of a source with a transfer function are not supported";
                self.scopes.error(code::UNSUPPORTED, message, parts.span);
                return None;
            }
            return self.filter(parts, ends, input, function);
        }
        let function = self.assigned_function(&mut parts)?;
        if let Some(expr) = self.expression_form(&mut parts)? {
            if let Some(function) = function {
                return self.filter(parts, ends, expr, function);
            }
            let expr = limits.map_or(expr.clone(), |limits| limited(&expr, 1.0, limits));
            return self.behavioral_source(parts, ends, expr);
        }
        let control: [Value; 2] = [self.next(&mut parts)?, self.next(&mut parts)?];
        if let Some(function) = function {
            let Some(input) = Self::control_expression(&parts, &control) else {
                let message = "the input of `laplace` is the voltage between two nodes";
                self.scopes.error(code::BAD_VALUE, message, parts.span);
                return None;
            };
            return self.filter(parts, ends, Arc::new(input), function);
        }
        if let (Some(limits), Some(input)) = (limits, Self::control_expression(&parts, &control)) {
            self.note_control(&parts, &control);
            let gain = self.gain(&mut parts)?;
            return self.behavioral_source(parts, ends, limited(&input, gain, limits));
        }
        if let Some(expr) = self.table_of_control(&mut parts, &control)? {
            return self.behavioral_source(parts, ends, expr);
        }
        let mut nodes = [Unknown::GROUND; 2];
        let mut reads = Vec::new();
        for (node, value) in nodes.iter_mut().zip(control) {
            *node = self.terminal(parts.scope, &value)?;
            if let Value::Word(word) = value {
                reads.push((*node, word));
            }
        }
        let gain = self.gain(&mut parts)?;
        let params = self.controlled_params(&mut parts)?;
        let kind = if is_current(&parts) {
            ElementKind::Vccs { control: nodes, gain }
        } else {
            ElementKind::Vcvs { control: nodes, gain }
        };
        self.finish(parts, kind, &ends, None, params, Link::Nodes(reads))
    }

    /// `F` and `H`.
    pub(super) fn current_controlled(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let ends = self.nodes(&mut parts)?;
        self.source_kind(&mut parts)?;
        let limits = self.output_limits(&mut parts)?;
        if parts.args.positional.word(0) == Some("poly") {
            let expr = Arc::new(self.polynomial(&mut parts)?);
            let expr = limits.map_or(expr.clone(), |limits| limited(&expr, 1.0, limits));
            return self.behavioral_source(parts, ends, expr);
        }
        let control = self.next_word(&mut parts)?;
        if let Some(limits) = limits {
            let input = Expr::current(&control.text, control.span);
            let gain = self.gain(&mut parts)?;
            return self.behavioral_source(parts, ends, limited(&input, gain, limits));
        }
        let gain = self.gain(&mut parts)?;
        let params = self.controlled_params(&mut parts)?;
        // The control is filled in once all elements are known.
        let unknown = Unknown::GROUND;
        let kind = if is_current(&parts) {
            ElementKind::Cccs { control: unknown, gain }
        } else {
            ElementKind::Ccvs { control: unknown, gain }
        };
        let link = Link::Current(parts.scope, control);
        self.finish(parts, kind, &ends, None, params, link)
    }

    /// `B`.
    pub(super) fn behavioral(&mut self, mut parts: Parts<'_>) -> Option<()> {
        let ends = self.nodes(&mut parts)?;
        let voltage = self.take(&mut parts, &["v"]);
        let current = self.take(&mut parts, &["i"]);
        let ((Some((_, [Value::Expr(expr)])), None) | (None, Some((_, [Value::Expr(expr)])))) =
            (voltage, current)
        else {
            let message = "expected either `v=expression` or `i=expression`";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        };
        let current = current.is_some();
        let function = self.assigned_function(&mut parts)?;
        let accepted = if current { &BEHAVIORAL_CURRENT } else { &BEHAVIORAL_VOLTAGE };
        let around = if current { &["rpar"][..] } else { &[] };
        let around = self.parasitics(&mut parts, around)?;
        let mut params = self.params(&mut parts, accepted)?;
        if current {
            self.multiply(&parts, &mut params)?;
        }
        let ends = self.add_parasitics(&parts, ends, &around, params.number("m"))?;
        let gives = if current { Gives::Current } else { Gives::Voltage };
        match function {
            Some(function) => self.filtered(parts, ends, params, (expr.clone(), gives), function),
            None => self.add_expression(parts, ends, expr.clone(), gives, params),
        }
    }

    /// The forms of `E` and `G` that become a behavioural source: `value=`,
    /// `poly` and `table`. The inner `None` stands for the linear form.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    fn expression_form(&mut self, parts: &mut Parts<'_>) -> Option<Option<Arc<Expr>>> {
        let own_name = if is_current(parts) { "cur" } else { "vol" };
        if let Some((_, [Value::Expr(expr)])) = self.take(parts, &["value", own_name]) {
            return Some(Some(expr.clone()));
        }
        match parts.args.positional.word(0) {
            Some("poly") => self.polynomial(parts).map(|expr| Some(Arc::new(expr))),
            Some("value") => {
                parts.args.positional.next();
                match self.next(parts)? {
                    Value::Expr(expr) => Some(Some(expr)),
                    other => {
                        let message = "`value` needs an expression in braces";
                        self.scopes.error(code::BAD_VALUE, message, other.span());
                        None
                    }
                }
            }
            Some("table") => self.table(parts).map(|expr| Some(Arc::new(expr))),
            Some("and" | "nand" | "or" | "nor") if self.scopes.dialect.is_ngspice() => {
                self.gate(parts).map(|expr| Some(Arc::new(expr)))
            }
            Some(form @ ("chebyshev" | "and" | "nand" | "or" | "nor")) => {
                let message = format!("the `{form}` form of this source is not supported");
                self.scopes.error(code::UNSUPPORTED, message, parts.span);
                None
            }
            _ => Some(None),
        }
    }

    /// Reads the gain as a value or as `gain=value`.
    fn gain(&mut self, parts: &mut Parts<'_>) -> Option<f64> {
        if let Some((_, [value])) = self.take(parts, &["gain"]) {
            return self.scopes.number(parts.scope, value);
        }
        self.next_number(parts)
    }

    pub(super) fn controlled_params(&mut self, parts: &mut Parts<'_>) -> Option<ParamSet> {
        if !is_current(parts) {
            return self.params(parts, &VOLTAGE);
        }
        let mut params = self.params(parts, &CURRENT)?;
        self.multiply(parts, &mut params)?;
        Some(params)
    }

    fn behavioral_source(
        &mut self,
        mut parts: Parts<'_>,
        ends: [Unknown; 2],
        expr: Arc<Expr>,
    ) -> Option<()> {
        let params = self.controlled_params(&mut parts)?;
        let gives = if is_current(&parts) { Gives::Current } else { Gives::Voltage };
        self.add_expression(parts, ends, expr, gives, params)
    }

    pub(super) fn add_expression(
        &mut self,
        parts: Parts<'_>,
        ends: [Unknown; 2],
        expr: Arc<Expr>,
        gives: Gives,
        params: ParamSet,
    ) -> Option<()> {
        let link = Link::Expression { scope: parts.scope, expr, gives, filter: None };
        self.finish_expression(parts, ends, params, link)
    }

    pub(super) fn finish_expression(
        &mut self,
        parts: Parts<'_>,
        ends: [Unknown; 2],
        params: ParamSet,
        link: Link,
    ) -> Option<()> {
        // The expression takes the place of this once all elements are known.
        let placeholder = ElementKind::Resistor { value: None };
        self.finish(parts, placeholder, &ends, None, params, link)
    }

    /// `table {expression} (x1, y1) (x2, y2) ...`.
    fn table(&mut self, parts: &mut Parts<'_>) -> Option<Expr> {
        parts.args.positional.next();
        let Value::Expr(input) = self.next(parts)? else {
            let message = "`table` needs an expression in braces";
            self.scopes.error(code::BAD_VALUE, message, parts.span);
            return None;
        };
        let numbers = self.remaining_numbers(parts)?;
        let numbers = numbers.into_iter().map(|value| Expr::number(value, input.span()));
        Some(Expr::call("table", std::iter::once((*input).clone()).chain(numbers), input.span()))
    }

    /// `and(n) controls (x1, y1) (x2, y2) ...`: a table of the smallest voltage, or of the
    /// largest with `or`. `nand` and `nor` read the values from the last to the first, as
    /// `multi_input_pwl` does.
    fn gate(&mut self, parts: &mut Parts<'_>) -> Option<Expr> {
        let form = self.next_word(parts)?;
        let controls = self.controls(parts, "a gate")?;
        let mut numbers = self.remaining_numbers(parts)?;
        if numbers.len() < 4 || numbers.len() % 2 != 0 {
            let message = format!("`{}` needs two or more points `(x, y)`", form.text);
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        }
        if form.text.starts_with('n') {
            let values: Vec<f64> = numbers.iter().skip(1).step_by(2).copied().collect();
            for (y, value) in numbers.iter_mut().skip(1).step_by(2).zip(values.into_iter().rev()) {
                *y = value;
            }
        }
        let choice = if form.text.ends_with("and") { "min" } else { "max" };
        let input = controls
            .into_iter()
            .reduce(|first, second| Expr::call(choice, [first, second], form.span))?;
        let numbers = numbers.into_iter().map(|value| Expr::number(value, form.span));
        Some(Expr::call("table", std::iter::once(input).chain(numbers), form.span))
    }

    /// `table=(x1, y1, x2, y2, ...)` of `LTspice` and ngspice, which follows the controls.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    fn table_of_control(
        &mut self,
        parts: &mut Parts<'_>,
        control: &[Value],
    ) -> Option<Option<Arc<Expr>>> {
        if self.scopes.dialect != Dialect::Ltspice && !self.scopes.dialect.is_ngspice() {
            return Some(None);
        }
        let Some((_, values)) = self.take(parts, &["table"]) else { return Some(None) };
        self.note_control(parts, control);
        let input = Self::control_expression(parts, control)?;
        let numbers: Vec<_> =
            values.iter().map(|value| self.scopes.number(parts.scope, value)).collect();
        let numbers = numbers.into_iter().collect::<Option<Vec<f64>>>()?;
        let numbers = numbers.into_iter().map(|value| Expr::number(value, parts.span));
        let table = Expr::call("table", std::iter::once(input).chain(numbers), parts.span);
        Some(Some(Arc::new(table)))
    }

    /// Notes the controlling nodes of an element that becomes an expression.
    fn note_control(&mut self, parts: &Parts<'_>, control: &[Value]) {
        for value in control {
            if let Value::Word(word) = value {
                self.note_node(parts.scope, word);
            }
        }
    }

    pub(super) fn remaining_numbers(&mut self, parts: &mut Parts<'_>) -> Option<Vec<f64>> {
        let values = std::mem::take(&mut parts.args.positional);
        let numbers: Vec<_> = values.map(|value| self.scopes.number(parts.scope, &value)).collect();
        numbers.into_iter().collect()
    }

    /// `poly(n) controls coefficients`, as an expression.
    fn polynomial(&mut self, parts: &mut Parts<'_>) -> Option<Expr> {
        parts.args.positional.next();
        let controls = self.controls(parts, "a polynomial")?;
        let mut coefficients = self.remaining_numbers(parts)?;
        match (&coefficients[..], controls.len()) {
            ([], _) => {
                let message = "this polynomial has no coefficients";
                self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
                return None;
            }
            // SPICE takes a single coefficient in one dimension as the gain.
            ([gain], 1) => coefficients = vec![0.0, *gain],
            _ => {}
        }
        Some(sum_of_terms(&controls, &coefficients, parts.span))
    }

    /// The number of controls of `what`, and then these.
    fn controls(&mut self, parts: &mut Parts<'_>, what: &str) -> Option<Vec<Expr>> {
        let size = self.next(parts)?;
        let count = self.scopes.number(parts.scope, &size)?;
        if !(1.0..=MAX_DIMENSIONS).contains(&count) || count.fract() != 0.0 {
            let message = format!("{what} cannot have {count} dimensions");
            self.scopes.error(code::BAD_VALUE, message, size.span());
            return None;
        }
        (0..count as usize).map(|_| self.control(parts)).collect()
    }

    /// One controlling voltage or current of a polynomial.
    fn control(&mut self, parts: &mut Parts<'_>) -> Option<Expr> {
        let first = self.next_word(parts)?;
        if matches!(parts.letter, 'f' | 'h') {
            return Some(Expr::current(&first.text, first.span));
        }
        let second = self.next_word(parts)?;
        self.note_node(parts.scope, &first);
        self.note_node(parts.scope, &second);
        Some(Expr::voltage(&first.text, &second.text, first.span))
    }
}

/// Whether the output of `E`, `F`, `G` or `H` is a current.
pub(super) fn is_current(parts: &Parts<'_>) -> bool {
    matches!(parts.letter, 'f' | 'g')
}

/// Builds `p0 + p1 x1 + ... + pn xn + p(n+1) x1 x1 + p(n+2) x1 x2 + ...`, the
/// order of SPICE2: by degree, and within a degree by the first factor.
pub(super) fn sum_of_terms(controls: &[Expr], coefficients: &[f64], span: Span) -> Expr {
    let mut sum = Expr::number(coefficients[0], span);
    // The factors of the present term, as indices that never decrease.
    let mut factors: Vec<usize> = Vec::new();
    for &coefficient in &coefficients[1..] {
        next_product(&mut factors, controls.len());
        if coefficient == 0.0 {
            continue;
        }
        let mut term = Expr::number(coefficient, span);
        for &factor in &factors {
            term = term.combine(Combine::Multiply, &controls[factor]);
        }
        sum = sum.combine(Combine::Add, &term);
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polynomial_terms_follow_the_order_of_spice2() {
        let mut factors = Vec::new();
        let mut terms = Vec::new();
        for _ in 0..19 {
            next_product(&mut factors, 3);
            terms.push(factors.iter().map(|factor| (factor + 1).to_string()).collect::<String>());
        }
        assert_eq!(
            terms,
            [
                "1", "2", "3", "11", "12", "13", "22", "23", "33", "111", "112", "113", "122",
                "123", "133", "222", "223", "233", "333"
            ]
        );
    }
}
