//! Runs parsed statements on a table.

use std::ops::RangeInclusive;

use ohmic_base::{Diagnostic, Dialect, Severity, SourceId, Span};
use ohmic_results::{Signal, Table};

use crate::expression;
use crate::scope::{Failure, Place, Scope};
use crate::statement::{self, Event, Function, Kind, Level, Point, Range};
use crate::token::{Token, complete, tokenize};
use crate::wave::{Position, ROUNDING, Scale, Summary};
use crate::{Measurement, Names, code};

/// The analyses a statement can name.
const ANALYSES: [&str; 38] = [
    "op",
    "dc",
    "ac",
    "tran",
    "noise",
    "tf",
    "sens",
    "pz",
    "sp",
    "disto2",
    "disto3",
    "distosum",
    "distodiff",
    "distoim3",
    "stb",
    "stbinfo",
    "pss",
    "pssfreq",
    "pssinfo",
    "hb",
    "hbtime",
    "hberror",
    "pnoise",
    "pnoiseinfo",
    "loadpull",
    "loadpullinfo",
    "pac",
    "pacharm",
    "pacinfo",
    "pxf",
    "pxfharm",
    "pxfinfo",
    "env",
    "envharm",
    "envfft",
    "envinfo",
    "losses",
    "ratings",
];

/// `find` needs a place on the scale, if there is one.
const NO_PLACE: &str = "`at` or `when` is missing";

/// Analyses with results that may be a single point.
const POINTS: [&str; 14] = [
    "op",
    "tf",
    "sens",
    "pz",
    "stbinfo",
    "pssinfo",
    "hberror",
    "pnoiseinfo",
    "loadpullinfo",
    "envinfo",
    "pacinfo",
    "pxfinfo",
    "losses",
    "ratings",
];

pub(crate) fn evaluate(
    statements: &[(String, Span)],
    table: &Table,
    names: Names<'_>,
) -> (Vec<Measurement>, Vec<Diagnostic>) {
    let (results, diagnostics, _) = evaluate_all(statements, table, names);
    (results, diagnostics)
}

pub(crate) fn finished(
    statements: &[(String, Span)],
    table: &Table,
    names: Names<'_>,
) -> Option<Vec<Measurement>> {
    let end = *table.columns.first()?.last()?;
    let (results, diagnostics, kinds) = evaluate_all(statements, table, names);
    // Parameters alone do not wait for anything.
    let is_measured = kinds.iter().any(|kind| !matches!(kind, Kind::Parameter(_)));
    let is_finished = is_measured
        && kinds.iter().all(|kind| kind.is_settled(end))
        && results.iter().all(|result| result.value.is_ok())
        && diagnostics.iter().all(|found| found.severity != Severity::Error);
    is_finished.then_some(results)
}

/// The same with what the statements measure.
fn evaluate_all(
    statements: &[(String, Span)],
    table: &Table,
    names: Names<'_>,
) -> (Vec<Measurement>, Vec<Diagnostic>, Vec<Kind>) {
    let mut kinds = Vec::new();
    let mut scope = Scope::new(names);
    let mut data = Data { table, scale: None };
    let (mut results, mut diagnostics) = (Vec::new(), Vec::new());
    for (text, span) in statements {
        let place = Place { text, span: *span };
        let words = match Words::read(place, names.dialect) {
            Ok(words) if words.analysis != table.info.analysis => continue,
            Ok(words) => words,
            Err(diagnostic) => {
                diagnostics.push(*diagnostic);
                continue;
            }
        };
        let (name, tokens) = (words.name, &words.rest);
        let outcome = statement::parse(tokens, place, &scope, &mut diagnostics).and_then(|kind| {
            let value = data.measure(&kind, &scope, place, &mut diagnostics);
            kinds.push(kind);
            value
        });
        scope.record(&name, outcome.as_ref().ok().copied());
        let value = match outcome {
            Ok(value) => Ok(value),
            Err(Failure::Unmeasured(message)) => Err(message),
            Err(Failure::Malformed(diagnostic)) => {
                diagnostics.push(*diagnostic);
                continue;
            }
        };
        results.push(Measurement { name, value });
    }
    (results, diagnostics, kinds)
}

pub(crate) fn subject(text: &str, dialect: Dialect) -> Option<(&'static str, String)> {
    let place = Place { text, span: Span::new(SourceId(0), 0, 0) };
    Words::read(place, dialect).ok().map(|words| (words.analysis, words.name))
}

/// The start of a statement, split from the rest.
struct Words<'a> {
    analysis: &'static str,
    name: String,
    rest: Vec<Token<'a>>,
}

