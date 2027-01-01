//! The answer to a specification as text for people.

use std::fmt::Write as _;

use ohmic_session::verify::{
    Finding, LimitReport, Report, Requirement, Sampling, Stop, Tally, Verdict, Verification, Yield,
    with_unit,
};

use crate::commands::counted;
use crate::text::bare;
use crate::verify::has_colors;

/// `condition 3 (slow: vdd=4.5)`, with the number of the sample before it if there is one.
pub(crate) fn place(verification: &Verification, condition: usize, sample: Option<u64>) -> String {
    let sample = sample.map_or_else(String::new, |sample| format!("sample {sample}, "));
    format!("{sample}condition {}", described(verification, condition))
}

/// `3 (slow: vdd=4.5)`.
fn described(verification: &Verification, condition: usize) -> String {
    let variation = &verification.conditions()[condition].variation;
    let number = condition + 1;
    if variation.is_nominal() {
        return format!("{number} (as in the netlist)");
    }
    // Numbers as the specification has them.
    let values: Vec<String> =
        variation.values().map(|(name, value)| format!("{name}={}", bare(value))).collect();
    let name = variation.name.as_deref().unwrap_or_default();
    let separator = if name.is_empty() || values.is_empty() { "" } else { ": " };
    format!("{number} ({name}{separator}{})", values.join(", "))
}

const fn word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => "pass",
        Verdict::Miss => "MISSED",
        Verdict::Undecided => "UNDECIDED",
    }
}

/// A share with as many digits as tell high yields apart. Only all shows as 100 %, and only
/// none as 0 %.
pub(crate) fn percent(share: f64) -> String {
    let show = |digits: usize| format!("{:.digits$}", 100.0 * share);
    let is_rounded = |text: &String| {
        (share < 1.0 && text.starts_with("100")) || (share > 0.0 && text.parse() == Ok(0.0))
    };
    let text = (3..15).map(show).find(|text| !is_rounded(text)).unwrap_or_else(|| show(3));
    format!("{} %", text.trim_end_matches('0').trim_end_matches('.'))
}

/// Rows with a heading, every column to the left or, if its place is in `right`, to the right.
pub(crate) fn table(rows: &[Vec<String>], right: &[usize]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let length = |cell: &String| cell.chars().count();
    let width =
        |column| rows.iter().filter_map(|row| row.get(column)).map(length).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns).map(width).collect();
    let mut out = String::new();
    for row in rows {
        let mut line = String::new();
        for (column, (cell, width)) in row.iter().zip(&widths).enumerate() {
            // Writing to a string cannot fail.
            let _ = if right.contains(&column) {
                write!(line, "  {cell:>width$}")
            } else {
                write!(line, "  {cell:<width$}")
            };
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// Everything that `ohmic verify` prints.
///
/// `again` is the specification, with the options that its results depend on, as in a command.
pub(crate) fn report(again: &str, verification: &Verification, report: &Report) -> String {
    let title = verification.title().trim();
    let mut out = String::new();
    if !title.is_empty() {
        let _ = writeln!(out, "{title}");
    }
    out.push_str(&limits(verification, report));
    if let Some(overall) = &report.overall
        && let Some(sampling) = verification.sampling()
    {
        out.push_str(&spread(verification, report, sampling));
        out.push_str(&yield_text(overall, sampling));
    }
    out.push_str(&failures(verification, report));
    let (missed, tested) = missed(report);
    out.push_str(&colored(&conclusion(report, missed, tested)));
    if report.verdict == Verdict::Miss {
        out.push_str(&advice(again, report));
    }
    out
}

/// The table of all limits that were looked at.
pub(crate) fn limits(verification: &Verification, report: &Report) -> String {
    let headings = ["result", "limit", "required", "worst", "margin", "where"];
    let mut rows = vec![headings.map(str::to_owned).to_vec()];
    for (limit, found) in verification.requirements().iter().zip(&report.limits) {
        if let Some(verdict) = found.verdict {
            rows.push(limit_row(verification, limit, found, verdict));
        }
    }
    colored(&table(&rows, &[3, 4]))
}

/// How many limits are missed, and how many were looked at.
pub(crate) fn missed(report: &Report) -> (usize, usize) {
    let verdicts = report.limits.iter().filter_map(|limit| limit.verdict);
    let missed = verdicts.clone().filter(|verdict| *verdict == Verdict::Miss).count();
    (missed, verdicts.count())
}

fn limit_row(
    verification: &Verification,
    limit: &Requirement,
    found: &LimitReport,
    verdict: Verdict,
) -> Vec<String> {
    let mut row = vec![word(verdict).to_owned(), limit.measurement.clone()];
    row.push(limit.bounds.describe(&limit.unit));
    let Some(worst) = found.worst() else { return row };
    let place = place(verification, worst.condition, worst.sample);
    match worst.finding {
        Finding::Value { value, margin } => {
            row.extend([with_unit(value, &limit.unit), with_unit(margin, &limit.unit), place]);
        }
        Finding::Nothing(reason) => {
            row.extend(["no value".to_owned(), "-".to_owned(), format!("{place}: {reason}")]);
        }
    }
    row
}

/// The tally that says most about a limit: that with the smallest Cpk, or else with the most
/// failures.
fn telling<'a>(limit: &Requirement, found: &'a LimitReport) -> Option<&'a (usize, Tally)> {
    let key = |tally: &Tally| {
        let capability = tally.capability(&limit.bounds).unwrap_or(f64::INFINITY);
        (capability, std::cmp::Reverse(tally.missed))
    };
    found.tallies.iter().min_by(|(_, a), (_, b)| {
        let (a, b) = (key(a), key(b));
        a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))
    })
}

