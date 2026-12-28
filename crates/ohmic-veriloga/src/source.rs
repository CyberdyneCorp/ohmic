//! Files, and where in them something stands.

use std::fmt::Debug;
use std::sync::Arc;

use ohmic_base::{SourceId, Span};

/// A file that an `` `include `` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncludedFile {
    /// What the file is called in messages, and what `from` is for files that
    /// it includes itself.
    pub name: String,
    /// Its text.
    pub text: String,
}

/// Finds the files that a model includes.
pub trait SourceFiles: Debug {
    /// Reads the file that the file `from` calls `path`. If there is none, this
    /// is `None`, and a built-in file of that name takes its place. An error
    /// says why a file cannot be read.
    fn read(&self, path: &str, from: &str) -> Result<Option<IncludedFile>, String>;
}

/// No files but the built-in ones.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFiles;

impl SourceFiles for NoFiles {
    fn read(&self, _path: &str, _from: &str) -> Result<Option<IncludedFile>, String> {
        Ok(None)
    }
}

/// A place in the source: a stretch of a file, and the use of a macro through
/// which it came into the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    /// The stretch. Its source is an index into [`Sources::files`].
    pub span: Span,
    /// The use of a macro whose text this is part of, in [`Sources`].
    pub(crate) expansion: Option<ExpansionId>,
}

impl Place {
    /// The beginning of the file that was compiled.
    pub const START: Self = Self::new(Span::new(SourceId(0), 0, 0));

    /// A place outside of any macro.
    pub(crate) const fn new(span: Span) -> Self {
        Self { span, expansion: None }
    }

    /// From the start of this place to the end of `last`, if both are in one text.
    #[must_use]
    pub fn to(self, last: Self) -> Self {
        let together = self.expansion == last.expansion && self.span.source == last.span.source;
        if together && last.span.end >= self.span.start {
            Self { span: Span { end: last.span.end, ..self.span }, ..self }
        } else {
            self
        }
    }
}

/// Counts the uses of macros, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ExpansionId(std::num::NonZeroU32);

/// One use of a macro.
#[derive(Clone, Debug)]
struct Expansion {
    name: Arc<str>,
    used_at: Place,
}

/// The text of a file, once for every time that it is included.
#[derive(Clone, Debug)]
pub struct SourceText {
    /// The name for messages.
    pub name: String,
    /// The text.
    pub text: Arc<str>,
    /// The `` `include `` that brought it in, unless it is the first file.
    pub included_at: Option<Place>,
}

/// One step from a place back to the file that was compiled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// What happens there, such as "in macro `X`, used here".
    pub text: String,
    /// Where.
    pub span: Span,
}

/// All texts that a model was made from.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    /// By the number of a [`SourceId`].
    pub files: Vec<SourceText>,
    expansions: Vec<Expansion>,
}

impl Sources {
    /// Enters a text. The caller limits their number.
    pub(crate) fn add(&mut self, name: String, text: &str, included_at: Option<Place>) -> SourceId {
        self.files.push(SourceText { name, text: text.into(), included_at });
        SourceId(self.files.len() as u32 - 1)
    }

    /// Enters the use of a macro. The caller limits their number.
    pub(crate) fn expand(&mut self, name: Arc<str>, used_at: Place) -> Option<ExpansionId> {
        self.expansions.push(Expansion { name, used_at });
        std::num::NonZeroU32::new(self.expansions.len() as u32).map(ExpansionId)
    }

    /// Where the text of a macro is used, or the place itself.
    pub(crate) fn outermost(&self, mut place: Place) -> Place {
        while let Some(ExpansionId(number)) = place.expansion {
            let Some(expansion) = self.expansions.get(number.get() as usize - 1) else { break };
            place = expansion.used_at;
        }
        place
    }

    /// How a place came into the model: first the macros, from the innermost
    /// one, then the includes. The place itself is not listed.
    #[must_use]
    pub fn trail(&self, place: Place) -> Vec<Step> {
        let mut steps = Vec::new();
        let mut at = place;
        while let Some(ExpansionId(number)) = at.expansion {
            let Some(expansion) = self.expansions.get(number.get() as usize - 1) else { break };
            at = expansion.used_at;
            let text = format!("in macro `{}`, used here", expansion.name);
            steps.push(Step { text, span: at.span });
        }
        while let Some(include) = self.file(at.span).and_then(|file| file.included_at) {
            at = include;
            steps.push(Step { text: "in a file included here".to_owned(), span: at.span });
        }
        steps
    }

    /// `file:line:column` of the start of a span.
    #[must_use]
    pub fn describe(&self, span: Span) -> String {
        self.file(span).map_or_else(String::new, |file| {
            let (line, column) = span.line_column(&file.text);
            format!("{}:{line}:{column}", file.name)
        })
    }

    /// The file that a span is in.
    #[must_use]
    pub fn file(&self, span: Span) -> Option<&SourceText> {
        self.files.get(span.source.0 as usize)
    }
}
