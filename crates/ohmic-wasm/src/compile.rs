//! Compiles the netlist of a page, with everything it must not do refused.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::{Diagnostic, SimError, SourceId, Span};
use ohmic_device::{PROBE, UnknownKind};
use ohmic_session::{
    LoadContext, LoadLimits, Loaded, ModelLimits, ModuleLimits, PlacedAnalysis, Session,
    SourceFile, Variation,
};
use serde::Deserialize;

use crate::event::{AnalysisInfo, CheckReport, Message, messages};
use crate::files::{NETLIST, PageFiles};

/// Values that a Verilog-A model may calculate. Real models take a fraction of this.
const MODEL_VALUES: usize = 1_000_000;
/// All modules of digital Verilog together, and their work at one point of time. A small
/// processor with 64 KiB of memory needs a hundredth of the bits and a thousandth of the parts.
const MODULES: ModuleLimits = ModuleLimits { bits: 1 << 26, parts: 500_000, work: 20_000_000 };
/// Numbers in the tables of all elements, about 100 MB. A long waveform has some 10,000.
const TABLE_VALUES: usize = 4_000_000;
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
    /// Whether to report the current into every terminal at the first point of
    /// the sweep, for `op` and `tran`.
    pub currents: bool,
}

impl Request {
    /// The names of the members in JavaScript.
    pub const MEMBERS: &'static [&'static str] =
        &["netlist", "files", "parameters", "analyses", "limits", "currents"];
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

impl Limits {
    /// The names of the members in JavaScript.
    pub const MEMBERS: &'static [&'static str] =
        &["elements", "unknowns", "sweepPoints", "analysisPoints", "values"];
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
    /// The names of what runs. An `.alter` block can add to them.
    pub(crate) analyses: Vec<&'static str>,
    /// For the netlist and after each `.alter`, where each of `analyses` is.
    pub(crate) places: Vec<Vec<Slot>>,
}

/// Whether an analysis is in a netlist, and its place there. One that the
/// netlist does not ask for, but the page does, has no place.
pub(crate) type Slot = Option<Option<usize>>;

/// A netlist that was read, with everything that is wrong with it.
pub(crate) struct Read {
    /// Absent when the netlist has errors.
    pub(crate) session: Option<Session>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) sources: Vec<SourceFile>,
    /// See [`Loaded::notes`].
    pub(crate) notes: Vec<String>,
}

/// Reads the netlist of a request. The error is about the request itself.
pub(crate) fn read(request: &Request) -> Result<Read, String> {
    let files = checked_files(request)?;
    let Limits { elements, sweep_points, .. } = request.limits;
    let limits = LoadLimits {
        statements: elements.saturating_mul(4),
        includes: 1_000,
        elements,
        instances: elements,
        step_values: sweep_points.saturating_mul(4),
        table_values: TABLE_VALUES,
        models: ModelLimits { values: MODEL_VALUES, ..ModelLimits::default() },
        modules: MODULES,
        repeated_bytes: 1 << 25,
    };
    let terminal_currents = request.currents;
    let context = LoadContext {
        files: Arc::new(files),
        limits,
        terminal_currents,
        shows_statistics: false,
        ..LoadContext::default()
    };
    let given = request.parameters.iter();
    let overrides: Vec<(String, f64)> =
        given.map(|(name, value)| (name.trim().to_lowercase(), *value)).collect();
    let (session, loaded) =
        Session::parse_in(PathBuf::from(NETLIST), request.netlist.clone(), &overrides, context);
    let Loaded { mut diagnostics, sources, script, notes, .. } = loaded;
    if let Some((_, span)) = script.first() {
        let refusal =
            Diagnostic::error(SCRIPT_REFUSED, "`.control` scripts do not run in this page", *span);
        let help = "ask for analyses with statements such as `.tran`, or run the script with \
                    `ohmic run`";
        diagnostics.retain(|found| found.code != SCRIPT_SKIPPED);
        diagnostics.push(refusal.with_help(help));
    }
    Ok(Read { session, diagnostics, sources, notes })
}