impl<'a> Words<'a> {
    fn read(place: Place<'a>, dialect: Dialect) -> Result<Self, Box<Diagnostic>> {
        let malformed = |message: String| Diagnostic::error(code::MALFORMED, message, place.span);
        let mut rest = tokenize(place.text).map_err(malformed)?;
        let Some(&first) = rest.first() else {
            return Err(malformed("the statement is empty".into()).into());
        };
        let Some(analysis) = ANALYSES.into_iter().find(|name| first.is(name)) else {
            let message = format!("measurements on `{}` are not supported", first.text);
            let help = "start with the analysis: tran, dc, ac, noise, op, tf, sens, pz, sp or a table of \
                        disto such as disto2";
            let error = Diagnostic::error(code::UNSUPPORTED, message, place.token(first));
            return Err(error.with_help(help).into());
        };
        let name = match rest.get(1) {
            Some(name) if name.text != "=" => name.unquoted().0.to_owned(),
            _ => return Err(malformed("the result has no name".into()).into()),
        };
        rest.drain(..2);
        if dialect == Dialect::Ltspice {
            rest = complete(rest);
        }
        Ok(Self { analysis, name, rest })
    }
}

/// The table being measured. Its scale is prepared when first needed.
struct Data<'a> {
    table: &'a Table,
    scale: Option<Scale>,
}

impl Data<'_> {
    fn measure(
        &mut self,
        kind: &Kind,
        scope: &Scope,
        place: Place<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<f64, Failure> {
        if let Kind::Parameter(value) = kind {
            return Ok(*value);
        }
        if let Kind::Value(signal) = kind {
            return self.only_value(signal, scope, place);
        }
        if self.scale.is_none() {
            let Some(x) = self.table.scale() else {
                let message = "the results are a single point, so only `param` and \
                               `find` without `at` can be used";
                return Err(Failure::Unmeasured(message.into()));
            };
            self.scale = Some(Scale::new(x));
        }
        let Some(scale) = &self.scale else { return Err(no_data()) };
        let query = Query { table: self.table, scale, scope };
        let value = query.measure(kind, place, diagnostics)?;
        if value.is_finite() {
            return Ok(value);
        }
        Err(Failure::Unmeasured(format!("the result is not a finite number ({value})")))
    }

    /// The value of a signal when there is only one.
    fn only_value(&self, signal: &str, scope: &Scope, place: Place<'_>) -> Result<f64, Failure> {
        if self.table.info.has_scale() || !POINTS.contains(&self.table.info.analysis) {
            return Err(place.malformed(NO_PLACE));
        }
        if let Some(text) = expression::inside(signal) {
            let values = expression::values(text, self.table, scope, place)?;
            return values.first().copied().ok_or_else(no_data);
        }
        let signal = Signal::resolve(&self.table.info, signal).map_err(Failure::Unmeasured)?;
        signal.values(self.table).first().copied().ok_or_else(no_data)
    }
}

fn no_data() -> Failure {
    Failure::Unmeasured("the results are empty".into())
}

/// One measurement in progress.
#[derive(Clone, Copy)]
struct Query<'a> {
    table: &'a Table,
    scale: &'a Scale,
    scope: &'a Scope,
}

