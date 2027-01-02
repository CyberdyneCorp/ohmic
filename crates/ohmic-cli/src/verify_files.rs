//! The answer to a specification for other programs: JSON, CSV and JUnit.

use std::io::Write;
use std::path::Path;

use ohmic_base::SimResult;
use ohmic_session::verify::{
    Finding, LimitReport, Messages, Point, Report, Requirement, Stop, Tally, Verdict, Verification,
    Yield,
};

use crate::json::Json;
use crate::summary;
use crate::verify_text;

/// What the results are about.
pub(crate) struct About<'a> {
    pub(crate) specification: &'a Path,
    pub(crate) netlist: &'a Path,
    pub(crate) found: &'a Messages,
}

const fn word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => "pass",
        Verdict::Miss => "missed",
        Verdict::Undecided => "undecided",
    }
}

fn status(report: &Report) -> &'static str {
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

impl About<'_> {
    /// The object for a specification that cannot run.
    pub(crate) fn invalid(&self) -> Json {
        let mut members = self.head();
        members.push(("status".to_owned(), "invalid".into()));
        Json::Object(members)
    }

    pub(crate) fn head(&self) -> Vec<(String, Json)> {
        let Messages { diagnostics, sources, .. } = self.found;
        vec![
            ("specification".to_owned(), Json::optional(Some(self.specification.display()))),
            ("netlist".to_owned(), Json::optional(Some(self.netlist.display()))),
            ("diagnostics".to_owned(), summary::diagnostics(diagnostics, sources)),
        ]
    }

    pub(crate) fn json(&self, verification: &Verification, report: &Report) -> Json {
        let limits = verification.requirements().iter().zip(&report.limits);
        let failures = report.failures.iter().map(|failure| {
            Json::object([
                ("condition", (failure.condition + 1).into()),
                ("sample", count(failure.sample)),
                ("reason", failure.reason.as_str().into()),
            ])
        });
        let mut members = self.head();
        let sampling = verification.sampling().filter(|_| report.overall.is_some());
        let rest = Json::object([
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
        ]);
        if let Json::Object(rest) = rest {
            members.extend(rest);
        }
        Json::Object(members)
    }

    /// One test case for each limit, and one for the yield of all together.
    pub(crate) fn junit(
        &self,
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
        let class = escaped(&self.specification.display().to_string());
        writeln!(out, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>")?;
        writeln!(
            out,
            "<testsuite name=\"{suite}\" tests=\"{}\" failures=\"{failed}\" errors=\"0\">",
            cases.len()
        )?;
        for (name, problem) in cases {
            write!(out, "  <testcase classname=\"{class}\" name=\"{}\"", escaped(&name))?;
            match problem {
                Some(text) => writeln!(
                    out,
                    ">\n    <failure message=\"{}\"/>\n  </testcase>",
                    escaped(&text)
                )?,
                None => writeln!(out, "/>")?,
            }
        }
        writeln!(out, "</testsuite>")?;
        Ok(())
    }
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
