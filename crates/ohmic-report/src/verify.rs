//! What `ohmic verify` finds, as JSON.

use ohmic_session::verify::{
    Finding, LimitReport, Report, Requirement, Stop, Tally, Verdict, Verification, Yield,
};

use crate::json::Json;

/// The results of `ohmic verify`.
#[must_use]
pub fn json(verification: &Verification, report: &Report) -> Json {
    let limits = verification.requirements().iter().zip(&report.limits);
    let failures = report.failures.iter().map(|failure| {
        Json::object([
            ("condition", (failure.condition + 1).into()),
            ("sample", count(failure.sample)),
            ("reason", failure.reason.as_str().into()),
        ])
    });
    let sampling = verification.sampling().filter(|_| report.overall.is_some());
    Json::object([
        ("title", verification.title().into()),
        ("status", status(report).into()),
        ("points", report.points.into()),
        ("failed_points", report.failed.into()),
        ("yield", report.overall.as_ref().map_or(Json::Null, share)),
        ("confidence", number(sampling.map(|sampling| sampling.confidence))),
        ("required_yield", number(sampling.and_then(|sampling| sampling.required))),
        ("looks", sampling.map_or(Json::Null, |sampling| sampling.looks().len().into())),
        ("limits", Json::List(limits.map(|(limit, found)| limit_json(limit, found)).collect())),
        ("conditions", conditions(verification)),
        ("failures", Json::List(failures.collect())),
    ])
}

/// The word for a verdict.
#[must_use]
pub const fn word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => "pass",
        Verdict::Miss => "missed",
        Verdict::Undecided => "undecided",
    }
}

/// What a run gave in one word.
#[must_use]
pub fn status(report: &Report) -> &'static str {
    if report.interrupted { "interrupted" } else { word(report.verdict) }
}

pub(crate) fn number(value: Option<f64>) -> Json {
    value.map_or(Json::Null, Json::Number)
}

fn count(value: Option<u64>) -> Json {
    value.map_or(Json::Null, |value| Json::Number(value as f64))
}

/// What the numbers of the conditions mean.
pub(crate) fn conditions(verification: &Verification) -> Json {
    let conditions = verification.conditions().iter().enumerate().map(|(at, condition)| {
        let values = condition.variation.values();
        Json::object([
            ("number", (at + 1).into()),
            ("corner", Json::optional(condition.corner.as_ref())),
            ("values", Json::Object(values.map(|(n, v)| (n, Json::Number(v))).collect())),
        ])
    });
    Json::List(conditions.collect())
}

fn share(found: &Yield) -> Json {
    let stop = found.stop.map(|stop| match stop {
        Stop::Narrow => "narrow",
        Stop::Missed => "missed",
        Stop::Reached => "reached",
    });
    Json::object([
        ("good", found.good.into()),
        ("samples", found.total.into()),
        ("share", Json::Number(found.share())),
        ("low", Json::Number(found.interval.low)),
        ("high", Json::Number(found.interval.high)),
        ("stopped", Json::optional(stop)),
    ])
}

fn worst(finding: Option<&Finding>, sample: Option<u64>) -> Vec<(String, Json)> {
    let reason = match finding {
        Some(Finding::Nothing(reason)) => Some(reason),
        _ => None,
    };
    vec![
        ("sample".to_owned(), count(sample)),
        ("value".to_owned(), number(finding.and_then(Finding::value))),
        ("margin".to_owned(), number(finding.and_then(Finding::margin))),
        ("reason".to_owned(), Json::optional(reason)),
    ]
}

fn limit_json(limit: &Requirement, found: &LimitReport) -> Json {
    let tally = |(condition, tally): &(usize, Tally)| {
        let least = tally.worst.as_ref();
        Json::object([
            ("condition", (condition + 1).into()),
            ("points", tally.count.into()),
            ("missed", tally.missed.into()),
            ("measured", tally.measured.into()),
            ("mean", number(tally.mean())),
            ("std_dev", number(tally.deviation())),
            ("cpk", number(tally.capability(&limit.bounds))),
            ("worst", Json::Object(worst(least.map(|w| &w.finding), least.and_then(|w| w.sample)))),
        ])
    };
    let least = found.worst().map_or(Json::Null, |least| {
        let mut members = vec![("condition".to_owned(), (least.condition + 1).into())];
        members.extend(worst(Some(&least.finding), least.sample));
        Json::Object(members)
    });
    Json::object([
        ("measurement", limit.measurement.as_str().into()),
        ("line", limit.line.into()),
        ("min", number(limit.bounds.least)),
        ("max", number(limit.bounds.most)),
        ("target", number(limit.bounds.target)),
        ("unit", limit.unit.as_str().into()),
        ("status", Json::optional(found.verdict.map(word))),
        ("yield", found.share.as_ref().map_or(Json::Null, share)),
        ("worst", least),
        ("conditions", Json::List(found.tallies.iter().map(tally).collect())),
    ])
}
