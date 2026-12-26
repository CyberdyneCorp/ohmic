//! Compiles the netlist of a page, with everything it must not do refused.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::{Diagnostic, SimError, SourceId, Span};
use ohmic_device::{AnalysisSpec, UnknownKind};
use ohmic_session::{LoadContext, LoadLimits, Loaded, Session, SourceFile, Variation};
use serde::Deserialize;

use crate::event::{AnalysisInfo, CheckReport, Message, messages};
use crate::files::{NETLIST, PageFiles};

/// Scripts can do more than a page allows.
const SCRIPT_REFUSED: &str = "E1101";
/// The warning about a script that [`SCRIPT_REFUSED`] replaces.
const SCRIPT_SKIPPED: &str = "W0101";
/// The circuit is larger than the page allows.
const TOO_LARGE: &str = "E1102";
/// The files or parameters that came with the netlist make no sense.
const BAD_REQUEST: &str = "E1103";
/// The netlist asks for nothing.
const NO_ANALYSIS: &str = "W1101";

/// A netlist and what comes with it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Request {
    /// The text. As in SPICE, the first line is the title.
    pub netlist: String,
    /// Texts for `.include` and `.lib`, by relative path.
    pub files: BTreeMap<String, String>,
    /// Values for top-level `.param` names.
    pub parameters: BTreeMap<String, f64>,
    /// Run only these, such as `tran`. Empty means all. `op` is always possible.
    pub analyses: Vec<String>,
    /// What the netlist may use up.
    pub limits: Limits,
}

/// What one simulation may use up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Limits {
    /// Elements after subcircuits are expanded.
    pub elements: usize,
    /// Node voltages and branch currents.
    pub unknowns: usize,
    /// Points of the `.step` sweep.
    pub sweep_points: usize,
    /// Points of one `.dc`, `.ac` or similar analysis.
    pub analysis_points: usize,
    /// Numbers in all results together, at 8 bytes each.
    pub values: usize,
}

/// Sizes that a phone can hold too.
impl Default for Limits {
    fn default() -> Self {
        Self {
            elements: 20_000,
            unknowns: 10_000,
            sweep_points: 500,
            analysis_points: 1_000_000,
            values: 16 << 20,
        }
    }
}

/// The outcome of compiling a netlist.
pub(crate) struct Compiled {
    /// Absent when there are errors.
    pub(crate) plan: Option<Plan>,
    pub(crate) sources: Vec<SourceFile>,
    pub(crate) report: CheckReport,
}

/// Everything that will run.
pub(crate) struct Plan {
    pub(crate) session: Session,
    pub(crate) points: Vec<Variation>,
    pub(crate) analyses: Vec<AnalysisSpec>,
}

pub(crate) fn compile(request: &Request) -> Compiled {
    let files = match checked_files(request) {
        Ok(files) => files,
        Err(message) => return refused(&message),
    };
    let Limits { elements, sweep_points, .. } = request.limits;
    let limits = LoadLimits {
        statements: elements.saturating_mul(4),
        includes: 1_000,
        elements,
        instances: elements,
        step_values: sweep_points.saturating_mul(4),
    };
    let context = LoadContext { files: Arc::new(files), limits, ..LoadContext::default() };
    let given = request.parameters.iter();
    let overrides: Vec<(String, f64)> =
        given.map(|(name, value)| (name.trim().to_lowercase(), *value)).collect();
    let (session, loaded) =
        Session::parse_in(PathBuf::from(NETLIST), request.netlist.clone(), &overrides, context);
    let Loaded { mut diagnostics, sources, script, .. } = loaded;
    if let Some((_, span)) = script.first() {
        let refusal =
            Diagnostic::error(SCRIPT_REFUSED, "`.control` scripts do not run in this page", *span);
        let help = "ask for analyses with statements such as `.tran`, or run the script with \
                    `ohmic run`";
        diagnostics.retain(|found| found.code != SCRIPT_SKIPPED);
        diagnostics.push(refusal.with_help(help));
    }
    let mut general = None;
    let plan = session.and_then(|session| {
        diagnostics.extend(session.check_measures());
        plan(session, request).map_err(|message| general = Some(message)).ok()
    });
    let mut diagnostics = messages(&diagnostics, &sources);
    diagnostics.extend(general.as_ref().map(Message::general));
    let plan = plan.filter(|_| !diagnostics.iter().any(Message::is_error));
    let title = sources.first().and_then(|main| main.text.lines().next()).unwrap_or_default();
    let mut report = CheckReport { title: title.to_owned(), diagnostics, ..CheckReport::default() };
    if let Some(plan) = &plan {
        describe(plan, &mut report);
    }
    Compiled { plan, sources, report }
}

