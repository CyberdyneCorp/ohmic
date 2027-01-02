//! What there is to say about a file of statements, such as a specification, and its netlist.

use std::path::{Path, PathBuf};

use ohmic_base::{Diagnostic, Severity, SourceId, Span};
use ohmic_circuit::{Loaded, SourceFile};
use ohmic_syntax::Card;
use ohmic_syntax::settings::MAIN_SOURCE;

use crate::{LoadContext, decode};

/// The name that the compiler gives to statements which are added to a netlist.
pub(crate) const ADDED: &str = "<script>";

/// Reads the netlist that a file names. The error is a whole sentence.
pub fn read_netlist(netlist: &Path, context: &LoadContext) -> Result<String, String> {
    let read = || context.files.read(&context.files.locate(netlist)?);
    read().map(decode).map_err(|error| format!("cannot read `{}`: {error}", netlist.display()))
}

/// Errors and warnings, with the texts that they are about. The first text is
/// the file itself, such as a specification.
#[derive(Clone, Debug, Default)]
pub struct Messages {
    /// The messages. Each place refers to one of `sources`.
    pub diagnostics: Vec<Diagnostic>,
    /// The file, its netlist, and all files that it reads. One can be there twice.
    pub sources: Vec<SourceFile>,
    /// See [`Loaded::notes`].
    pub notes: Vec<String>,
}

impl Messages {
    /// Messages about the file itself.
    #[must_use]
    pub fn new(path: PathBuf, text: String, diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            diagnostics,
            sources: vec![SourceFile { path, text: text.into() }],
            notes: Vec::new(),
        }
    }

    /// Whether there is an error among them.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|found| found.severity == Severity::Error)
    }

    /// Adds what was said about the netlist, unless it is known already. `measures` are the
    /// statements that the file has added to it.
    pub fn add(&mut self, loaded: Loaded, measures: &[Card]) {
        let Loaded { diagnostics, sources, notes, .. } = loaded;
        for note in notes {
            if !self.notes.contains(&note) {
                self.notes.push(note);
            }
        }
        let first = self.sources.len();
        let added = sources.iter().rposition(|source| source.path.as_os_str() == ADDED);
        // Programs must know every file that was read, also when there is nothing to say about it.
        let is_known = |file: &SourceFile| self.sources.iter().any(|own| own.path == file.path);
        let mut is_new = !sources.iter().all(is_known);
        for mut diagnostic in diagnostics {
            // A specification runs no scripts, but the netlist may well have one.
            let source = diagnostic.span.source.0 as usize;
            if added == Some(source) {
                diagnostic.span = place_in(measures, &sources[source].text, diagnostic.span);
            } else {
                diagnostic.span.source = SourceId((source + first) as u32);
            }
            let path = |source: &SourceFile| source.path.clone();
            let place = sources.get(source).map(path);
            let same = |known: &&Diagnostic| {
                let known_place = self.sources.get(known.span.source.0 as usize).map(path);
                known.code == diagnostic.code
                    && known.message == diagnostic.message
                    && (known.span.start, known_place) == (diagnostic.span.start, place.clone())
            };
            if self.diagnostics.iter().find(same).is_none() {
                self.diagnostics.push(diagnostic);
                is_new = true;
            }
        }
        if is_new {
            self.sources.extend(sources);
        }
    }
}

/// Where a place in the added statements, one on each line, is in the specification.
fn place_in(measures: &[Card], text: &str, span: Span) -> Span {
    let mut start = 0;
    for (line, card) in text.split('\n').zip(measures) {
        let end = start + line.len();
        if (span.start as usize) <= end {
            let within = |at: u32| (at as usize).clamp(start, end) - start;
            return card.span(within(span.start)..within(span.end));
        }
        start = end + 1;
    }
    Span::new(MAIN_SOURCE, 0, 0)
}
