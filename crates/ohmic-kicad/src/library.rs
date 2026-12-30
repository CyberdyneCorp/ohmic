//! Finds the libraries that symbols name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::code;
use crate::part::{Libraries, Trouble};
use crate::report::Files;

/// Where KiCad keeps its own symbols and models if no variable says it.
const USUAL_FOLDERS: [&str; 2] = ["/usr/share/kicad/symbols", "/usr/local/share/kicad/symbols"];
/// The versions whose variables for that folder are asked, from the newest.
const VERSIONS: [u32; 5] = [10, 9, 8, 7, 6];

pub(crate) struct Folder<'f> {
    files: &'f dyn Files,
    /// The folder of the drawing.
    folder: PathBuf,
    /// Whether the netlist names files by their whole path.
    is_absolute: bool,
    known: HashMap<String, Result<(String, Rc<str>), Trouble>>,
}

impl<'f> Folder<'f> {
    pub(crate) fn new(files: &'f dyn Files, folder: PathBuf, is_absolute: bool) -> Self {
        Self { files, folder, is_absolute, known: HashMap::new() }
    }

    fn find(&self, name: &str) -> Result<(String, Rc<str>), Trouble> {
        let trouble =
            |message: String| Trouble { code: code::MISSING_MODEL, ..Trouble::new(message) };
        if name.starts_with("kicad-embed:") {
            let message =
                format!("the library `{name}` is inside the drawing, which Ohmic cannot read");
            let help = "in KiCad, choose the file itself as the library of the simulation model";
            return Err(trouble(message).with_help(help));
        }
        let mut errors = Vec::new();
        for path in self.places(name)? {
            let whole = self.folder.join(&path);
            let found = self.files.locate(&whole).and_then(|identity| {
                let text = self.files.read(&identity)?;
                Ok((identity, text))
            });
            match found {
                Ok((identity, text)) => {
                    let path = if self.is_absolute { identity } else { path };
                    return Ok((path.display().to_string(), text.into()));
                }
                Err(error) => errors.push(error),
            }
        }
        let error = errors.first().cloned().unwrap_or_default();
        let help = if name.starts_with("${KICAD") {
            "set this variable to the folder with the symbols of KiCad"
        } else {
            "the path begins at the folder of the drawing, or at `SPICE_LIB_DIR`"
        };
        Err(trouble(format!("the library `{name}` cannot be read: {error}")).with_help(help))
    }

    /// The paths that a name can mean, the first one that exists counts.
    fn places(&self, name: &str) -> Result<Vec<PathBuf>, Trouble> {
        let name = name.replace('\\', "/");
        let Some((variable, rest)) = name.strip_prefix("${").and_then(|rest| rest.split_once('}'))
        else {
            let shared = self.files.variable("SPICE_LIB_DIR");
            let shared = shared.map(|folder| Path::new(&folder).join(&name));
            return Ok([PathBuf::from(name)].into_iter().chain(shared).collect());
        };
        let rest = rest.trim_start_matches('/');
        if variable == "KIPRJMOD" {
            return Ok(vec![PathBuf::from(rest)]);
        }
        let mut folders: Vec<String> = self.files.variable(variable).into_iter().collect();
        let is_of_symbols = variable.starts_with("KICAD") && variable.ends_with("_SYMBOL_DIR");
        if is_of_symbols {
            let names = VERSIONS.iter().map(|version| format!("KICAD{version}_SYMBOL_DIR"));
            folders.extend(names.filter_map(|name| self.files.variable(&name)));
            folders.extend(USUAL_FOLDERS.map(str::to_owned));
        }
        if folders.is_empty() {
            let message = format!("the library `{name}` needs the variable `{variable}`");
            let help = "set it in the environment, as in KiCad under `Configure Paths`";
            return Err(
                Trouble { code: code::MISSING_MODEL, ..Trouble::new(message) }.with_help(help)
            );
        }
        Ok(folders.iter().map(|folder| Path::new(folder).join(rest)).collect())
    }
}

impl Libraries for Folder<'_> {
    fn library(&mut self, name: &str) -> Result<(String, Rc<str>), Trouble> {
        if let Some(known) = self.known.get(name) {
            return known.clone();
        }
        let found = self.find(name);
        self.known.insert(name.to_owned(), found.clone());
        found
    }
}
