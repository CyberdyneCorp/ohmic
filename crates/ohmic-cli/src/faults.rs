//! `ohmic faults`.

use std::fmt::Write as _;
use std::io::Write;

use clap::Args;
use ohmic_base::SimResult;
use ohmic_session::faults::{
    Consequence, FaultReport, FaultResult, FaultSettings, Missed, Outcome, Overload,
};
use ohmic_session::verify::{Finding, Verification, with_unit};

use crate::commands::counted;
use crate::console::Console;
use crate::failure::Failure;
use crate::json::Json;
use crate::verify_files::{condition_cells, conditions, digits, line, number, value_names};
use crate::verify_text::{colored, place, table};
use crate::what_if::{Answer, WhatIfArgs, listed, passed, status, watched};

/// Names in a list that is no result.
const NAMED: usize = 12;

#[derive(Debug, Args)]
pub(crate) struct FaultsArgs {
    #[command(flatten)]
    pub(crate) common: WhatIfArgs,
}

pub(crate) fn faults(args: &FaultsArgs, console: &mut Console) -> Result<u8, Failure> {
    let job = args.common.open(Verification::check_faults, console)?;
    let verification = &job.verification;
    if verification.sampling().is_some() {
        console.note("the faults leave `.samples` out; `ohmic verify` tells the yield");
    }
    let report = watched(console, |cancel, progress| {
        let settings = FaultSettings::new(cancel);
        let settings = FaultSettings { jobs: args.common.jobs, observer: progress, ..settings };
        verification.faults(settings)
    })?;
    let mut rows = Vec::new();
    csv(&mut rows, verification, &report)?;
    let answer = Answer {
        text: text(verification, &report),
        json: json(verification, &report),
        csv: rows,
        is_good: report.is_good(),
        interrupted: report.interrupted,
    };
    args.common.close(job, answer, console)
}

const fn word(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Missed => "MISSED",
        Outcome::Overloaded => "OVERLOAD",
        Outcome::Unknown => "NOT KNOWN",
        Outcome::Kept => "pass",
    }
}

/// How far something is beyond its limit, as a part of it.
fn size(size: f64) -> String {
    if size.is_infinite() { "-".to_owned() } else { share(100.0 * size) }
}

/// Percents with no more digits than such a comparison is worth.
fn share(percent: f64) -> String {
    let digits = if percent.abs() < 10.0 { 2 } else { 0 };
    format!("{percent:.digits$} %")
}

fn missed_row(verification: &Verification, missed: &Missed) -> [String; 4] {
    let limit = &verification.requirements()[missed.requirement];
    let place = place(verification, missed.condition, None);
    let (value, place) = match &missed.finding {
        Finding::Value { value, .. } => (with_unit(*value, &limit.unit), place),
        Finding::Nothing(reason) => ("no value".to_owned(), format!("{place}: {reason}")),
    };
    let what =
        format!("{} {value}, required {}", limit.measurement, limit.bounds.describe(&limit.unit));
    [word(Outcome::Missed).to_owned(), what, size(missed.size), place]
}

fn overload_row(verification: &Verification, over: &Overload) -> [String; 4] {
    let Overload { device, rating, condition, usage, allowed } = over;
    let what = format!("{device} uses {} of {rating}, allowed {}", share(*usage), share(*allowed));
    let place = place(verification, *condition, None);
    [word(Outcome::Overloaded).to_owned(), what, size(usage / allowed - 1.0), place]
}

/// A row for everything that is wrong. The first one names the fault.
fn rows(verification: &Verification, name: &str, found: &Consequence) -> Vec<Vec<String>> {
    let missed = found.missed.iter().map(|missed| missed_row(verification, missed));
    let overloads = found.overloads.iter().map(|over| overload_row(verification, over));
    let unknown = found.unknown.iter().map(|(condition, reason)| {
        let place = place(verification, *condition, None);
        [word(Outcome::Unknown).to_owned(), reason.clone(), "-".to_owned(), place]
    });
    let lines = missed.chain(overloads).chain(unknown).enumerate();
    lines
        .map(|(at, [word, what, size, place])| {
            let name = if at == 0 { name.to_owned() } else { String::new() };
            vec![word, name, what, size, place]
        })
        .collect()
}

fn text(verification: &Verification, report: &FaultReport) -> String {
    let title = verification.title().trim();
    let mut out = if title.is_empty() { String::new() } else { format!("{title}\n") };
    let heading = ["result", "fault", "what", "beyond", "worst in"];
    let mut lines = vec![heading.map(str::to_owned).to_vec()];
    lines.extend(rows(verification, "(no fault)", &report.nominal));
    for FaultResult { fault, consequence } in &report.faults {
        lines.extend(rows(verification, &fault.to_string(), consequence));
    }
    if lines.len() > 1 {
        out.push_str(&paint(&table(&lines, &[3])));
    }
    let unnoticed = |outcome| {
        let own = report.unnoticed().filter(|found| found.consequence.outcome() == outcome);
        own.map(|found| found.fault.to_string()).collect::<Vec<_>>()
    };
    if report.unnoticed().next().is_some() && !verification.requirements().is_empty() {
        out.push_str("\nFaults that no limit notices:\n");
        for (outcome, what) in
            [(Outcome::Overloaded, "beyond a rating"), (Outcome::Kept, "nothing wrong to be seen")]
        {
            let names = unnoticed(outcome);
            if !names.is_empty() {
                let _ = writeln!(out, "  {what}: {}", names.join(", "));
            }
        }
    }
    out.push_str(&notes(report));
    out.push_str(&colored(&conclusion(report)));
    out
}

