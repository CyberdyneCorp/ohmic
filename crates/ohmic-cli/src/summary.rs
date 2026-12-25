//! Reduces outcomes to a few values, for JSON and for the table of a sweep.

use ohmic_base::{Diagnostic, Severity};
use ohmic_session::{AnalysisOutcome, Measurement, PointOutcome, SourceFile};

use crate::failure::{INTERRUPTED, INVALID, SUCCESS};
use crate::json::Json;
use crate::text::{self, SweepRow};

/// The word for an exit code in the `status` member.
pub(crate) const fn status(code: u8) -> &'static str {
    match code {
        SUCCESS => "ok",
        INVALID => "invalid",
        INTERRUPTED => "interrupted",
        _ => "failed",
    }
}

/// Values of the tables that hold a single point, such as `.op`. A complex
/// value gives two: `re(name)` and `im(name)`.
fn single_values(analysis: &AnalysisOutcome) -> Vec<(String, f64)> {
    let tables = analysis.tables.iter().filter(|table| !table.info.has_scale());
    let mut values = Vec::new();
    for table in tables {
        for (variable, column) in table.info.variables.iter().zip(&table.columns) {
            match column[..] {
                [re, im, ..] if table.info.complex => values.extend([
                    (format!("re({})", variable.name), re),
                    (format!("im({})", variable.name), im),
                ]),
                [value, ..] => values.push((variable.name.clone(), value)),
                [] => {}
            }
        }
    }
    values
}

/// Measurements that have a value.
pub(crate) fn measured(measurements: &[Measurement]) -> Vec<(String, f64)> {
    let value = |m: &Measurement| Some((m.name.clone(), *m.value.as_ref().ok()?));
    measurements.iter().filter_map(value).collect()
}

/// The line of a sweep table for one point.
pub(crate) fn row(outcome: &PointOutcome) -> SweepRow {
    let mut labels: Vec<(String, String)> =
        outcome.variation.name.iter().map(|name| ("corner".to_owned(), name.clone())).collect();
    let parameters = outcome.variation.parameters.iter();
    labels.extend(parameters.map(|(name, value)| (name.clone(), text::bare(*value))));
    let values = |analysis: &AnalysisOutcome| {
        let mut values = single_values(analysis);
        values.extend(measured(&analysis.measurements));
        values
    };
    SweepRow { labels, values: outcome.analyses.iter().flat_map(values).collect() }
}

fn numbers(pairs: impl IntoIterator<Item = (String, f64)>) -> Json {
    Json::Object(pairs.into_iter().map(|(name, value)| (name, Json::Number(value))).collect())
}

/// One entry of the `points` member.
pub(crate) fn point(outcome: &PointOutcome) -> Json {
    Json::object([
        ("index", (outcome.index + 1).into()),
        ("corner", Json::optional(outcome.variation.name.as_ref())),
        ("parameters", numbers(outcome.variation.parameters.iter().cloned())),
        ("error", Json::optional(outcome.error.as_ref())),
        ("analyses", Json::List(outcome.analyses.iter().map(analysis).collect())),
    ])
}

fn analysis(outcome: &AnalysisOutcome) -> Json {
    let table = |table: &ohmic_results::Table| {
        let names = table.info.variables.iter().map(|v| v.name.as_str().into());
        Json::object([
            ("name", table.info.analysis.into()),
            ("rows", table.rows().into()),
            ("complete", Json::Bool(table.complete)),
            ("variables", Json::List(names.collect())),
        ])
    };
    let measurement = |measurement: &Measurement| {
        let value = measurement.value.as_ref();
        Json::object([
            ("name", measurement.name.as_str().into()),
            ("value", value.map_or(Json::Null, |value| Json::Number(*value))),
            ("error", Json::optional(value.err())),
        ])
    };
    Json::object([
        ("name", outcome.spec.name().into()),
        ("error", Json::optional(outcome.error.as_ref())),
        ("tables", Json::List(outcome.tables.iter().map(table).collect())),
        ("values", numbers(single_values(outcome))),
        ("measurements", Json::List(outcome.measurements.iter().map(measurement).collect())),
    ])
}

/// The `diagnostics` member.
pub(crate) fn diagnostics(diagnostics: &[Diagnostic], sources: &[SourceFile]) -> Json {
    let entry = |diagnostic: &Diagnostic| {
        let source = sources.get(diagnostic.span.source.0 as usize);
        let place = source.map(|source| diagnostic.span.line_column(&source.text));
        let number = |n: Option<usize>| n.map_or(Json::Null, Json::from);
        let severity = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        Json::object([
            ("severity", severity.into()),
            ("code", diagnostic.code.into()),
            ("message", diagnostic.message.as_str().into()),
            ("file", Json::optional(source.map(|source| source.path.display()))),
            ("line", number(place.map(|(line, _)| line))),
            ("column", number(place.map(|(_, column)| column))),
            ("help", Json::optional(diagnostic.help.as_ref())),
        ])
    };
    Json::List(diagnostics.iter().map(entry).collect())
}
