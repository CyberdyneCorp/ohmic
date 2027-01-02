//! The files that a circuit was read from, so that no output takes the place of one.

use std::collections::BTreeSet;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use ohmic_session::NetlistFiles;
use ohmic_session::context::AnyFile;

/// The value of a variable such as `PDK_ROOT`, for the names of files in a netlist.
pub(crate) fn of_environment(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Reads files for netlists, and remembers them: also those of models and the data for these, which
/// messages do not name.
#[derive(Debug, Default)]
pub(crate) struct Inputs(Mutex<BTreeSet<PathBuf>>);

impl Inputs {
    /// Remembers a file that something else has read, if there is one.
    pub(crate) fn add(&self, path: &Path) {
        // The whole path, as the program can change its folder.
        if let Ok(path) = path.canonicalize() {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(path);
        }
    }

    pub(crate) fn has(&self, path: &Path) -> bool {
        let read = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        path.canonicalize().is_ok_and(|path| read.contains(&path))
    }
}

impl NetlistFiles for Inputs {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        AnyFile.locate(path)
    }

    fn locate_any_case(&self, path: &Path) -> Option<PathBuf> {
        AnyFile.locate_any_case(path)
    }

    fn folders_in(&self, path: &Path) -> Vec<PathBuf> {
        AnyFile.folders_in(path)
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        self.add(identity);
        AnyFile.read(identity)
    }
}
