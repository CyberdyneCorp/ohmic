//! The only files that a netlist from the network can reach.
//!
//! Those are the files sent with the request, and those inside one folder that
//! the operator chose. Names are plain relative paths: anything that could
//! leave the folder is refused before the disk is touched.

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use ohmic_session::NetlistFiles;
use ohmic_session::context::read_ordinary;

/// Longest name of a file.
const LONGEST_NAME: usize = 512;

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
                plain(Path::new(&name)).map_err(|error| format!("file `{name}`: {error}"))?;
            if files.insert(path, text).is_some() {
                return Err(format!("the file `{name}` is given twice"));
            }
        }
        Ok(Self { sent: Arc::new(files), library })
    }
}

impl NetlistFiles for SentFiles {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let path = plain(path)?;
        if self.sent.contains_key(&path) {
            return Ok(path);
        }
        match &self.library {
            Some(library) => inside(library, &path).map(|_| path),
            None => Err(missing()),
        }
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        if let Some(text) = self.sent.get(identity) {
            return Ok(text.clone().into_bytes());
        }
        let library = self.library.as_deref().ok_or_else(missing)?;
        let path = inside(library, &plain(identity)?)?;
        // The reason could describe the disk of the server, so it is left out.
        read_ordinary(&path).map_err(|_| missing())
    }

    fn allows_compiled_models(&self) -> bool {
        false
    }
}

/// The same words whether a file is absent, unreadable or not a file, so that
/// nobody can look around on the server.
fn missing() -> Error {
    let message = "it was not sent with the request and is not in the library of the server";
    Error::new(ErrorKind::NotFound, message)
}

/// Checks that `path` consists of ordinary names only, and returns it without
/// `.` parts. Signs with a meaning on some system are refused on all.
fn plain(path: &Path) -> Result<PathBuf> {
    let refuse = |why: &str| Err(Error::new(ErrorKind::InvalidInput, why.to_owned()));
    let Some(text) = path.to_str() else { return refuse("the name is not valid text") };
    if text.len() > LONGEST_NAME {
        return refuse("the name is too long");
    }
    if text.contains(['\\', ':']) || text.contains(char::is_control) {
        return refuse("a file name cannot contain `\\`, `:` or control characters here");
    }
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => clean.push(name),
            Component::CurDir => {}
            Component::ParentDir => return refuse("`..` is not allowed here"),
            Component::RootDir | Component::Prefix(_) => {
                return refuse("only relative paths are allowed here");
            }
        }
    }
    if clean.as_os_str().is_empty() { refuse("the name is empty") } else { Ok(clean) }
}

/// The full path of an ordinary file in the library, reached without links.
/// `relative` must have passed [`plain`].
fn inside(library: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = library.to_owned();
    let mut is_file = false;
    for name in relative {
        path.push(name);
        let kind = path.symlink_metadata().map_err(|_| missing())?.file_type();
        if kind.is_symlink() {
            return Err(missing());
        }
        is_file = kind.is_file();
    }
    if is_file { Ok(path) } else { Err(missing()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_names_pass() {
        for (name, expected) in [
            ("a.lib", Some("a.lib")),
            ("./models//b/./c.inc", Some("models/b/c.inc")),
            ("with space.inc", Some("with space.inc")),
            ("..a", Some("..a")),
            ("", None),
            (".", None),
            ("..", None),
            ("../a", None),
            ("a/../b", None),
            ("/etc/passwd", None),
            ("//etc/passwd", None),
            ("C:\\x", None),
            ("C:x", None),
            ("..\\x", None),
            ("a\0b", None),
            ("a\nb", None),
        ] {
            assert_eq!(plain(Path::new(name)).ok(), expected.map(PathBuf::from), "{name:?}");
        }
        assert!(plain(Path::new(&"a".repeat(LONGEST_NAME + 1))).is_err());
    }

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