/// Yield, mean, deviation and Cpk of each limit.
fn spread(verification: &Verification, report: &Report, sampling: &Sampling) -> String {
    let confidence = percent(sampling.confidence);
    let heading = [
        "limit",
        "required",
        "yield",
        &format!("{confidence} interval"),
        "mean",
        "std dev",
        "Cpk",
        "where Cpk is lowest",
    ];
    let mut rows = vec![heading.map(str::to_owned).to_vec()];
    let mut left_out = 0;
    for (limit, found) in verification.requirements().iter().zip(&report.limits) {
        let Some(share) = &found.share else { continue };
        let mut row = vec![limit.measurement.clone(), limit.bounds.describe(&limit.unit)];
        row.extend([percent(share.share()), interval(share)]);
        if let Some((condition, tally)) = telling(limit, found) {
            let dash = || "-".to_owned();
            let show = |value: Option<f64>| value.map_or_else(dash, |v| with_unit(v, &limit.unit));
            row.extend([show(tally.mean()), show(tally.deviation())]);
            let capability = tally.capability(&limit.bounds);
            row.push(capability.map_or_else(dash, |value| format!("{value:.2}")));
            row.push(place(verification, *condition, None));
            left_out += tally.count - tally.measured;
        }
        rows.push(row);
    }
    let mut out = format!("\nSpread of the samples\n{}", table(&rows, &[2, 4, 5, 6]));
    let mut tallies = report.limits.iter().flat_map(|limit| &limit.tallies);
    if tallies.all(|(_, tally)| tally.count > 1 && tally.deviation() == Some(0.0)) {
        out.push_str(
            "  Every sample gave the same values. Does the netlist use functions such as agauss?\n",
        );
    }
    if left_out > 0 {
        out.push_str(
            "  Samples without a value count as failed. They are not in mean, std dev and Cpk.\n",
        );
    }
    out.push_str("  Cpk says how far the nearest limit is, in units of 3 std dev. It tells the yield only for a normal distribution.\n");
    out
}

fn interval(share: &Yield) -> String {
    format!("{} to {}", percent(share.interval.low), percent(share.interval.high))
}

