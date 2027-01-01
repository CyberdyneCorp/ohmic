//! Schematics of KiCad in the place of a netlist.

use std::path::{Path, PathBuf};

use ohmic_kicad::Files;
pub use ohmic_kicad::{Connections, Net, Netlist, Origin, is_schematic, sheet_files};

use crate::{LoadContext, SourceFile, decode};

/// The files that a netlist may read, for the sheets and libraries of a drawing.
struct Allowed<'a>(&'a LoadContext);

impl Files for Allowed<'_> {
    fn locate(&self, path: &Path) -> Result<PathBuf, String> {
        let files = &self.0.files;
        files
            .locate(path)
            .or_else(|error| files.locate_any_case(path).ok_or_else(|| error.to_string()))
    }

    fn read(&self, identity: &Path) -> Result<String, String> {
        self.0.files.read(identity).map(decode).map_err(|error| error.to_string())
    }

    fn variable(&self, name: &str) -> Option<String> {
        (self.0.variable)(name)
    }
}

/// Makes the netlist of the schematic `text`, which came from `path`. With `is_absolute`, it
/// names libraries by their whole path, so that it can be in any folder.
///
/// The sheets and libraries come from [`LoadContext::files`].
#[must_use]
pub fn netlist(path: &Path, text: String, context: &LoadContext, is_absolute: bool) -> Netlist {
    ohmic_kicad::read(path, text, &Allowed(context), is_absolute)
}

/// The nets of the schematic `text` with the pins of all symbols, for a comparison with KiCad.
///
/// # Errors
///
/// Returns what is wrong with a drawing that cannot be read as a whole.
pub fn nets(path: &Path, text: String, context: &LoadContext) -> Result<Connections, Box<Netlist>> {
    ohmic_kicad::nets(path, text, &Allowed(context))
}

/// The files of a drawing as sources. The first of them has the number 1.
pub(crate) fn sources(files: Vec<(PathBuf, String)>) -> impl Iterator<Item = SourceFile> {
    files.into_iter().map(|(path, text)| SourceFile { path, text: text.into() })
}

/// How messages name the netlist of the drawing at `path`, which is in the same folder.
pub(crate) fn name_of_netlist(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("<netlist of {name}>"))
}
