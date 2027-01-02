//! `ohmic rank`.

use std::fmt::Write as _;
use std::io::Write;

use clap::Args;
use ohmic_base::SimResult;
use ohmic_session::rank::{Effect, Effects, Origin, RankSettings, Ranked, Ranking, Source, State};
use ohmic_session::verify::{Finding, Verification, with_unit};

use crate::commands::counted;
use crate::console::Console;
use crate::failure::Failure;
use crate::json::Json;
use crate::text::bare;
use crate::verify_files::{condition_cells, conditions, digits, line, number, value_names};
use crate::verify_text::{colored, percent, place, table};
use crate::what_if::{Answer, WhatIfArgs, listed, passed, status, watched};

/// Names in a list that is no result.
const NAMED: usize = 12;

#[derive(Debug, Args)]
pub(crate) struct RankArgs {
    #[command(flatten)]
    pub(crate) common: WhatIfArgs,
    /// Rank the parts for every `.meas`, and not only for those with a limit.
    #[arg(long)]
    all: bool,
    /// Show only so many parts for each measurement; 0 shows all. Files have all of them.
    #[arg(long, default_value_t = 10, value_name = "N")]
    top: usize,
}

pub(crate) fn rank(args: &RankArgs, console: &mut Console) -> Result<u8, Failure> {
    let job = args.common.open(|found| found.check_rank(args.all), console)?;
    if job.verification.sampling().is_some() {
        console.note("the ranking leaves `.samples` out; `ohmic verify` tells the yield");
    }
    let ranking = watched(console, |cancel, progress| {
        job.verification.rank(RankSettings {
            jobs: args.common.jobs,
            observer: progress,
            all: args.all,
            ..RankSettings::new(cancel)
        })
    })?;
    for (condition, warning) in &ranking.warnings {
        let place = place(&job.verification, *condition, None);
        console.warning_once(&format!("{place}: "), &warning.to_string());
    }
    let verification = &job.verification;
    let mut rows = Vec::new();
    csv(&mut rows, verification, &ranking)?;
    let answer = Answer {
        text: report(args.top, verification, &ranking),
        json: json(verification, &ranking),
        csv: rows,
        is_good: ranking.is_good(),
        interrupted: ranking.interrupted,
    };
    args.common.close(job, answer, console)
}

/// Half the width of a tolerance: a share of the value, or a number if the value is zero.
fn tolerance(source: &Source) -> String {
    if source.nominal == 0.0 {
        return format!("+-{}", bare(source.reach));
    }
    let share = percent((1e9 * source.reach / source.nominal.abs()).round() / 1e9);
    let mark = if source.origin == Origin::Assumed { " assumed" } else { "" };
    format!("{share}{mark}")
}

/// A change with its sign.
fn change(change: &Result<f64, String>, unit: &str) -> String {
    match change {
        Ok(value) if *value > 0.0 => format!("+{}", with_unit(rounded(*value), unit)),
        Ok(value) => with_unit(rounded(*value), unit),
        Err(_) => "no value".to_owned(),
    }
}

/// A change has fewer digits that mean something than a result.
fn rounded(value: f64) -> f64 {
    format!("{value:.3e}").parse().unwrap_or(value)
}

const fn remark(state: State) -> &'static str {
    match state {
        State::Linear | State::None => "",
        State::Curved => "not linear",
        State::Lost => "lost in the tolerances of the solver",
        State::Missing => "without a result",
    }
}

fn report(top: usize, verification: &Verification, ranking: &Ranking) -> String {
    let title = verification.title().trim();
    let mut out = if title.is_empty() { String::new() } else { format!("{title}\n") };
    for ranked in &ranking.measurements {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&measurement(top, verification, ranking, ranked));
    }
    out.push_str(&notes(ranking));
    out.push_str(&colored(&conclusion(ranking)));
    out
}

