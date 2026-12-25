//! Elaborates a parsed netlist into a compiled circuit.
//!
//! [`load`] reads a netlist with its includes, evaluates parameters, expands
//! subcircuits and builds the devices. It reports as many mistakes as it can
//! find in one pass, each with a code from [`code`] or
//! [`ohmic_syntax::code`].

mod args;
mod bind;
mod changes;
pub mod code;
mod command;
mod declare;
mod elaborate;
mod element;
mod link;
mod model;
mod report;
mod scope;
mod source;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use ohmic_base::{Diagnostic, SimError, SourceId, Span};
use ohmic_device::{AnalysisSpec, Circuit, ElementSpec};
use ohmic_syntax::{Tree, parse_blocks};

pub use changes::Changes;
use elaborate::Elaborator;
use report::Reports;

/// Zero degrees Celsius in kelvin.
const CELSIUS: f64 = 273.15;

/// A netlist ready to simulate.
#[derive(Clone)]
pub struct Deck {
    /// The compiled circuit.
    pub circuit: Circuit,
    /// The analyses in the order written.
    pub analyses: Vec<AnalysisSpec>,
    /// `.meas` statements: the text after the keyword, and where it is.
    pub measures: Vec<(String, Span)>,
    /// `.save`, `.print` and `.plot` variables, such as `v(out)`. Empty means all.
    pub saves: Vec<String>,
    /// `.step` parameter sweeps: the parameter and its values.
    pub steps: Vec<(String, Vec<f64>)>,
    /// Top-level parameters after evaluation, for measurements.
    pub parameters: HashMap<String, f64>,
}

/// One source text that was read, in [`ohmic_base::SourceId`] order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    /// Where it came from.
    pub path: PathBuf,
    /// Its full text.
    pub text: String,
}

/// The outcome of loading a netlist.
#[derive(Clone)]
pub struct Loaded {
    /// The deck, unless there were errors.
    pub deck: Option<Deck>,
    /// Errors and warnings in source order.
    pub diagnostics: Vec<Diagnostic>,
    /// The texts that diagnostics refer to.
    pub sources: Vec<SourceFile>,
    /// The lines of the `.control` blocks, which this crate does not run.
    pub script: Vec<(String, Span)>,
    /// Whether statements such as `.print` or `.meas` ask for results.
    pub shows_results: bool,
}

/// Parses and compiles a netlist. `overrides` replace top-level `.param`
/// values. Includes are resolved relative to the file that contains them,
/// starting from `path`, which need not exist when the text was typed in.
#[must_use]
pub fn load(path: PathBuf, text: String, overrides: &[(String, f64)]) -> Loaded {
    load_changed(path, text, overrides, &Changes::default())
}

/// Like [`load`], with the changes that a script made to the netlist.
#[must_use]
pub fn load_changed(
    path: PathBuf,
    text: String,
    overrides: &[(String, f64)],
    changes: &Changes,
) -> Loaded {
    let mut reports = Reports::default();
    let mut sources = source::read(path, text, &mut reports);
    let shows_results = sources.shows_results();
    if changes.replace_analyses {
        sources.remove_analyses();
    }
    if !changes.statements.is_empty() {
        sources.append(&changes.statements, &mut reports);
    }
    let (deck, reports) = compile(&sources, overrides, changes, reports);
    let source::Sources { files, script, .. } = sources;
    Loaded { deck, diagnostics: reports.finish(), sources: files, script, shows_results }
}

fn compile(
    sources: &source::Sources,
    overrides: &[(String, f64)],
    changes: &Changes,
    reports: Reports,
) -> (Option<Deck>, Reports) {
    match elaborate(sources, overrides, changes, reports) {
        Ok((mut elaborator, parameters)) => {
            let deck = build(&mut elaborator, sources.title.clone(), parameters);
            (deck, elaborator.scopes.reports)
        }
        Err(reports) => (None, reports),
    }
}

/// Resolves every statement. An error means that the blocks do not match.
fn elaborate(
    sources: &source::Sources,
    overrides: &[(String, f64)],
    changes: &Changes,
    mut reports: Reports,
) -> Result<(Elaborator, HashMap<String, f64>), Reports> {
    let Tree { nodes, diagnostics, lost_definition } = parse_blocks(sources.cards());
    // When a library cannot be read, everything it defines would be an error.
    reports.ignore_missing_names = lost_definition || reports.has_errors();
    // With a block left open, the rest of the netlist is in the wrong place.
    let misplaced = diagnostics.iter().any(|diagnostic| diagnostic.code.starts_with("E03"));
    let incomplete = !diagnostics.is_empty();
    diagnostics.into_iter().for_each(|diagnostic| reports.push(diagnostic));
    if misplaced {
        return Err(reports);
    }
    let mut elaborator = Elaborator::new(reports, incomplete);
    elaborator.scopes.changes = changes.clone();
    let parameters = elaborator.main(&nodes, overrides);
    Ok((elaborator, parameters))
}

/// Hands the elements to the device models, unless there were errors.
fn build(
    elaborator: &mut Elaborator,
    title: String,
    parameters: HashMap<String, f64>,
) -> Option<Deck> {
    if elaborator.drafts.is_empty() && !elaborator.scopes.reports.has_errors() {
        let start = Span::new(SourceId(0), 0, 0);
        elaborator.scopes.error(code::EMPTY_CIRCUIT, "the netlist has no elements", start);
    }
    if elaborator.scopes.reports.has_errors() {
        return None;
    }
    let drafts = std::mem::take(&mut elaborator.drafts);
    let specs: Vec<ElementSpec> = drafts.into_iter().map(|draft| draft.spec).collect();
    let mut layout = elaborator.layout.clone();
    let options = elaborator.options.clone();
    let batches = match ohmic_models::build(&specs, &options, &mut layout) {
        Ok(batches) => batches,
        Err(error) => {
            reject(elaborator, &specs, &error);
            return None;
        }
    };
    let requests = std::mem::take(&mut elaborator.requests);
    let circuit = Circuit {
        title: requests.title.unwrap_or(title),
        topology: layout.finish(),
        batches,
        options,
        nodesets: requests.nodesets,
        initial_conditions: requests.initial_conditions,
    };
    Some(Deck {
        circuit,
        analyses: requests.analyses,
        measures: requests.measures,
        saves: requests.saves,
        steps: requests.steps,
        parameters,
    })
}

/// Reports the errors of the device models at the elements they name. The
/// models stop at the first one, so each element is tried alone. A mistake in a
/// model is reported only at the first element that uses it.
fn reject(elaborator: &mut Elaborator, specs: &[ElementSpec], first: &SimError) {
    let mut layout = std::mem::take(&mut elaborator.layout);
    let mut seen = HashSet::new();
    for spec in specs {
        let result =
            ohmic_models::build(std::slice::from_ref(spec), &elaborator.options, &mut layout);
        let Err(error) = result else { continue };
        let SimError::Device { instance, message } = &error else { continue };
        if let Some(element) = elaborator.elements.get(instance)
            && seen.insert(message.clone())
        {
            let span = element.span;
            elaborator.scopes.error(code::REJECTED_ELEMENT, error.to_string(), span);
        }
    }
    if seen.is_empty() {
        let start = Span::new(SourceId(0), 0, 0);
        elaborator.scopes.error(code::REJECTED_ELEMENT, first.to_string(), start);
    }
}

#[cfg(test)]
mod tests;
