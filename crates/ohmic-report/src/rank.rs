//! What `ohmic rank` finds, as JSON.

use ohmic_session::rank::{Effect, Effects, Origin, Ranked, Ranking, Source, State};
use ohmic_session::verify::{Finding, Verification};

use crate::json::Json;
use crate::verify::{conditions, number};
use crate::what_if;

/// Where a tolerance comes from.
#[must_use]
pub const fn origin(origin: Origin) -> &'static str {
    match origin {
        Origin::Netlist => "netlist",
        Origin::Specification => "specification",
        Origin::Assumed => "assumed",
    }
}

/// What an effect is like.
#[must_use]
pub const fn state(state: State) -> &'static str {
    match state {
        State::Linear => "linear",
        State::Curved => "not linear",
        State::Lost => "lost",
        State::None => "none",
        State::Missing => "no value",
    }
}

/// Why an effect is not known.
#[must_use]
pub fn reason(effect: &Effect) -> Option<&String> {
    [&effect.up, &effect.down].into_iter().find_map(|change| change.as_ref().err())
}

fn effect_json(ranking: &Ranking, effect: &Effect) -> Json {
    let change = |change: &Result<f64, String>| number(change.as_ref().ok().copied());
    Json::object([
        ("part", ranking.sources[effect.source].name.as_str().into()),
        ("up", change(&effect.up)),
        ("down", change(&effect.down)),
        ("state", state(effect.state).into()),
        ("counted", Json::Bool(effect.counts)),
        ("std_dev", Json::Number(effect.deviation)),
        ("share", Json::Number(effect.share)),
        ("reason", Json::optional(reason(effect))),
    ])
}

/// What `ohmic rank` finds.
#[must_use]
pub fn json(verification: &Verification, ranking: &Ranking) -> Json {
    let part = |source: &Source| {
        Json::object([
            ("name", source.name.as_str().into()),
            ("value", Json::Number(source.nominal)),
            ("tolerance", Json::Number(source.reach)),
            ("std_dev", Json::Number(source.reach * source.deviation)),
            ("origin", origin(source.origin).into()),
        ])
    };
    let place = |ranked: &Ranked, place: &Effects| {
        let margin = ranked.requirement.map(|_| place.margin(&ranked.bounds));
        let reason = match &place.nominal {
            Finding::Nothing(reason) => Some(reason),
            Finding::Value { .. } => None,
        };
        let effects = place.effects.iter().map(|effect| effect_json(ranking, effect));
        Json::object([
            ("condition", (place.condition + 1).into()),
            ("value", number(place.nominal.value())),
            ("reason", Json::optional(reason)),
            ("lowest", Json::Number(place.lowest)),
            ("highest", Json::Number(place.highest)),
            ("margin", number(margin)),
            ("std_dev", Json::Number(place.deviation)),
            ("error", Json::Number(place.floor)),
            ("incomplete", Json::Bool(place.is_incomplete)),
            ("parts", Json::List(effects.collect())),
        ])
    };
    let measurement = |ranked: &Ranked| {
        let line = ranked.requirement.map(|at| verification.requirements()[at].line);
        let first = ranking.tighten_first(ranked).map(|source| &source.name);
        Json::object([
            ("measurement", ranked.measurement.as_str().into()),
            ("line", line.map_or(Json::Null, Json::from)),
            ("min", number(ranked.bounds.least)),
            ("max", number(ranked.bounds.most)),
            ("unit", ranked.unit.as_str().into()),
            ("tighten_first", Json::optional(first)),
            ("conditions", Json::List(ranked.places.iter().map(|p| place(ranked, p)).collect())),
        ])
    };
    let unchanged = ranking.unchanged.iter().map(|name| name.as_str().into());
    Json::object([
        ("title", verification.title().into()),
        ("status", what_if(ranking.is_good(), ranking.interrupted)),
        ("simulations", ranking.simulations.into()),
        ("assumed", Json::Bool(ranking.is_assumed)),
        ("parts", Json::List(ranking.sources.iter().map(part).collect())),
        ("unchanged", Json::List(unchanged.collect())),
        ("measurements", Json::List(ranking.measurements.iter().map(measurement).collect())),
        ("conditions", conditions(verification)),
    ])
}
