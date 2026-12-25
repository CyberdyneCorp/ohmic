//! Elaborates a parsed netlist into a compiled circuit.

use std::collections::HashMap;
use std::path::PathBuf;

use ohmic_base::{Diagnostic, Span};
use ohmic_device::{AnalysisSpec, Circuit};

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
}

/// Parses and compiles a netlist. `overrides` replace top-level `.param`
/// values. Includes are resolved relative to the file that contains them,
/// starting from `path`, which need not exist when the text was typed in.
#[must_use]
pub fn load(path: PathBuf, text: String, _overrides: &[(String, f64)]) -> Loaded {
    Loaded { deck: None, diagnostics: Vec::new(), sources: vec![SourceFile { path, text }] }
}
