//! Reduces outcomes to a few values, for JSON and for the table of a sweep.

use ohmic_base::{Diagnostic, Severity, SimWarning};
use ohmic_session::{
    AnalysisOutcome, Fourier, FourierOutcome, Harmonic, Measurement, PointOutcome, SourceFile,
};

use crate::digest::Digest;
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
fn single_values(tables: &[Digest]) -> Vec<(String, f64)> {
    let mut values = Vec::new();
    for Digest { info, first, .. } in tables.iter().filter(|table| !table.info.has_scale()) {
        let cells = first.chunks_exact(info.values_per_cell());
        for (variable, cell) in info.variables.iter().zip(cells) {
            match *cell {
                [re, im] => values.extend([
                    (format!("re({})", variable.name), re),
                    (format!("im({})", variable.name), im),
                ]),
                [value] => values.push((variable.name.clone(), value)),
                _ => {}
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

/// The total harmonic distortion of each `.four` variable, in percent.
fn distortions(fourier: &[FourierOutcome]) -> Vec<(String, f64)> {
    let value = |four: &FourierOutcome| {
        let same = |other: &&FourierOutcome| other.signal == four.signal;
        // The frequency is only worth reading when it tells two apart.
        let name = if fourier.iter().filter(same).count() > 1 {
            format!("thd({},{})", four.signal, text::bare(four.frequency))
        } else {
            format!("thd({})", four.signal)
        };
        Some((name, four.result.as_ref().ok()?.total_harmonic_distortion()?))
    };
    fourier.iter().filter_map(value).collect()
}

/// The line of a sweep table for one point. `tables` are those of each analysis.
pub(crate) fn row(outcome: &PointOutcome, tables: &[Vec<Digest>]) -> SweepRow {
    let mut labels: Vec<(String, String)> =
        outcome.variation.name.iter().map(|name| ("corner".to_owned(), name.clone())).collect();
    labels.extend(outcome.variation.values().map(|(name, value)| (name, text::bare(value))));
    let values = |(analysis, tables): (&AnalysisOutcome, &Vec<Digest>)| {
        let mut values = single_values(tables);
        values.extend(measured(&analysis.measurements));
        values.extend(distortions(&analysis.fourier));
        values
    };
    SweepRow { labels, values: outcome.analyses.iter().zip(tables).flat_map(values).collect() }
}

fn numbers(pairs: impl IntoIterator<Item = (String, f64)>) -> Json {
    Json::Object(pairs.into_iter().map(|(name, value)| (name, Json::Number(value))).collect())
}

/// One entry of the `points` member. `tables` are those of each analysis.
pub(crate) fn point(outcome: &PointOutcome, tables: &[Vec<Digest>]) -> Json {
    let analyses = outcome.analyses.iter().zip(tables);
    Json::object([
        ("index", (outcome.index + 1).into()),
        ("corner", Json::optional(outcome.variation.name.as_ref())),
        ("parameters", numbers(outcome.variation.values())),
        ("error", Json::optional(outcome.error.as_ref())),
        ("analyses", Json::List(analyses.map(analysis).collect())),
    ])
}

/// What solved the equations of an analysis.
pub(crate) fn device(outcome: &AnalysisOutcome) -> &str {
    outcome.device.as_deref().unwrap_or("CPU")
}

fn analysis((outcome, tables): (&AnalysisOutcome, &Vec<Digest>)) -> Json {
    let table = |table: &Digest| {
        let names = table.info.variables.iter().map(|v| v.name.as_str().into());
        Json::object([
            ("name", table.info.analysis.into()),
            ("rows", table.rows.into()),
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
        ("device", device(outcome).into()),
        ("error", Json::optional(outcome.error.as_ref())),
        ("tables", Json::List(tables.iter().map(table).collect())),
        ("values", numbers(single_values(tables))),
        ("measurements", Json::List(outcome.measurements.iter().map(measurement).collect())),
        ("fourier", Json::List(outcome.fourier.iter().map(fourier).collect())),
    ])
}

fn fourier(outcome: &FourierOutcome) -> Json {
    let result = outcome.result.as_ref();
    let harmonic = |harmonic: &Harmonic| {
        Json::object([
            ("frequency", Json::Number(harmonic.frequency)),
            ("magnitude", Json::Number(harmonic.magnitude)),
            ("phase", Json::Number(harmonic.phase)),
        ])
    };
    let harmonics = result.map_or(&[][..], |found| &found.harmonics);
    let distortion = result.ok().and_then(Fourier::total_harmonic_distortion);
    Json::object([
        ("signal", outcome.signal.as_str().into()),
        ("fundamental", Json::Number(outcome.frequency)),
        ("dc", result.map_or(Json::Null, |found| Json::Number(found.dc))),
        ("thd_percent", distortion.map_or(Json::Null, Json::Number)),
        ("harmonics", Json::List(harmonics.iter().map(harmonic).collect())),
        ("error", Json::optional(result.err())),
    ])
}

/// One entry of the `warnings` member, with the first analysis that gave the
/// warning. `point` counts from 0, and the entry from 1 like the messages.
pub(crate) fn warning(point: usize, analysis: &str, warning: &SimWarning) -> Json {
    let severity = if warning.is_failure() { "error" } else { "warning" };
    Json::object([
        ("message", Json::optional(Some(warning))),
        ("severity", severity.into()),
        ("point", (point + 1).into()),
        ("analysis", analysis.into()),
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