/// The parts for one measurement, under the condition where the worst case is worst.
fn measurement(
    top: usize,
    verification: &Verification,
    ranking: &Ranking,
    ranked: &Ranked,
) -> String {
    let Some(worst) = ranked.worst() else { return String::new() };
    let (name, unit) = (&ranked.measurement, ranked.unit.as_str());
    let place = place(verification, worst.condition, None);
    let required = ranked.bounds.describe(unit);
    let required = if required.is_empty() { required } else { format!(", required {required}") };
    let nominal = match &worst.nominal {
        Finding::Value { value, .. } => with_unit(*value, unit),
        Finding::Nothing(reason) => {
            return format!("{name}: no value{required}, {place}: {reason}\n");
        }
    };
    let mut out = format!("{name}: {nominal}{required}, {place}\n");
    let heading = ["part", "tolerance", "at the top", "at the bottom", "share", ""];
    let mut rows = vec![heading.map(str::to_owned).to_vec()];
    // One without any effect says nothing.
    let telling: Vec<_> = worst.effects.iter().filter(|e| e.state != State::None).collect();
    let most = if top == 0 { telling.len() } else { top };
    for effect in telling.iter().take(most) {
        rows.push(row(&ranking.sources[effect.source], effect, unit));
    }
    out.push_str(&table(&rows, &[1, 2, 3, 4]));
    if telling.len() > most {
        let _ = writeln!(out, "  and {} more; --top 0 shows all", telling.len() - most);
    }
    out.push_str(&sums(ranking, ranked, worst));
    out
}

fn row(source: &Source, effect: &Effect, unit: &str) -> Vec<String> {
    let is_sum = effect.counts && matches!(effect.state, State::Linear | State::Curved);
    let share = if is_sum { format!("{:.1} %", 100.0 * effect.share) } else { "-".to_owned() };
    vec![
        source.name.clone(),
        tolerance(source),
        change(&effect.up, unit),
        change(&effect.down, unit),
        share,
        remark(effect.state).to_owned(),
    ]
}

/// What all parts do together.
fn sums(ranking: &Ranking, ranked: &Ranked, place: &Effects) -> String {
    let unit = ranked.unit.as_str();
    let [low, high] = [place.lowest, place.highest].map(|value| with_unit(value, unit));
    let mut out = format!("  worst case {low} to {high}");
    if ranked.requirement.is_some() {
        let margin = place.margin(&ranked.bounds);
        let word = if margin < 0.0 { "beyond the limit by" } else { "margin" };
        let _ = write!(out, ", {word} {}", with_unit(rounded(margin.abs()), unit));
    }
    let _ = writeln!(out, "; spread {} (1 std dev)", with_unit(rounded(place.deviation), unit));
    if place.is_incomplete {
        out.push_str("  The sums lack the parts without a result, so the truth is worse.\n");
    }
    if let Some(source) = ranking.tighten_first(ranked) {
        let _ = writeln!(out, "  Tighten first: {}", source.name);
    }
    out
}

fn notes(ranking: &Ranking) -> String {
    let mut out = String::new();
    let assumed = ranking.sources.iter().filter(|source| source.origin == Origin::Assumed).count();
    if ranking.is_assumed {
        out.push_str(
            "\nNobody gave a tolerance, so 1 % is assumed for every part. `.tolerance` in the \
             specification or functions such as `agauss` in the netlist give one.\n",
        );
    } else if assumed > 0 {
        let parts = counted(assumed, "part");
        let _ = writeln!(
            out,
            "\n{parts} without a tolerance changed by an assumed 1 %, which the sums leave out."
        );
    }
    let has_effect = |source: usize| {
        let places = ranking.measurements.iter().flat_map(|ranked| &ranked.places);
        places
            .flat_map(|place| &place.effects)
            .any(|e| e.source == source && e.state != State::None)
    };
    let silent = ranking.sources.iter().enumerate().filter(|(at, _)| !has_effect(*at));
    let silent: Vec<String> = silent.map(|(_, source)| source.name.clone()).collect();
    if !silent.is_empty() {
        let _ = writeln!(out, "\nWithout any effect: {}", listed(&silent, NAMED));
    }
    if !ranking.unchanged.is_empty() {
        let names = listed(&ranking.unchanged, NAMED);
        let _ = writeln!(out, "\nNot changed, as they have no single value: {names}");
    }
    out
}

