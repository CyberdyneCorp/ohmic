//! The answer to a specification for other programs: CSV and JUnit.

use std::io::Write;

use ohmic_base::SimResult;
use ohmic_report::About;
use ohmic_report::verify::{status, word};
use ohmic_session::verify::{Finding, LimitReport, Point, Report, Verdict, Verification};

use crate::verify_text;

/// One test case for each limit, and one for the yield of all together.
pub(crate) fn junit(
    about: &About<'_>,
    out: &mut dyn Write,
    verification: &Verification,
    report: &Report,
) -> SimResult<()> {
    let limits = verification.requirements().iter().zip(&report.limits);
    let mut cases: Vec<(String, Option<String>)> = limits
        .filter_map(|(limit, found)| {
            let required = limit.bounds.describe(&limit.unit);
            let name = format!("line {}: {} {required}", limit.line, limit.measurement);
            Some((name, problem(verification, found, found.verdict?)))
        })
        .collect();
    if let Some(overall) = &report.overall {
        let is_good = report.verdict == Verdict::Pass;
        let shares = [overall.share(), overall.interval.low, overall.interval.high];
        let [yielded, low, high] = shares.map(verify_text::percent);
        let text = format!("{}: {yielded}, from {low} to {high}", status(report));
        cases.push(("yield".to_owned(), (!is_good).then_some(text)));
    }
    let failed = cases.iter().filter(|(_, problem)| problem.is_some()).count();
    let suite = escaped(verification.title());
    let class = escaped(&about.specification.display().to_string());
    writeln!(out, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>")?;
    writeln!(
        out,
        "<testsuite name=\"{suite}\" tests=\"{}\" failures=\"{failed}\" errors=\"0\">",
        cases.len()
    )?;
    for (name, problem) in cases {
        write!(out, "  <testcase classname=\"{class}\" name=\"{}\"", escaped(&name))?;
        match problem {
            Some(text) => {
                writeln!(out, ">\n    <failure message=\"{}\"/>\n  </testcase>", escaped(&text))?
            }
            None => writeln!(out, "/>")?,
        }
    }
    writeln!(out, "</testsuite>")?;
    Ok(())
}

/// Why a limit does not pass.
fn problem(verification: &Verification, found: &LimitReport, verdict: Verdict) -> Option<String> {
    if verdict == Verdict::Pass {
        return None;
    }
    let worst = found.worst().map_or_else(String::new, |worst| {
        let place = verify_text::place(verification, worst.condition, worst.sample);
        match worst.finding {
            Finding::Value { value, margin } => {
                format!(": {value:?} at worst, margin {margin:?}, {place}")
            }
            Finding::Nothing(reason) => format!(": {reason}, {place}"),
        }
    });
    Some(format!("{}{worst}", word(verdict)))
}

/// Text for an attribute. Control characters have no place in XML at all.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// A cell of a CSV file, in quotes where it needs them.
fn cell(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

pub(crate) fn digits(value: Option<f64>) -> String {
    value.map_or_else(String::new, |value| format!("{value:?}"))
}

pub(crate) fn line(out: &mut dyn Write, cells: &[String]) -> SimResult<()> {
    let cells: Vec<String> = cells.iter().map(|text| cell(text)).collect();
    Ok(writeln!(out, "{}", cells.join(","))?)
}

/// The names of all values that conditions change.
pub(crate) fn value_names(verification: &Verification) -> Vec<String> {
    let mut names = Vec::new();
    for (name, _) in verification.conditions().iter().flat_map(|c| c.variation.values()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The number, the corner and the values of a condition.
pub(crate) fn condition_cells(
    verification: &Verification,
    condition: usize,
    names: &[String],
) -> Vec<String> {
    let found = &verification.conditions()[condition];
    let mut cells = vec![(condition + 1).to_string(), found.corner.clone().unwrap_or_default()];
    let values: Vec<_> = found.variation.values().collect();
    cells.extend(
        names.iter().map(|name| {
            digits(values.iter().find(|(own, _)| own == name).map(|(_, value)| *value))
        }),
    );
    cells
}

/// One row for each limit under each condition.
pub(crate) fn csv(
    out: &mut dyn Write,
    verification: &Verification,
    report: &Report,
) -> SimResult<()> {
    let names = value_names(verification);
    let mut heading: Vec<String> =
        ["limit", "line", "unit", "min", "max", "condition", "corner"].map(str::to_owned).to_vec();
    heading.extend(names.iter().cloned());
    let results = [
        "result", "points", "missed", "mean", "std_dev", "cpk", "worst", "margin", "sample",
        "reason",
    ];
    heading.extend(results.map(str::to_owned));
    line(out, &heading)?;
    for (limit, found) in verification.requirements().iter().zip(&report.limits) {
        for (condition, tally) in &found.tallies {
            let mut cells = vec![limit.measurement.clone(), limit.line.to_string()];
            cells.push(limit.unit.clone());
            cells.extend([digits(limit.bounds.least), digits(limit.bounds.most)]);
            cells.extend(condition_cells(verification, *condition, &names));
            let worst = tally.worst.as_ref();
            let finding = worst.map(|worst| &worst.finding);
            let result = match (tally.count, tally.missed) {
                (0, _) => "not run",
                (_, 0) => "pass",
                _ => "missed",
            };
            cells.extend([result.to_owned(), tally.count.to_string(), tally.missed.to_string()]);
            cells.extend(
                [tally.mean(), tally.deviation(), tally.capability(&limit.bounds)].map(digits),
            );
            cells.extend(
                [finding.and_then(Finding::value), finding.and_then(Finding::margin)].map(digits),
            );
            let sample = worst.and_then(|worst| worst.sample);
            cells.push(sample.map_or_else(String::new, |sample| sample.to_string()));
            cells.push(match finding {
                Some(Finding::Nothing(reason)) => reason.clone(),
                _ => String::new(),
            });
            line(out, &cells)?;
        }
    }
    Ok(())
}

/// A row for each simulated point: the condition, and the measurements that have limits.
pub(crate) struct PointColumns {
    values: Vec<String>,
    measurements: Vec<String>,
}

impl PointColumns {
    pub(crate) fn new(verification: &Verification) -> Self {
        let mut measurements: Vec<String> = Vec::new();
        for limit in verification.requirements() {
            if !measurements.iter().any(|name| name.eq_ignore_ascii_case(&limit.measurement)) {
                measurements.push(limit.measurement.clone());
            }
        }
        Self { values: value_names(verification), measurements }
    }

    pub(crate) fn head(&self, out: &mut dyn Write) -> SimResult<()> {
        let mut cells = ["sample", "condition", "corner"].map(str::to_owned).to_vec();
        cells.extend(self.values.iter().cloned());
        // A measurement may have the name of a parameter, or of a column of ours.
        let name = |name: &String| {
            let is_taken = name == "good" || cells.contains(name);
            if is_taken { format!("meas({name})") } else { name.clone() }
        };
        let measurements: Vec<String> = self.measurements.iter().map(name).collect();
        cells.extend(measurements);
        cells.push("good".to_owned());
        line(out, &cells)
    }

    pub(crate) fn row(
        &self,
        out: &mut dyn Write,
        verification: &Verification,
        point: &Point<'_>,
    ) -> SimResult<()> {
        let mut cells = vec![point.sample.map_or_else(String::new, |sample| sample.to_string())];
        cells.extend(condition_cells(verification, point.condition, &self.values));
        let limits = verification.requirements();
        cells.extend(self.measurements.iter().map(|name| {
            let is_own =
                |(at, _): &&(usize, Finding)| limits[*at].measurement.eq_ignore_ascii_case(name);
            digits(point.findings.iter().find(is_own).and_then(|(_, finding)| finding.value()))
        }));
        let is_good = point.findings.iter().all(|(_, finding)| finding.holds());
        cells.push(u8::from(is_good).to_string());
        line(out, &cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_characters_are_kept_apart() {
        assert_eq!(cell("a, \"b\""), "\"a, \"\"b\"\"\"");
        assert_eq!(cell("plain"), "plain");
        assert_eq!(escaped("a<b & \"c\"\n"), "a&lt;b &amp; &quot;c&quot; ");
    }
}