/// The first word of each row in its colour.
fn paint(text: &str) -> String {
    if !crate::verify::has_colors() {
        return text.to_owned();
    }
    let text = colored(text);
    let yellow = |word: &str| format!("\x1b[1;33m{word}\x1b[0m");
    text.replace("  OVERLOAD ", &format!("  {} ", yellow("OVERLOAD")))
        .replace("  NOT KNOWN ", &format!("  {} ", yellow("NOT KNOWN")))
}

fn notes(report: &FaultReport) -> String {
    let mut out = String::new();
    if !report.left_out.is_empty() {
        let _ = writeln!(out, "\nWithout faults: {}", listed(&report.left_out, NAMED));
    }
    if !report.without_drift.is_empty() {
        let names = listed(&report.without_drift, NAMED);
        let _ = writeln!(out, "\nWithout drift, as they have no single value: {names}");
    }
    if !report.has_ratings {
        out.push_str(
            "\nNo ratings were compared. With `.ratings`, the netlist has a table of them.\n",
        );
    } else if !report.nominal.unchecked.is_empty() {
        let names = listed(&report.nominal.unchecked, NAMED);
        let _ = writeln!(out, "\nNot checked, without ratings: {names}");
    }
    out
}

fn conclusion(report: &FaultReport) -> String {
    let simulations = counted(report.simulations, "simulation");
    let faults = counted(report.faults.len(), "fault");
    let of = if report.interrupted { format!(" of {}", report.planned) } else { String::new() };
    if report.is_good() {
        let word = passed(report.interrupted);
        return format!("\n{word}: {faults}{of} break nothing, after {simulations}\n");
    }
    let count = |outcome| report.count(outcome);
    let mut out = match report.nominal.outcome() {
        Outcome::Kept => String::new(),
        Outcome::Unknown => "\nMISSED: there is no result without a fault either\n".to_owned(),
        _ => "\nMISSED: the circuit is beyond a limit or a rating without any fault\n".to_owned(),
    };
    let word = if count(Outcome::Kept) == report.faults.len() {
        passed(report.interrupted)
    } else {
        "MISSED"
    };
    let _ = writeln!(
        out,
        "\n{word}: {faults}{of} after {simulations}: {} beyond a limit, {} only beyond a rating, \
         {} not known, {} without a trace",
        count(Outcome::Missed),
        count(Outcome::Overloaded),
        count(Outcome::Unknown),
        count(Outcome::Kept),
    );
    out
}

const fn outcome(outcome: Outcome) -> &'static str {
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

fn json(verification: &Verification, report: &FaultReport) -> Json {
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
        ("status", status(report.is_good(), report.interrupted)),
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

/// One row for everything that a fault does, or one if it does nothing.
fn csv(out: &mut dyn Write, verification: &Verification, report: &FaultReport) -> SimResult<()> {
    let names = value_names(verification);
    let mut heading =
        ["part", "fault", "result", "what", "value", "min", "max", "unit", "beyond", "reason"]
            .map(str::to_owned)
            .to_vec();
    heading.extend(["condition", "corner"].map(str::to_owned));
    heading.extend(names.iter().cloned());
    line(out, &heading)?;
    let nominal = (String::new(), "none".to_owned(), &report.nominal);
    let faults = report.faults.iter().map(|FaultResult { fault, consequence }| {
        (fault.part.clone(), fault.describe(), consequence)
    });
    for (part, fault, found) in std::iter::once(nominal).chain(faults) {
        let mut write = |kind: Outcome, cells: [String; 7], condition: Option<usize>| {
            let mut row = vec![part.clone(), fault.clone(), outcome(kind).to_owned()];
            row.extend(cells);
            row.extend(
                condition.map(|at| condition_cells(verification, at, &names)).unwrap_or_default(),
            );
            row.resize(heading.len(), String::new());
            line(out, &row)
        };
        for missed in &found.missed {
            let limit = &verification.requirements()[missed.requirement];
            let reason = match &missed.finding {
                Finding::Nothing(reason) => reason.clone(),
                Finding::Value { .. } => String::new(),
            };
            let size = missed.size.is_finite().then_some(missed.size);
            let [value, low, high] =
                [missed.finding.value(), limit.bounds.least, limit.bounds.most].map(digits);
            let (name, unit) = (limit.measurement.clone(), limit.unit.clone());
            let cells = [name, value, low, high, unit, digits(size), reason];
            write(Outcome::Missed, cells, Some(missed.condition))?;
        }
        for over in &found.overloads {
            let name = format!("{},{}", over.device, over.rating);
            let [usage, most, size] = [over.usage, over.allowed, over.usage / over.allowed - 1.0]
                .map(|v| digits(Some(v)));
            let none = String::new;
            let cells = [name, usage, none(), most, "%".to_owned(), size, none()];
            write(Outcome::Overloaded, cells, Some(over.condition))?;
        }
        for (condition, reason) in &found.unknown {
            let mut cells = [const { String::new() }; 7];
            cells[6].clone_from(reason);
            write(Outcome::Unknown, cells, Some(*condition))?;
        }
        if found.outcome() == Outcome::Kept {
            write(Outcome::Kept, [const { String::new() }; 7], None)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupted_run_is_no_pass() {
        let report = |interrupted| FaultReport {
            nominal: Consequence::default(),
            faults: Vec::new(),
            left_out: Vec::new(),
            without_drift: Vec::new(),
            has_ratings: false,
            planned: 7,
            simulations: 1,
            interrupted,
        };
        assert!(conclusion(&report(false)).starts_with("\npass: 0 faults break nothing"));
        assert!(conclusion(&report(true)).starts_with("\nUNDECIDED: 0 faults of 7 break nothing"));
    }
}
