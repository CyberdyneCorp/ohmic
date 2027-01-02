//! The files of a netlist as they were when it was read.

use std::collections::HashMap;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_session::{NetlistFiles, SourceFile};

/// Gives the texts of a netlist again, also if somebody has changed the files, as ngspice does.
/// What is no text of the netlist, such as the data of a digital source, comes from `others`.
#[derive(Debug)]
pub(crate) struct KeptFiles {
    texts: HashMap<PathBuf, Arc<str>>,
    others: Arc<dyn NetlistFiles>,
}

impl KeptFiles {
    pub(crate) fn new(sources: &[SourceFile], others: Arc<dyn NetlistFiles>) -> Self {
        // The first is the netlist itself, which is not read from a file again.
        let texts = sources.iter().skip(1).filter_map(|source| {
            Some((others.locate(&source.path).ok()?, Arc::clone(&source.text)))
        });
        Self { texts: texts.collect(), others }
    }
}

impl NetlistFiles for KeptFiles {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        self.others.locate(path)
    }

    fn locate_any_case(&self, path: &Path) -> Option<PathBuf> {
        self.others.locate_any_case(path)
    }

    fn folders_in(&self, path: &Path) -> Vec<PathBuf> {
        self.others.folders_in(path)
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        let known = self.texts.get(identity);
        known.map_or_else(|| self.others.read(identity), |text| Ok(text.as_bytes().to_vec()))
    }

    fn read_so_far(&self) -> Vec<PathBuf> {
        self.others.read_so_far()
    }
}
