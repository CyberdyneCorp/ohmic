//! The files of a netlist as they were when it was read.

use std::collections::HashMap;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_session::{Loaded, NetlistFiles};

/// Gives the texts of a netlist again, also if somebody has changed or removed the files, as ngspice
/// does. What is no text of the netlist, such as the data of a digital source, comes from `others`.
#[derive(Debug)]
pub(crate) struct KeptFiles {
    /// What identified a file, by its path.
    places: HashMap<PathBuf, PathBuf>,
    texts: HashMap<PathBuf, Arc<str>>,
    others: Arc<dyn NetlistFiles>,
}

impl KeptFiles {
    /// Keeps the files of a netlist that was just read.
    pub(crate) fn new(loaded: &Loaded) -> Self {
        let others = Arc::clone(&loaded.context.files);
        let (mut places, mut texts) = (HashMap::new(), HashMap::new());
        // The first is the netlist itself, which is not read from a file again.
        let sources = loaded.sources.iter().skip(1);
        let sources = sources.map(|source| (source.path.clone(), Arc::clone(&source.text)));
        for (path, text) in loaded.context.models.texts().into_iter().chain(sources) {
            if let Ok(place) = others.locate(&path) {
                texts.insert(place.clone(), text);
                places.insert(path, place);
            }
        }
        Self { places, texts, others }
    }
}

impl NetlistFiles for KeptFiles {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        self.places.get(path).map_or_else(|| self.others.locate(path), |place| Ok(place.clone()))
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
