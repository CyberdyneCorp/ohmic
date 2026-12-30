//! The files that were read and what there is to say about them.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use ohmic_base::{Diagnostic, SourceId, Span};

/// Where the files of a drawing come from. The errors are shown to whoever drew it.
pub trait Files {
    /// Finds the file that is meant by `path`. The result identifies it: two paths to one file
    /// give the same.
    ///
    /// # Errors
    ///
    /// Says why there is no such file, or why it may not be read.
    fn locate(&self, path: &Path) -> Result<PathBuf, String>;

    /// Reads a file that [`locate`](Self::locate) found.
    ///
    /// # Errors
    ///
    /// Says why it cannot be read.
    fn read(&self, identity: &Path) -> Result<String, String>;

    /// The value of a variable of the environment, such as `KICAD9_SYMBOL_DIR`.
    fn variable(&self, name: &str) -> Option<String>;
}

#[derive(Default)]
pub(crate) struct Reports {
    /// The number of a file is its place here plus one, because the netlist is number zero.
    pub(crate) files: Vec<(PathBuf, String)>,
    pub(crate) list: Vec<Diagnostic>,
    seen: HashSet<(Span, String)>,
}

impl Reports {
    pub(crate) fn add_file(&mut self, path: PathBuf, text: String) -> u32 {
        self.files.push((path, text));
        self.files.len() as u32
    }

    pub(crate) fn span(file: u32, place: &Range<usize>) -> Span {
        Span::new(SourceId(file), place.start as u32, place.end as u32)
    }

    /// Adds a message unless it is there already: sheets can be used many times.
    pub(crate) fn push(&mut self, diagnostic: Diagnostic) {
        if self.seen.insert((diagnostic.span, diagnostic.message.clone())) {
            self.list.push(diagnostic);
        }
    }
}
