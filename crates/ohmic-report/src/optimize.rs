//! What `ohmic optimize` finds, as JSON.

use ohmic_session::optimize::{Ending, Optimum, Scale, Variable};
use ohmic_session::verify::Verification;

use crate::json::Json;
use crate::verify;

/// How a value moves between its bounds: `linear`, `log`, or a series such as `E24`.
#[must_use]
pub fn scale(variable: &Variable) -> String {
    match &variable.scale {
        Scale::Linear => "linear".to_owned(),
        Scale::Log => "log".to_owned(),
        Scale::Series(series) => format!("E{}", series.per_decade),
    }
}

/// The members of `ohmic verify` for these values, and what the search did.
#[must_use]
pub fn json(verification: &Verification, optimum: &Optimum) -> Json {
    let variables =
        verification.variables().iter().zip(&optimum.values).map(|(variable, value)| {
            Json::object([
                ("name", variable.name.as_str().into()),
                ("value", Json::Number(*value)),
                ("min", Json::Number(variable.low)),
                ("max", Json::Number(variable.high)),
                ("scale", scale(variable).as_str().into()),
            ])
        });
    let objective = verification.objective().map_or(Json::Null, |objective| {
        let (condition, value) = optimum.objective.unzip();
        Json::object([
            ("measurement", objective.measurement.as_str().into()),
            ("goal", if objective.is_largest { "maximize" } else { "minimize" }.into()),
            ("unit", objective.unit.as_str().into()),
            ("value", value.map_or(Json::Null, Json::Number)),
            ("condition", condition.map_or(Json::Null, |at| (at + 1).into())),
        ])
    });
    let search = Json::object([
        ("variables", Json::List(variables.collect())),
        ("objective", objective),
        ("ending", ending(optimum.ending).into()),
        ("tried", optimum.tried.into()),
        ("simulations", optimum.simulations.into()),
    ]);
    match (verify::json(verification, &optimum.report), search) {
        (Json::Object(mut members), Json::Object(search)) => {
            members.extend(search);
            Json::Object(members)
        }
        (report, _) => report,
    }
}

/// The word for why a search ended.
#[must_use]
pub const fn ending(ending: Ending) -> &'static str {
    match ending {
        Ending::Met => "met",
        Ending::Settled => "settled",
        Ending::Exhausted => "exhausted",
        Ending::Limit => "limit",
        Ending::Interrupted => "interrupted",
    }
}
