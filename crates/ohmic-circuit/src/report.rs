//! Collects diagnostics.

use std::collections::HashSet;

use ohmic_base::{Diagnostic, Severity, Span};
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
}

impl Reports {
    pub(crate) fn push(&mut self, diagnostic: Diagnostic) {
        if self.ignore_missing_names && MISSING.contains(&diagnostic.code) {
            return;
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
