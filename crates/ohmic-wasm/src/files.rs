//! The only files that a netlist in a page can reach: those the page gives.

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_session::NetlistFiles;
use ohmic_session::context::{folders_among, plain_path};

/// What the netlist itself is called. No file may have this name.
pub(crate) const NETLIST: &str = "netlist.cir";

/// Files by plain relative path.
#[derive(Clone, Debug)]
pub(crate) struct PageFiles(Arc<BTreeMap<PathBuf, String>>);

impl PageFiles {
    /// Fails with a sentence when a name is not a plain relative path or is
    /// already taken.
    pub(crate) fn new(files: &BTreeMap<String, String>) -> std::result::Result<Self, String> {
        let mut known = BTreeMap::new();
        for (name, text) in files {
            let path =
                plain_path(Path::new(name)).map_err(|error| format!("file `{name}`: {error}"))?;
            if path == Path::new(NETLIST) {
                return Err(format!("the name `{NETLIST}` belongs to the netlist itself"));
            }
            if known.insert(path, text.clone()).is_some() {
                return Err(format!("the file `{name}` is given twice"));
            }
        }
        Ok(Self(Arc::new(known)))
    }
}

impl NetlistFiles for PageFiles {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let path = plain_path(path)?;
        if self.0.contains_key(&path) || path == Path::new(NETLIST) {
            return Ok(path);
        }
        Err(Error::new(ErrorKind::NotFound, "this page has no such file"))
    }

    fn folders_in(&self, path: &Path) -> Vec<PathBuf> {
        folders_among(self.0.keys(), path)
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        let text = self.0.get(identity);
        let missing = || Error::new(ErrorKind::NotFound, "this page has no such file");
        text.map(|text| text.clone().into_bytes()).ok_or_else(missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> std::result::Result<PageFiles, String> {
        PageFiles::new(
            &names.iter().map(|name| ((*name).to_owned(), "* text".to_owned())).collect(),
        )
    }

    #[test]
    fn only_given_files_exist() {
        let files = files(&["models/bjt.lib"]).unwrap();
        let found = files.locate(Path::new("./models/bjt.lib")).unwrap();
        assert_eq!(files.read(&found).unwrap(), b"* text");
        for name in ["bjt.lib", "/etc/passwd", "../models/bjt.lib", "models"] {
            assert!(files.locate(Path::new(name)).is_err(), "{name}");
        }
    }

    #[test]
    fn names_are_distinct_and_plain() {
        assert!(files(&["a", "./a"]).unwrap_err().contains("twice"));
        assert!(files(&["../a"]).unwrap_err().contains("`..`"));
        assert!(files(&[NETLIST]).unwrap_err().contains("belongs"));
    }
}
