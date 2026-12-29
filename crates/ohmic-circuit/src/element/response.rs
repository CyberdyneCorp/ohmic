//! Sources with a filter: a function of `s`, perhaps with a delay, or a table over
//! frequency.

use std::sync::Arc;

use ohmic_base::{Dialect, Unknown};
use ohmic_device::{
    ElementKind, FrequencyTable, Layout as _, ParamSet, ParamValue, ResponseFormat,
};
use ohmic_event::{LineInstance, LineLaw};
use ohmic_syntax::{Expr, Value};

use super::Parts;
use super::controlled::is_current;
use super::laplace::Transfer;
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::{Filter, Gives, Link};

/// Impedance of the line that delays an output, in ohms. Its value has no effect.
const IMPEDANCE: f64 = 1000.0;

impl Elaborator {
    /// `E` or `G` with a transfer function.
    pub(super) fn filter(
        &mut self,
        mut parts: Parts<'_>,
        ends: [Unknown; 2],
        expr: Arc<Expr>,
        transfer: Transfer,
    ) -> Option<()> {
        let params = self.controlled_params(&mut parts)?;
        let gives = if is_current(&parts) { Gives::Current } else { Gives::Voltage };
        self.filtered(parts, ends, params, (expr, gives), transfer)
    }

    /// A source with a transfer function. A delay is that of a line without losses
    /// between two sources, which ends in its own impedance:
    ///
    /// ```text
    /// expression -- ratio -- early ====== late -- output
    /// ```
    pub(super) fn filtered(
        &mut self,
        parts: Parts<'_>,
        ends: [Unknown; 2],
        mut params: ParamSet,
        (expr, gives): (Arc<Expr>, Gives),
        Transfer { ratio, delay }: Transfer,
    ) -> Option<()> {
        let filter = Some(Filter::Laplace(ratio));
        if delay == 0.0 {
            let link = Link::Expression { scope: parts.scope, expr, gives, filter };
            return self.finish_expression(parts, ends, params, link);
        }
        let own_name = |suffix: &str| format!("{}#{suffix}", parts.name);
        let own = |suffix| Parts { name: own_name(suffix), args: Default::default(), ..parts };
        let early = self.layout.internal_node(&parts.name, "early");
        let late = self.layout.internal_node(&parts.name, "late");
        let ground = Unknown::GROUND;

        let copies = params.get("m").cloned();
        params.remove("m");
        let link = Link::Expression { scope: parts.scope, expr, gives: Gives::Voltage, filter };
        self.finish_expression(own("filter"), [early, ground], params, link)?;
        let (span, letter) = (parts.span, 't');
        let info =
            ElementInfo { span, letter, branch: None, inductance: None, copies: 1.0, terminals: 0 };
        let line = LineInstance {
            name: own_name("delay"),
            nodes: vec![early, ground, late, ground],
            law: LineLaw::Lossless { impedance: IMPEDANCE, delay },
            length: None,
            start: None,
            copies: 1.0,
        };
        self.add_line(info, line)?;
        let mut quiet = ParamSet::default();
        quiet.set("noisy", ParamValue::Number(0.0));
        let load = ElementKind::Resistor { value: Some(IMPEDANCE) };
        self.finish(own("load"), load, &[late, ground], None, quiet, Link::None)?;

        let mut params = ParamSet::default();
        if let Some(copies) = copies {
            params.set("m", copies);
        }
        let control = [late, ground];
        let output = match gives {
            Gives::Current => ElementKind::Vccs { control, gain: 1.0 },
            _ => ElementKind::Vcvs { control, gain: 1.0 },
        };
        self.finish(parts, output, &ends, None, params, Link::None)
    }

    /// `freq {input} = [keyword ...] (f, magnitude, phase) ... [delay=t]`, or
    /// `freq in+ in- f magnitude phase ...` of HSPICE. Gives the source back when
    /// it is another one.
    pub(super) fn table_over_frequency<'a>(
        &mut self,
        mut parts: Parts<'a>,
        ends: [Unknown; 2],
    ) -> Option<Result<(), Parts<'a>>> {
        let has_input = matches!(parts.args.positional.peek(1), Some(Value::Expr(_)));
        let is_listed = self.scopes.dialect == Dialect::Hspice;
        if parts.args.positional.word(0) != Some("freq") || !(has_input || is_listed) {
            return Some(Err(parts));
        }
        parts.args.positional.next();
        let input = if has_input {
            let Value::Expr(input) = self.next(&mut parts)? else { return None };
            input
        } else {
            let (first, second) = (self.next_word(&mut parts)?, self.next_word(&mut parts)?);
            Arc::new(Expr::voltage(&first.text, &second.text, first.span))
        };
        let table = self.frequency_table(&mut parts)?;
        let params = self.controlled_params(&mut parts)?;
        let gives = if is_current(&parts) { Gives::Current } else { Gives::Voltage };
        let filter = Some(Filter::Table(Arc::new(table)));
        let link = Link::Expression { scope: parts.scope, expr: input, gives, filter };
        self.finish_expression(parts, ends, params, link).map(Ok)
    }

    fn frequency_table(&mut self, parts: &mut Parts<'_>) -> Option<FrequencyTable> {
        let format = response_format(parts);
        let mut factor = 1.0;
        let mut delay = 0.0;
        for (name, place) in [("scale", &mut factor), ("delay", &mut delay)] {
            let is_known = (name == "scale") == (self.scopes.dialect == Dialect::Hspice);
            if is_known && let Some((_, [value])) = self.take(parts, &[name]) {
                *place = self.scopes.number(parts.scope, value)?;
            }
        }
        self.ignore_sampling(parts);
        let numbers = self.remaining_numbers(parts)?;
        let (rows, rest) = numbers.as_chunks::<3>();
        if !rest.is_empty() {
            let message = "a table over frequency needs three numbers for each frequency";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        }
        match FrequencyTable::new(rows, format, delay) {
            Ok(table) => Some(table.scaled(factor)),
            Err(message) => {
                self.scopes.error(code::BAD_VALUE, message, parts.span);
                None
            }
        }
    }
}

/// Takes the words that say what the numbers of a table are.
fn response_format(parts: &mut Parts<'_>) -> ResponseFormat {
    let (mut decibels, mut degrees, mut is_rectangular) = (true, true, false);
    loop {
        match parts.args.positional.word(0) {
            Some("mag") => decibels = false,
            Some("db") => decibels = true,
            Some("rad") => degrees = false,
            Some("deg") => degrees = true,
            Some("r_i") => is_rectangular = true,
            _ if is_rectangular => return ResponseFormat::Rectangular,
            _ => return ResponseFormat::Polar { decibels, degrees },
        }
        parts.args.positional.next();
    }
}
