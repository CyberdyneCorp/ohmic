//! A schematic of `KiCad` that somebody opened in the page, turned into a netlist.
//!
//! A page gets files without their folders. So a sheet or library in a folder is found by the
//! last part of its name, and the netlist names libraries as the page does.

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::Severity;
use ohmic_session::schematic::{self, is_schematic};
use ohmic_session::{LoadContext, NetlistFiles, SourceFile};
use serde::{Deserialize, Serialize};

use crate::compile::refusal;
use crate::event::{Message, messages};

/// The files that somebody opened together.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Drawing {
    /// The texts by name: the drawing with its sheets, the project, its workbook, and libraries.
    pub files: BTreeMap<String, String>,
}

/// The netlist of a [`Drawing`].
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversion {
    /// The netlist, which names libraries as the drawing's files do. Absent when there are errors.
    pub netlist: Option<String>,
    /// The file of the first sheet.
    pub sheet: Option<String>,
    /// Errors and warnings. Their places are in the files of the drawing.
    pub diagnostics: Vec<Message>,
}

/// Makes the netlist of a drawing.
#[must_use]
pub fn convert(drawing: &Drawing) -> Conversion {
    let sheet = match first_sheet(&drawing.files) {
        Ok(sheet) => sheet,
        Err(message) => {
            return Conversion { diagnostics: vec![refusal(&message)], ..Conversion::default() };
        }
    };
    let files = OpenedFiles(Arc::new(drawing.files.clone()));
    let context = LoadContext { files: Arc::new(files), ..LoadContext::default() };
    let text = drawing.files[sheet].clone();
    let made = schematic::netlist(Path::new(sheet), text, &context, true);
    let is_wrong = made.diagnostics.iter().any(|found| found.severity == Severity::Error);
    let netlist = SourceFile { path: PathBuf::new(), text: "".into() };
    let files = made.files.into_iter().map(|(path, text)| SourceFile { path, text: text.into() });
    let sources: Vec<_> = [netlist].into_iter().chain(files).collect();
    Conversion {
        netlist: (!is_wrong).then_some(made.text),
        sheet: Some(sheet.to_owned()),
        diagnostics: messages(&made.diagnostics, &sources),
    }
}

/// The drawing that is no sheet of another one.
fn first_sheet(files: &BTreeMap<String, String>) -> std::result::Result<&str, String> {
    let drawings = || files.iter().filter(|(name, _)| is_schematic(Path::new(name)));
    // KiCad gives the project the name of its first sheet.
    let has_project = |name: &str| {
        let project = Path::new(name).with_extension("kicad_pro");
        project.to_str().is_some_and(|project| files.contains_key(project))
    };
    let of_projects: Vec<_> =
        drawings().map(|(name, _)| name.as_str()).filter(|name| has_project(name)).collect();
    if let [only] = of_projects[..] {
        return Ok(only);
    }
    let inner: Vec<String> = drawings()
        .flat_map(|(_, text)| schematic::sheet_files(text))
        .map(|name| base(&name))
        .collect();
    let first: Vec<_> = drawings()
        .map(|(name, _)| name.as_str())
        .filter(|name| !inner.contains(&base(name)))
        .collect();
    match first[..] {
        [only] => Ok(only),
        [] => Err("none of these files is the first sheet of a schematic".to_owned()),
        _ => {
            let names = first.join("`, `");
            Err(format!("`{names}` are separate schematics; open one of them with its sheets"))
        }
    }
}

/// The name of a file without its folders, in lower case.
fn base(name: &str) -> String {
    name.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase()
}

/// Files that came without their folders.
#[derive(Clone, Debug)]
struct OpenedFiles(Arc<BTreeMap<String, String>>);

impl NetlistFiles for OpenedFiles {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let missing = || {
            let why = "it is not among the files; open it together with the drawing";
            Error::new(ErrorKind::NotFound, why)
        };
        let name = path.to_str().ok_or_else(missing)?;
        if self.0.contains_key(name) {
            return Ok(path.to_owned());
        }
        let name = base(name);
        self.0.keys().find(|known| base(known) == name).map(PathBuf::from).ok_or_else(missing)
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        let text = identity.to_str().and_then(|name| self.0.get(name));
        text.map(|text| text.clone().into_bytes())
            .ok_or_else(|| Error::new(ErrorKind::NotFound, "it is not among the files"))
    }
}