fn checked_files(request: &Request) -> Result<PageFiles, String> {
    if let Some((name, _)) = request.parameters.iter().find(|(_, value)| !value.is_finite()) {
        return Err(format!("the parameter `{name}` is not a finite number"));
    }
    PageFiles::new(&request.files)
}

/// A message about something that is not in the netlist.
fn refused(message: &str) -> Compiled {
    let message = Message::general(&general(Diagnostic::error, BAD_REQUEST, message));
    let report = CheckReport { diagnostics: vec![message], ..CheckReport::default() };
    Compiled { plan: None, sources: Vec::new(), report }
}

/// A diagnostic about the whole netlist. Its place has no meaning.
fn general(
    kind: impl Fn(&'static str, String, Span) -> Diagnostic,
    code: &'static str,
    message: impl Into<String>,
) -> Diagnostic {
    kind(code, message.into(), Span::new(SourceId(0), 0, 0))
}

/// Lists what will run, or says why nothing can.
fn plan(session: Session, request: &Request) -> Result<Plan, Diagnostic> {
    if let Some(message) = too_large(&session, &request.limits) {
        return Err(general(Diagnostic::error, TOO_LARGE, message));
    }
    if session.analyses().is_empty() && request.analyses.is_empty() {
        let message = "the netlist asks for no analysis";
        return Err(general(Diagnostic::warning, NO_ANALYSIS, message)
            .with_help("add a statement such as `.op` or `.tran 1u 1m`"));
    }
    let bad = |error: SimError| general(Diagnostic::error, BAD_REQUEST, error.to_string());
    let points = session.step_points().map_err(bad)?;
    let analyses = session.selected(&request.analyses).map_err(bad)?;
    Ok(Plan { session, points, analyses })
}

fn too_large(session: &Session, limits: &Limits) -> Option<String> {
    let unknowns = session.deck().circuit.topology.unknowns.len();
    if unknowns > limits.unknowns {
        let allowed = limits.unknowns;
        return Some(format!(
            "the circuit has {unknowns} unknowns, and this page allows {allowed}"
        ));
    }
    // Counted before the points are made, because each needs memory.
    let steps = session.deck().steps.iter().map(|step| step.values.len());
    let points = steps.fold(1, usize::saturating_mul);
    let allowed = limits.sweep_points;
    (points > allowed)
        .then(|| format!("the sweep has {points} points, and this page allows {allowed}"))
}

fn describe(plan: &Plan, report: &mut CheckReport) {
    let deck = plan.session.deck();
    report.runnable = true;
    report.title.clone_from(&deck.circuit.title);
    report.analyses = plan.analyses.iter().map(|spec| AnalysisInfo { name: spec.name() }).collect();
    report.points = plan.points.len();
    report.requested = deck.saves.iter().map(|save| save.signal.clone()).collect();
    // The first unknown is ground.
    let unknowns = deck.circuit.topology.unknowns.iter().skip(1);
    let signal = |kind, name| match kind {
        UnknownKind::Current => format!("i({name})"),
        UnknownKind::Voltage | UnknownKind::Digital => format!("v({name})"),
    };
    report.signals = unknowns.map(|info| signal(info.kind, &info.name)).collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `docs/library/web-pages.md` lists the defaults for whoever uses the module.
    #[test]
    fn the_documentation_has_the_default_limits() {
        let page = include_str!("../../../docs/library/web-pages.md");
        let written = |name: &str| {
            let row =
                page.lines().find(|line| line.starts_with(&format!("| `{name}` | "))).unwrap();
            row.split(" | ").nth(1).unwrap().replace(',', "").parse::<usize>().unwrap()
        };
        let Limits { elements, unknowns, sweep_points, analysis_points, values } =
            Limits::default();
        for (name, value) in [
            ("elements", elements),
            ("unknowns", unknowns),
            ("sweepPoints", sweep_points),
            ("analysisPoints", analysis_points),
            ("values", values),
        ] {
            assert_eq!(written(name), value, "{name}");
        }
    }
}
