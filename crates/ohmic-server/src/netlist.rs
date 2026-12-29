//! Compiles a netlist from the network, with everything it must not do refused.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, Diagnostic, Dialect, Severity, parse_number};
use ohmic_session::{
    LoadContext, LoadLimits, Loaded, ModelCache, ModelLimits, ModuleLimits, Session, SourceFile,
};
use serde::{Deserialize, Serialize};

use crate::config::Limits;
use crate::files::SentFiles;

/// What messages call the netlist itself.
const NAME: &str = "netlist.cir";
/// Values that a Verilog-A model may calculate. Real models take a fraction of this.
const MODEL_VALUES: usize = 1_000_000;
/// All modules of digital Verilog together, and their work at one point of time. A small
/// processor with 64 KiB of memory needs a hundredth of the bits and a thousandth of the parts.
const MODULES: ModuleLimits = ModuleLimits { bits: 1 << 26, parts: 500_000, work: 20_000_000 };
/// Numbers in the tables of all elements, about 100 MB. A long waveform has some 10,000.
const TABLE_VALUES: usize = 4_000_000;
/// Most messages in one answer.
const MOST_MESSAGES: usize = 200;

/// Scripts can write files and start programs.
const SCRIPT_REFUSED: &str = "E1001";
/// The circuit is larger than the operator allows.
const TOO_LARGE: &str = "E1002";

/// A netlist with the files it includes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    /// The text. As in SPICE, the first line is the title.
    pub(crate) netlist: String,
    /// Texts for `.include` and `.lib`, by relative path.
    #[serde(default)]
    pub(crate) files: BTreeMap<String, String>,
    /// Values for top-level `.param` names.
    #[serde(default)]
    pub(crate) parameters: BTreeMap<String, Number>,
    /// The program the netlist was written for, such as `pspice`.
    #[serde(default)]
    pub(crate) dialect: Option<String>,
}

/// A number, or text such as `4.7k`.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Number {
    Plain(f64),
    Spice(String),
}

/// A netlist that is ready to be compiled.
#[derive(Clone, Debug)]
pub(crate) struct Request {
    text: String,
    parameters: Vec<(String, f64)>,
    files: SentFiles,
    dialect: Option<Dialect>,
}

impl Request {
    /// Fails with a sentence when a file name or a number makes no sense.
    pub(crate) fn new(source: Source, library: Option<&Path>) -> Result<Self, String> {
        let mut parameters: Vec<(String, f64)> = Vec::new();
        for (name, number) in source.parameters {
            let value = match &number {
                Number::Plain(value) => Some(*value),
                Number::Spice(text) => parse_number(text.trim()),
            };
            let value = value
                .filter(|value| value.is_finite())
                .ok_or_else(|| format!("the parameter `{name}` is not a number"))?;
            parameters.push((name.trim().to_lowercase(), value));
        }
        let dialect = source.dialect.map(|name| name.parse()).transpose()?;
        let files = SentFiles::new(source.files, library.map(Path::to_owned))?;
        Ok(Self { text: source.netlist, parameters, files, dialect })
    }

    /// Compiles the netlist. There is no session when it has errors.
    pub(crate) fn compile(self, limits: &Limits, cancel: &CancelToken) -> Compiled {
        let sizes = LoadLimits {
            statements: limits.elements.saturating_mul(4),
            includes: 1_000,
            elements: limits.elements,
            instances: limits.elements,
            step_values: limits.points.saturating_mul(4),
            table_values: TABLE_VALUES,
            models: ModelLimits { values: MODEL_VALUES, ..ModelLimits::default() },
            modules: MODULES,
            repeated_bytes: 1 << 25,
        };
        let context = LoadContext {
            files: Arc::new(self.files),
            limits: sizes,
            cancel: cancel.clone(),
            dialect: self.dialect,
            usual_dialect: Dialect::default(),
            terminal_currents: false,
            shows_statistics: false,
            models: ModelCache::default(),
        };
        let (session, loaded) =
            Session::parse_in(PathBuf::from(NAME), self.text, &self.parameters, context);
        let Loaded { mut diagnostics, sources, script, .. } = loaded;
        if let Some((_, span)) = script.first() {
            let message = "`.control` scripts are not run by the server";
            let refusal = Diagnostic::error(SCRIPT_REFUSED, message, *span)
                .with_help("ask for analyses with statements such as `.tran` instead");
            diagnostics.push(refusal);
        }
        if let Some(session) = &session {
            diagnostics.extend(session.check_measures());
            diagnostics.extend(too_large(session, limits));
        }
        let invalid = diagnostics.iter().any(|found| found.severity == Severity::Error);
        Compiled {
            session: session.filter(|_| !invalid),
            messages: messages(&diagnostics, &sources),
        }
    }
}

/// The outcome of compiling a netlist.
pub(crate) struct Compiled {
    /// Absent when there are errors.
    pub(crate) session: Option<Session>,
    pub(crate) messages: Vec<Message>,
}

fn too_large(session: &Session, limits: &Limits) -> Option<Diagnostic> {
    let unknowns = session.unknown_count();
    let message = if unknowns > limits.unknowns {
        format!("the circuit has {unknowns} unknowns; the server allows {}", limits.unknowns)
    } else {
        // Counted before the points are made, because each needs memory.
        let points = session.point_count();
        if points <= limits.points {
            return None;
        }
        format!("the sweep has {points} points; the server allows {}", limits.points)
    };
    let start = ohmic_base::Span::new(ohmic_base::SourceId(0), 0, 0);
    Some(Diagnostic::error(TOO_LARGE, message, start))
}

/// An error or a warning about the netlist, with its place.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Message {
    severity: &'static str,
    code: &'static str,
    message: String,
    help: Option<String>,
    file: Option<String>,
    /// Line and column of the start, counted from 1 and in characters.
    line: Option<usize>,
    column: Option<usize>,
    /// Bytes from the start to the end.
    length: Option<u32>,
}

/// Errors come first when there are too many to show.
pub(crate) fn messages(diagnostics: &[Diagnostic], sources: &[SourceFile]) -> Vec<Message> {
    let mut found: Vec<&Diagnostic> = diagnostics.iter().collect();
    if found.len() > MOST_MESSAGES {
        found.sort_by_key(|diagnostic| std::cmp::Reverse(diagnostic.severity));
        found.truncate(MOST_MESSAGES);
    }
    let message = |diagnostic: &&Diagnostic| {
        let span = diagnostic.span;
        let source = sources.get(span.source.0 as usize);
        let place = source.map(|source| span.line_column(&source.text));
        Message {
            severity: match diagnostic.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            },
            code: diagnostic.code,
            message: diagnostic.message.clone(),
            help: diagnostic.help.clone(),
            file: source.map(|source| source.path.display().to_string()),
            line: place.map(|(line, _)| line),
            column: place.map(|(_, column)| column),
            length: source.map(|_| span.end.saturating_sub(span.start)),
        }
    };
    found.iter().map(message).collect()
}