fn yield_text(overall: &Yield, sampling: &Sampling) -> String {
    let Yield { good, total, stop, .. } = overall;
    let mut out = format!(
        "\nYield: {} ({good} of {total} samples keep every limit under every condition), {} with {} confidence\n",
        percent(overall.share()),
        interval(overall),
        percent(sampling.confidence)
    );
    if let Some(required) = sampling.required {
        let _ = writeln!(out, "Required yield: {}", percent(required));
    }
    let looks = sampling.looks().len();
    if let Some(stop) = stop {
        let reason = match stop {
            Stop::Narrow => "the interval is narrow enough",
            Stop::Missed => "the yield is clearly too low",
            Stop::Reached => "the yield is clearly high enough",
        };
        let _ =
            writeln!(out, "Stopped after {total} of {} samples, because {reason}.", sampling.count);
    }
    if looks > 1 {
        let _ = writeln!(
            out,
            "The intervals are wider than usual, as they allow for {looks} looks at the results. \
             A stop biases the yield itself slightly."
        );
    }
    out
}

pub(crate) fn failures(verification: &Verification, report: &Report) -> String {
    if report.failed == 0 {
        return String::new();
    }
    let mut out = format!(
        "\n{} of {} gave no results, and {} as failed:\n",
        report.failed,
        counted(report.points, "point"),
        if report.failed == 1 { "counts" } else { "count" }
    );
    for failure in &report.failures {
        let place = place(verification, failure.condition, failure.sample);
        let _ = writeln!(out, "  {place}: {}", failure.reason);
    }
    let rest = report.failed - report.failures.len();
    if rest > 0 {
        let _ = writeln!(out, "  and {rest} more");
    }
    out
}

fn conclusion(report: &Report, missed: usize, tested: usize) -> String {
    let points = counted(report.points, "simulated point");
    let limits = counted(tested, "limit");
    match report.verdict {
        Verdict::Pass if report.overall.is_some_and(|overall| overall.good < overall.total) => {
            format!("\npass: the yield is high enough, with {limits} and {points}\n")
        }
        Verdict::Pass => format!("\npass: {limits} at {points}\n"),
        Verdict::Undecided if report.interrupted => {
            format!("\nUNDECIDED: the run was interrupted after {points}\n")
        }
        Verdict::Undecided => {
            "\nUNDECIDED: the interval contains the required yield; take more samples\n".to_owned()
        }
        // Each limit alone can be good enough, and all together not.
        Verdict::Miss if missed == 0 => format!("\nMISSED: the yield of all {limits} together\n"),
        Verdict::Miss => format!("\nMISSED: {missed} of {limits} at {points}\n"),
    }
}

/// How to look at the worst point of the first missed limit.
fn advice(again: &str, report: &Report) -> String {
    let missed = report.limits.iter().filter(|limit| limit.verdict == Some(Verdict::Miss));
    let Some(worst) = missed.filter_map(LimitReport::worst).next() else { return String::new() };
    let sample = worst.sample.map_or_else(String::new, |sample| format!(" --sample {sample}"));
    let number = worst.condition + 1;
    format!(
        "To look at the worst point: ohmic verify {again} --condition {number}{sample} --waveforms worst.raw\n"
    )
}

/// The words that matter in green, red and yellow, on a terminal.
pub(crate) fn colored(text: &str) -> String {
    if !has_colors() {
        return text.to_owned();
    }
    let paint = |line: &str| {
        let start = line.trim_start();
        let words = [("pass", 32), ("MISSED", 31), ("UNDECIDED", 33)];
        let found = words.into_iter().find(|(word, _)| start.starts_with(word));
        found.map_or_else(
            || line.to_owned(),
            |(word, color)| line.replacen(word, &format!("\x1b[1;{color}m{word}\x1b[0m"), 1),
        )
    };
    text.split('\n').map(paint).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_keep_the_digits_of_high_yields() {
        let shown = [1.0, 0.999_87, 0.95, 0.5, 0.0].map(percent);
        assert_eq!(shown, ["100 %", "99.987 %", "95 %", "50 %", "0 %"]);
        // One failure among many is not none.
        assert_eq!([0.999_999_6, 2e-7].map(percent), ["99.99996 %", "0.00002 %"]);
    }

    #[test]
    fn columns_line_up_on_their_side() {
        let rows = [["a", "10", "x"], ["bcd", "5", "y"]].map(|row| row.map(str::to_owned).to_vec());
        assert_eq!(table(&rows, &[1]), "  a    10  x\n  bcd   5  y\n");
    }
}
