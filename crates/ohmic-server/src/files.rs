//! The only files that a netlist from the network can reach.
//!
//! Those are the files sent with the request, and those inside one folder that
//! the operator chose. Names are plain relative paths: anything that could
//! leave the folder is refused before the disk is touched.

use std::collections::BTreeMap;
use std::fs::FileType;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_session::NetlistFiles;
use ohmic_session::context::{folders_among, plain_path, read_ordinary};

/// Files sent with a request, in front of the operator's library.
#[derive(Clone, Debug)]
pub(crate) struct SentFiles {
    sent: Arc<BTreeMap<PathBuf, String>>,
    /// The canonical path of the library.
    library: Option<PathBuf>,
}

impl SentFiles {
    /// Fails with a sentence when a name is not a plain relative path.
    pub(crate) fn new(
        sent: BTreeMap<String, String>,
        library: Option<PathBuf>,
    ) -> std::result::Result<Self, String> {
        let mut files = BTreeMap::new();
        for (name, text) in sent {
            let path =
                plain_path(Path::new(&name)).map_err(|error| format!("file `{name}`: {error}"))?;
            if files.insert(path, text).is_some() {
                return Err(format!("the file `{name}` is given twice"));
            }
        }
        Ok(Self { sent: Arc::new(files), library })
    }
}

impl NetlistFiles for SentFiles {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let path = plain_path(path)?;
        if self.sent.contains_key(&path) {
            return Ok(path);
        }
        match &self.library {
            Some(library) => inside(library, &path).map(|_| path),
            None => Err(missing()),
        }
    }

    fn folders_in(&self, path: &Path) -> Vec<PathBuf> {
        let mut found = folders_among(self.sent.keys(), path);
        if let (Some(library), Ok(path)) = (&self.library, plain_path(path)) {
            found.extend(folders_inside(library, &path));
        }
        found.sort();
        found.dedup();
        found
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        if let Some(text) = self.sent.get(identity) {
            return Ok(text.clone().into_bytes());
        }
        let library = self.library.as_deref().ok_or_else(missing)?;
        let path = inside(library, &plain_path(identity)?)?;
        // The reason could describe the disk of the server, so it is left out.
        read_ordinary(&path).map_err(|_| missing())
    }
}

/// The same words whether a file is absent, unreadable or not a file, so that
/// nobody can look around on the server.
fn missing() -> Error {
    let message = "it was not sent with the request and is not in the library of the server";
    Error::new(ErrorKind::NotFound, message)
}

/// The full path of an ordinary file in the library, reached without links.
/// `relative` must have passed [`plain_path`].
fn inside(library: &Path, relative: &Path) -> Result<PathBuf> {
    let (path, kind) = follow(library, relative)?;
    if kind.is_file() { Ok(path) } else { Err(missing()) }
}

/// The folders in a folder of the library, by their relative paths, without links.
fn folders_inside(library: &Path, relative: &Path) -> Vec<PathBuf> {
    let Ok((path, _)) = follow(library, relative) else { return Vec::new() };
    let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
    let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    folders.map(|entry| relative.join(entry.file_name())).collect()
}

/// The full path and the kind of what is at `relative` in the library.
fn follow(library: &Path, relative: &Path) -> Result<(PathBuf, FileType)> {
    let mut path = library.to_owned();
    let mut found = Err(missing());
    for name in relative {
        path.push(name);
        let kind = path.symlink_metadata().map_err(|_| missing())?.file_type();
        if kind.is_symlink() {
            return Err(missing());
        }
        found = Ok(kind);
    }
    found.map(|kind| (path, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sent_files_need_distinct_names() {
        let sent = |names: &[&str]| {
            let files = names.iter().map(|name| ((*name).to_owned(), String::new())).collect();
            SentFiles::new(files, None)
        };
        assert!(sent(&["a", "b/a"]).is_ok());
        assert!(sent(&["a", "./a"]).unwrap_err().contains("twice"));
        assert!(sent(&["../a"]).unwrap_err().contains("`..`"));
    }
}