impl Query<'_> {
    fn measure(
        self,
        kind: &Kind,
        place: Place<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<f64, Failure> {
        match kind {
            Kind::Parameter(value) => Ok(*value),
            Kind::Value(_) => Err(place.malformed(NO_PLACE)),
            Kind::Delay { trigger, target } => {
                let start = self.scale_at(trigger, "the trigger", place, diagnostics)?;
                Ok(self.scale_at(target, "the target", place, diagnostics)? - start)
            }
            Kind::When(event) => Ok(self.event(event, "the event", place, diagnostics)?.x),
            Kind::Find { signal, at } => {
                let y = self.signal(signal, place)?;
                self.warn_if_real_part(signal, place, diagnostics);
                Ok(self.scale.value(&y, self.position(at, place, diagnostics)?))
            }
            Kind::Derivative { signal, at } => {
                let y = self.signal(signal, place)?;
                self.warn_if_real_part(signal, place, diagnostics);
                let position = self.position(at, place, diagnostics)?;
                self.scale
                    .slope(&y, position)
                    .ok_or_else(|| Failure::Unmeasured("a slope needs at least two samples".into()))
            }
            Kind::Window { function, signal, range } => {
                let y = self.signal(signal, place)?;
                self.warn_if_real_part(signal, place, diagnostics);
                let mut window = self.window(range, place, diagnostics)?;
                self.warn_if_clipped(range, place, diagnostics);
                // The lines of a spectrum have nothing between them, so that the
                // slope from the one at 0 Hz must not count as a peak.
                if self.table.info.analysis == "sp" && function.is_extreme() {
                    window = self.scale.samples_within(&window).ok_or_else(|| {
                        Failure::Unmeasured(
                            "the window contains no frequency of the results".into(),
                        )
                    })?;
                }
                let summary = self.scale.summarize(&y, &window).ok_or_else(|| {
                    let message = "the window contains no results";
                    Failure::Unmeasured(message.into())
                })?;
                apply(*function, &summary)
            }
        }
    }

    fn signal(self, name: &str, place: Place<'_>) -> Result<Vec<f64>, Failure> {
        if let Some(text) = expression::inside(name) {
            return expression::values(text, self.table, self.scope, place);
        }
        let signal = Signal::resolve(&self.table.info, name).map_err(Failure::Unmeasured)?;
        Ok(signal.values(self.table))
    }

    /// The scale value of a point. A fixed point of a delay is only a number,
    /// so it may lie outside the results.
    fn scale_at(
        self,
        point: &Point,
        what: &str,
        place: Place<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<f64, Failure> {
        match point {
            Point::At(x) => Ok(*x),
            Point::Event(event) => Ok(self.event(event, what, place, diagnostics)?.x),
        }
    }

    fn position(
        self,
        point: &Point,
        place: Place<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Position, Failure> {
        match point {
            Point::At(x) => self.scale.locate(*x).ok_or_else(|| {
                let (low, high) = self.scale.extent().unwrap_or((f64::NAN, f64::NAN));
                let message = format!("{x:e} is outside the results, {low:e} to {high:e}");
                Failure::Unmeasured(message)
            }),
            Point::Event(event) => self.event(event, "the event", place, diagnostics),
        }
    }

    fn event(
        self,
        event: &Event,
        what: &str,
        place: Place<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Position, Failure> {
        let mut difference = self.signal(&event.signal, place)?;
        self.warn_if_real_part(&event.signal, place, diagnostics);
        match &event.level {
            Level::Value(level) => difference.iter_mut().for_each(|value| *value -= level),
            Level::Signal(other) => {
                self.warn_if_real_part(other, place, diagnostics);
                let other = self.signal(other, place)?;
                difference.iter_mut().zip(other).for_each(|(value, other)| *value -= other);
            }
        }
        let window = self.window(&event.range, place, diagnostics)?;
        self.scale.event(&difference, &window, event.occurrence).ok_or_else(|| {
            Failure::Unmeasured(format!("{what} on `{}` does not happen", event.signal))
        })
    }

    /// The limits as one interval.
    fn window(
        self,
        range: &Range,
        place: Place<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<RangeInclusive<f64>, Failure> {
        let mut low = range.from.unwrap_or(f64::NEG_INFINITY);
        let mut high = range.to.unwrap_or(f64::INFINITY);
        if self.table.info.analysis == "dc" {
            // A sweep may fall, and then `from` is naturally the larger one.
            if low > high {
                (low, high) = (high, low);
            }
            if range.delay.is_some() {
                let message = "`td` has no meaning in a DC sweep and is ignored";
                diagnostics.push(Diagnostic::warning(code::NO_EFFECT, message, place.span));
            }
        } else {
            low = low.max(range.delay.unwrap_or(f64::NEG_INFINITY));
        }
        if low > high {
            return Err(place.malformed(format!("the window ends at {high:e}, before its start")));
        }
        Ok(low..=high)
    }

    /// As in ngspice, a complex signal counts with its real part, which is rarely what is
    /// wanted. Says so once for each signal of a statement.
    fn warn_if_real_part(self, name: &str, place: Place<'_>, diagnostics: &mut Vec<Diagnostic>) {
        let Ok(signal) = Signal::resolve(&self.table.info, name) else { return };
        let is_complex =
            (0..self.table.rows()).any(|row| signal.in_table(self.table, row)[1] != 0.0);
        if is_complex {
            let message = format!(
                "`{name}` is complex, and only its real part is measured; `mag({name})` is its \
                 magnitude"
            );
            let warning = Diagnostic::warning(code::REAL_PART, message, place.span);
            if !diagnostics.contains(&warning) {
                diagnostics.push(warning);
            }
        }
    }

    fn warn_if_clipped(self, range: &Range, place: Place<'_>, diagnostics: &mut Vec<Diagnostic>) {
        let Some((low, high)) = self.scale.extent() else { return };
        let slack = ROUNDING * (high - low);
        let inside = low - slack..=high + slack;
        if [range.from, range.to].into_iter().flatten().any(|limit| !inside.contains(&limit)) {
            let message =
                format!("the window is cut to the results, which cover {low:e} to {high:e}");
            diagnostics.push(Diagnostic::warning(code::WINDOW_CLIPPED, message, place.span));
        }
    }
}

fn apply(function: Function, summary: &Summary) -> Result<f64, Failure> {
    let has_length = || {
        if summary.length > 0.0 {
            return Ok(());
        }
        Err(Failure::Unmeasured("the window has no length".into()))
    };
    Ok(match function {
        Function::Average => {
            has_length()?;
            summary.integral / summary.length
        }
        Function::Rms => {
            has_length()?;
            (summary.square_integral / summary.length).sqrt()
        }
        Function::Integral => summary.integral,
        Function::Minimum => summary.minimum.1,
        Function::Maximum => summary.maximum.1,
        Function::PeakToPeak => summary.maximum.1 - summary.minimum.1,
        Function::MinimumAt => summary.minimum.0,
        Function::MaximumAt => summary.maximum.0,
    })
}

#[cfg(test)]
#[path = "evaluate_tests.rs"]
mod tests;
