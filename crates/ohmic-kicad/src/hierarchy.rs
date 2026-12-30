//! The sheets of a drawing, each as often as it is used.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ohmic_base::Diagnostic;

use crate::code;
use crate::report::{Files, Reports};
use crate::sheet::{Reason, Refused, Sheet};

/// Most sheets, repeated ones counted again.
const MOST_SHEETS: usize = 10_000;
/// Most symbols, labels and lines of all sheets together, repeated ones counted again.
const MOST_ITEMS: usize = 5_000_000;
/// Most sheets inside each other.
const DEEPEST: u32 = 64;
/// Most bytes in the names or identifiers of sheets inside each other. Each use has its own.
const LONGEST_PATH: usize = 10_000;

/// One use of a sheet.
pub(crate) struct Instance {
    pub(crate) sheet: Rc<Sheet>,
    /// The number of its file.
    pub(crate) file: u32,
    /// Where files are that this one names.
    folder: PathBuf,
    /// The identifiers of the sheets from the first one: `/6f1c.../09ab...`.
    pub(crate) identifiers: String,
    /// Their names: `/power/`. That of the first sheet is `/`.
    pub(crate) path: String,
    pub(crate) depth: u32,
    pub(crate) is_excluded: bool,
    /// The use of the sheet that this one is on, and its number there.
    pub(crate) above: Option<(usize, usize)>,
}

/// Reads sheets and remembers them.
pub(crate) struct Library<'f> {
    files: &'f dyn Files,
    known: HashMap<PathBuf, Option<(Rc<Sheet>, u32)>>,
    items: usize,
}

fn count(sheet: &Sheet) -> usize {
    let lines = sheet.wires.len() + sheet.buses.len() + sheet.entries.len();
    let marks = sheet.labels.len() + sheet.junctions.len() + sheet.no_connects.len();
    lines + marks + sheet.symbols.len() + sheet.texts.len() + sheet.sheets.len()
}

impl<'f> Library<'f> {
    pub(crate) fn new(files: &'f dyn Files) -> Self {
        Self { files, known: HashMap::new(), items: 0 }
    }

    /// The first sheet, whose text is there already.
    pub(crate) fn first(
        &mut self,
        path: &Path,
        text: String,
        reports: &mut Reports,
    ) -> Option<Instance> {
        let identity = self.files.locate(path).unwrap_or_else(|_| path.to_owned());
        let (sheet, file) = self.add(path.to_owned(), identity, text, reports)?;
        self.items = count(&sheet);
        Some(Instance {
            identifiers: format!("/{}", sheet.identifier),
            sheet,
            file,
            folder: path.parent().unwrap_or(Path::new("")).to_owned(),
            path: "/".to_owned(),
            depth: 0,
            is_excluded: false,
            above: None,
        })
    }

    fn add(
        &mut self,
        path: PathBuf,
        identity: PathBuf,
        text: String,
        reports: &mut Reports,
    ) -> Option<(Rc<Sheet>, u32)> {
        let read = Sheet::read(&text);
        let file = reports.add_file(path, text);
        let sheet = match read {
            Ok(sheet) => Some((Rc::new(sheet), file)),
            Err(Refused { reason, message, place }) => {
                let code = match reason {
                    Reason::Damaged => code::DAMAGED,
                    Reason::Version => code::WRONG_VERSION,
                };
                reports.push(Diagnostic::error(code, message, Reports::span(file, &place)));
                None
            }
        };
        self.known.insert(identity, sheet.clone());
        sheet
    }

    /// The sheet number `index` on the sheet `above` of `instances`.
    pub(crate) fn below(
        &mut self,
        instances: &[Instance],
        above: usize,
        index: usize,
        reports: &mut Reports,
    ) -> Option<Instance> {
        let outer = &instances[above];
        let symbol = &outer.sheet.sheets[index];
        let span = Reports::span(outer.file, &symbol.place);
        let name = format!("{}{}", outer.path, symbol.name);
        let too_large = |what: String| Diagnostic::error(code::TOO_LARGE, what, span);
        if instances.len() == MOST_SHEETS || outer.depth == DEEPEST {
            reports.push(too_large(format!(
                "the drawing has more than {MOST_SHEETS} sheets, or more than {DEEPEST} inside each \
                 other"
            )));
            return None;
        }
        let identifiers = format!("{}/{}", outer.identifiers, symbol.identifier);
        if name.len().max(identifiers.len()) > LONGEST_PATH {
            let message = "the names of the sheets around this one are too long";
            reports.push(too_large(message.to_owned()));
            return None;
        }
        let path = outer.folder.join(symbol.file.replace('\\', "/"));
        let (sheet, file) = match self.files.locate(&path).map(|identity| {
            let known = self.known.get(&identity).cloned();
            (identity, known)
        }) {
            Ok((_, Some(known))) => known?,
            Ok((identity, None)) => match self.files.read(&identity) {
                Ok(text) => self.add(path.clone(), identity, text, reports)?,
                Err(error) => {
                    reports.push(missing(&name, &path, &error, span));
                    return None;
                }
            },
            Err(error) => {
                reports.push(missing(&name, &path, &error, span));
                return None;
            }
        };
        let mut place = Some(above);
        while let Some(index) = place {
            if instances[index].file == file {
                let message = format!("the sheet `{name}` contains itself: `{}`", symbol.file);
                reports.push(too_large(message));
                return None;
            }
            place = instances[index].above.map(|(above, _)| above);
        }
        self.items += count(&sheet);
        if self.items > MOST_ITEMS {
            reports.push(too_large(format!("the drawing has more than {MOST_ITEMS} parts")));
            return None;
        }
        Some(Instance {
            sheet,
            file,
            folder: path.parent().unwrap_or(Path::new("")).to_owned(),
            identifiers,
            path: format!("{name}/"),
            depth: outer.depth + 1,
            is_excluded: outer.is_excluded || symbol.is_excluded,
            above: Some((above, index)),
        })
    }
}

fn missing(name: &str, path: &Path, error: &str, span: ohmic_base::Span) -> Diagnostic {
    let message = format!("the sheet `{name}` cannot be read from `{}`: {error}", path.display());
    Diagnostic::error(code::MISSING_SHEET, message, span)
}
