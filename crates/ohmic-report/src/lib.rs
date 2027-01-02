//! What the front ends of Ohmic share, beside the simulation itself.
//!
//! [`verify`], [`optimize`], [`rank`], [`faults`] and [`lvs`] make the JSON documents that the commands of
//! the same names write. [`layout`] goes all the way from a layout and a schematic to their comparison.
//!
//! Simulations are in `ohmic_session`.

pub mod faults;
mod json;
pub mod layout;
pub mod lvs;
pub mod optimize;
pub mod rank;
pub mod verify;

use std::path::Path;

use ohmic_base::{Diagnostic, Severity};
use ohmic_session::SourceFile;
use ohmic_session::verify::Messages;

pub use json::Json;

/// What results are about. All documents about a specification begin with this.
#[derive(Clone, Copy, Debug)]
pub struct About<'a> {
    /// The path of the specification.
    pub specification: &'a Path,
    /// The path of its netlist.
    pub netlist: &'a Path,
    /// What there is to say about both.
    pub found: &'a Messages,
}

impl About<'_> {
    /// The document with these members.
    #[must_use]
    pub fn document(&self, results: Json) -> Json {
        let Messages { diagnostics: found, sources, .. } = self.found;
        let mut members = vec![
            ("specification".to_owned(), Json::optional(Some(self.specification.display()))),
            ("netlist".to_owned(), Json::optional(Some(self.netlist.display()))),
            ("diagnostics".to_owned(), diagnostics(found, sources)),
        ];
        if let Json::Object(results) = results {
            members.extend(results);
        }
        Json::Object(members)
    }

    /// The document for a specification that cannot run.
    #[must_use]
    pub fn invalid(&self) -> Json {
        self.document(Json::object([("status", "invalid".into())]))
    }
}

/// Errors and warnings about texts, with their places.
#[must_use]
pub fn diagnostics(diagnostics: &[Diagnostic], sources: &[SourceFile]) -> Json {
    let entry = |diagnostic: &Diagnostic| {
        let source = sources.get(diagnostic.span.source.0 as usize);
        let place = source.map(|source| diagnostic.span.line_column(&source.text));
        let number = |n: Option<usize>| n.map_or(Json::Null, Json::from);
        let severity = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        Json::object([
            ("severity", severity.into()),
            ("code", diagnostic.code.into()),
            ("message", diagnostic.message.as_str().into()),
            ("file", Json::optional(source.map(|source| source.path.display()))),
            ("line", number(place.map(|(line, _)| line))),
            ("column", number(place.map(|(_, column)| column))),
            ("help", Json::optional(diagnostic.help.as_ref())),
        ])
    };
    Json::List(diagnostics.iter().map(entry).collect())
}

/// What `ohmic rank` and `ohmic faults` gave in one word.
fn what_if(is_good: bool, interrupted: bool) -> Json {
    match (interrupted, is_good) {
        (true, _) => "interrupted".into(),
        (_, true) => "pass".into(),
        _ => "missed".into(),
    }
}
