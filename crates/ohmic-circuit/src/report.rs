//! Collects diagnostics.

use std::collections::HashSet;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Severity, SourceId, Span};
use ohmic_kicad::Origin;
use ohmic_syntax::code as syntax;

use crate::code;

/// Codes that say that a name is not defined.
const MISSING: [&str; 8] = [
    syntax::UNKNOWN_NAME,
    syntax::UNKNOWN_FUNCTION,
    code::UNKNOWN_OVERRIDE,
    code::UNKNOWN_MODEL,
    code::UNKNOWN_SUBCIRCUIT,
    code::BAD_REFERENCE,
    code::UNKNOWN_NODE,
    code::UNKNOWN_OUTPUT,
];

/// Diagnostics without repetitions: a mistake inside a subcircuit is reported
/// once, however often the subcircuit is used.
#[derive(Clone, Default)]
pub(crate) struct Reports {
    list: Vec<Diagnostic>,
    seen: HashSet<(Span, &'static str, String)>,
    /// Set after an error that loses definitions. Names that are missing now
    /// are most likely a result of it, so they are not reported.
    pub(crate) ignore_missing_names: bool,
    /// Where the lines of the first source come from if a drawing gave them.
    origins: Arc<[Origin]>,
}

impl Reports {
    /// Lets messages name the parts of a drawing, whose netlist is the first source.
    pub(crate) fn set_origins(&mut self, origins: Vec<Origin>) {
        self.origins = origins.into();
    }

    /// The part of the drawing that a place in its netlist comes from.
    fn origin(&self, span: Span) -> Option<&str> {
        let index = self.origins.partition_point(|origin| origin.lines.end <= span.start);
        let found = self.origins.get(index).filter(|_| span.source == SourceId(0));
        found.filter(|origin| origin.lines.contains(&span.start)).map(|origin| &origin.name[..])
    }

    pub(crate) fn push(&mut self, mut diagnostic: Diagnostic) {
        if self.ignore_missing_names && MISSING.contains(&diagnostic.code) {
            return;
        }
        if let Some(origin) = self.origin(diagnostic.span) {
            diagnostic.message += &format!(" (from {origin})");
        }
        let key = (diagnostic.span, diagnostic.code, diagnostic.message.clone());
        if self.seen.insert(key) {
            self.list.push(diagnostic);
        }
    }

    pub(crate) fn has_errors(&self) -> bool {
        self.list.iter().any(|diagnostic| diagnostic.severity == Severity::Error)
    }

    /// The diagnostics in source order.
    pub(crate) fn finish(mut self) -> Vec<Diagnostic> {
        self.list.sort_by_key(|diagnostic| (diagnostic.span.source, diagnostic.span.start));
        self.list
    }
}
