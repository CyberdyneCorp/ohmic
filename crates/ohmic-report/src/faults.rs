//! What `ohmic faults` finds, as JSON.

use ohmic_session::faults::{Consequence, FaultReport, FaultResult, Outcome};
use ohmic_session::verify::{Finding, Verification};

use crate::json::Json;
use crate::verify::{conditions, number};
use crate::what_if;

/// The word for what a fault does.
#[must_use]
pub const fn outcome(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Missed => "missed",
        Outcome::Overloaded => "overload",
        Outcome::Unknown => "not known",
        Outcome::Kept => "pass",
    }
}

fn consequence(verification: &Verification, found: &Consequence) -> [(&'static str, Json); 5] {
    let missed = found.missed.iter().map(|missed| {
        let limit = &verification.requirements()[missed.requirement];
        let reason = match &missed.finding {
            Finding::Nothing(reason) => Some(reason),
            Finding::Value { .. } => None,
        };
        Json::object([
            ("measurement", limit.measurement.as_str().into()),
            ("line", limit.line.into()),
            ("condition", (missed.condition + 1).into()),
            ("value", number(missed.finding.value())),
            ("margin", number(missed.finding.margin())),
            ("reason", Json::optional(reason)),
        ])
    });
    let overloads = found.overloads.iter().map(|over| {
        Json::object([
            ("device", over.device.as_str().into()),
            ("rating", over.rating.as_str().into()),
            ("condition", (over.condition + 1).into()),
            ("use", Json::Number(over.usage)),
            ("allowed", Json::Number(over.allowed)),
        ])
    });
    let unknown = found.unknown.iter().map(|(condition, reason)| {
        Json::object([("condition", (condition + 1).into()), ("reason", reason.as_str().into())])
    });
    [
        ("result", outcome(found.outcome()).into()),
        // Null for a limit without a value, which is worse than any number.
        ("beyond", Json::Number(found.size())),
        ("limits", Json::List(missed.collect())),
        ("ratings", Json::List(overloads.collect())),
        ("not_known", Json::List(unknown.collect())),
    ]
}

/// What `ohmic faults` finds.
#[must_use]
pub fn json(verification: &Verification, report: &FaultReport) -> Json {
    let fault = |FaultResult { fault, consequence: found }: &FaultResult| {
        let mut members = vec![
            ("part".to_owned(), fault.part.as_str().into()),
            ("fault".to_owned(), fault.describe().as_str().into()),
        ];
        let rest = consequence(verification, found);
        members.extend(rest.map(|(name, value)| (name.to_owned(), value)));
        Json::Object(members)
    };
    let unnoticed = report.unnoticed().map(|found| found.fault.to_string().as_str().into());
    let left_out = report.left_out.iter().map(|name| name.as_str().into());
    let without_drift = report.without_drift.iter().map(|name| name.as_str().into());
    let rules = verification.fault_rules();
    Json::object([
        ("title", verification.title().into()),
        ("status", what_if(report.is_good(), report.interrupted)),
        ("simulations", report.simulations.into()),
        ("planned", report.planned.into()),
        ("open", Json::Number(rules.open)),
        ("short", Json::Number(rules.short)),
        ("has_ratings", Json::Bool(report.has_ratings)),
        ("without_fault", Json::object(consequence(verification, &report.nominal))),
        ("faults", Json::List(report.faults.iter().map(fault).collect())),
        ("unnoticed", Json::List(unnoticed.collect())),
        ("left_out", Json::List(left_out.collect())),
        ("without_drift", Json::List(without_drift.collect())),
        ("conditions", conditions(verification)),
    ])
}