fn conclusion(ranking: &Ranking) -> String {
    let simulations = counted(ranking.simulations, "simulation");
    let word = passed(ranking.interrupted);
    let limits = || ranking.measurements.iter().filter(|ranked| ranked.requirement.is_some());
    let all = counted(limits().count(), "limit");
    let missed = limits().filter(|r| !r.places.iter().all(|place| place.nominal.holds())).count();
    let beyond = limits().filter(|r| r.worst().is_some_and(|p| p.margin(&r.bounds) < 0.0)).count();
    if limits().count() == 0 {
        format!("\n{simulations}\n")
    } else if missed > 0 {
        format!("\nMISSED: {missed} of {all} without any change, after {simulations}\n")
    } else if beyond > 0 {
        format!(
            "\n{word} without any change, but the worst case breaks {beyond} of {all}, after \
             {simulations}\n"
        )
    } else {
        format!("\n{word}: {all}, in the worst case too, after {simulations}\n")
    }
}

const fn origin(origin: Origin) -> &'static str {
    match origin {
        Origin::Netlist => "netlist",
        Origin::Specification => "specification",
        Origin::Assumed => "assumed",
    }
}

const fn state(state: State) -> &'static str {
    match state {
        State::Linear => "linear",
        State::Curved => "not linear",
        State::Lost => "lost",
        State::None => "none",
        State::Missing => "no value",
    }
}

fn reason(effect: &Effect) -> Option<&String> {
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

fn json(verification: &Verification, ranking: &Ranking) -> Json {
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
        ("status", status(ranking.is_good(), ranking.interrupted)),
        ("simulations", ranking.simulations.into()),
        ("assumed", Json::Bool(ranking.is_assumed)),
        ("parts", Json::List(ranking.sources.iter().map(part).collect())),
        ("unchanged", Json::List(unchanged.collect())),
        ("measurements", Json::List(ranking.measurements.iter().map(measurement).collect())),
        ("conditions", conditions(verification)),
    ])
}

/// One row for each part under each condition of each measurement.
fn csv(out: &mut dyn Write, verification: &Verification, ranking: &Ranking) -> SimResult<()> {
    let names = value_names(verification);
    let mut heading = ["measurement", "unit", "condition", "corner"].map(str::to_owned).to_vec();
    heading.extend(names.iter().cloned());
    let results = [
        "value",
        "part",
        "origin",
        "tolerance",
        "up",
        "down",
        "state",
        "counted",
        "std_dev",
        "share",
        "reason",
    ];
    heading.extend(results.map(str::to_owned));
    line(out, &heading)?;
    for ranked in &ranking.measurements {
        for place in &ranked.places {
            let mut head = vec![ranked.measurement.clone(), ranked.unit.clone()];
            head.extend(condition_cells(verification, place.condition, &names));
            head.push(digits(place.nominal.value()));
            if let Finding::Nothing(reason) = &place.nominal {
                head.resize(head.len() + results.len() - 2, String::new());
                head.push(reason.clone());
                line(out, &head)?;
                continue;
            }
            for effect in &place.effects {
                let source = &ranking.sources[effect.source];
                let change = |change: &Result<f64, String>| digits(change.as_ref().ok().copied());
                let mut cells = head.clone();
                cells.extend([source.name.clone(), origin(source.origin).to_owned()]);
                cells.extend([digits(Some(source.reach)), change(&effect.up)]);
                cells.extend([change(&effect.down), state(effect.state).to_owned()]);
                cells.push(u8::from(effect.counts).to_string());
                cells.extend([effect.deviation, effect.share].map(|value| digits(Some(value))));
                cells.push(reason(effect).cloned().unwrap_or_default());
                line(out, &cells)?;
            }
        }
    }
    Ok(())
}