pub(crate) fn compile(request: &Request) -> Compiled {
    let Read { session, mut diagnostics, sources, notes } = match read(request) {
        Ok(read) => read,
        Err(message) => return refused(&message),
    };
    let mut general = None;
    let plan = session.and_then(|session| {
        diagnostics.extend(session.check_measures());
        plan(session, request).map_err(|message| general = Some(message)).ok()
    });
    let mut diagnostics = messages(&diagnostics, &sources);
    diagnostics.extend(general.as_ref().map(Message::general));
    let plan = plan.filter(|_| !diagnostics.iter().any(Message::is_error));
    let title = sources.first().and_then(|main| main.text.lines().next()).unwrap_or_default();
    let title = title.to_owned();
    let mut report = CheckReport { title, diagnostics, notes, ..CheckReport::default() };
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
pub(crate) fn refusal(message: &str) -> Message {
    Message::general(&general(Diagnostic::error, BAD_REQUEST, message))
}

fn refused(message: &str) -> Compiled {
    let message = refusal(message);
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
    if request.analyses.is_empty() && session.selected(&[]).is_err() {
        let message = "the netlist asks for no analysis";
        return Err(general(Diagnostic::warning, NO_ANALYSIS, message)
            .with_help("add a statement such as `.op` or `.tran 1u 1m`"));
    }
    let bad = |error: SimError| general(Diagnostic::error, BAD_REQUEST, error.to_string());
    let mut points = session.step_points().map_err(bad)?;
    session.retain_needed(&mut points, &request.analyses).map_err(bad)?;
    let (analyses, places) = line_up(&session.chosen(&request.analyses).map_err(bad)?);
    Ok(Plan { session, points, analyses, places })
}

/// Puts the analyses of every version of a netlist in one list. The second
/// `.tran` of one belongs to the second of the others.
fn line_up(versions: &[Vec<PlacedAnalysis>]) -> (Vec<&'static str>, Vec<Vec<Slot>>) {
    let mut names: Vec<&'static str> = Vec::new();
    let mut found = Vec::new();
    for version in versions {
        let mut slots: Vec<Slot> = vec![None; names.len()];
        for (place, spec) in version {
            let is_free = |&at: &usize| names[at] == spec.name() && slots[at].is_none();
            if let Some(at) = (0..names.len()).find(is_free) {
                slots[at] = Some(*place);
            } else {
                names.push(spec.name());
                slots.push(Some(*place));
            }
        }
        found.push(slots);
    }
    found.iter_mut().for_each(|slots| slots.resize(names.len(), None));
    (names, found)
}

fn too_large(session: &Session, limits: &Limits) -> Option<String> {
    let unknowns = session.unknown_count();
    if unknowns > limits.unknowns {
        let allowed = limits.unknowns;
        return Some(format!(
            "the circuit has {unknowns} unknowns, and this page allows {allowed}"
        ));
    }
    // Counted before the points are made, because each needs memory.
    let points = session.point_count();
    let allowed = limits.sweep_points;
    (points > allowed)
        .then(|| format!("the sweep has {points} points, and this page allows {allowed}"))
}

fn describe(plan: &Plan, report: &mut CheckReport) {
    let deck = plan.session.deck();
    report.runnable = true;
    report.title.clone_from(&deck.circuit.title);
    report.analyses = plan.analyses.iter().map(|&name| AnalysisInfo { name }).collect();
    report.points = plan.points.len();
    report.requested = deck.saves.iter().map(|save| save.signal.clone()).collect();
    // The first unknown is ground.
    let unknowns = deck.circuit.topology.shown().iter().skip(1);
    // Nodes that only measure a current are in no result.
    let unknowns = unknowns.filter(|info| !info.name.contains(PROBE));
    let signal = |kind, name| match kind {
        UnknownKind::Current => format!("i({name})"),
        _ => format!("v({name})"),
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
