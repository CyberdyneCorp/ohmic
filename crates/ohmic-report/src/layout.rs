//! The circuit of a layout, from the bytes of a file.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use ohmic_base::{CancelToken, Diagnostic, SourceId};
use ohmic_extract::{Extraction, Layout, Options, Problem, Rules, extract, unpacked};
use ohmic_session::{SourceFile, decode};

/// A file, or what would be in it.
#[derive(Clone, Debug, Default)]
pub struct Input {
    /// The path, which is also the name in messages.
    pub path: PathBuf,
    /// The content, if the file is not to be read.
    pub content: Option<Vec<u8>>,
}

impl Input {
    /// What is in the file.
    pub fn read(&self) -> Result<Cow<'_, [u8]>, Refusal> {
        if let Some(content) = &self.content {
            return Ok(Cow::Borrowed(content));
        }
        let read = std::fs::read(&self.path).map(Cow::Owned);
        read.map_err(|error| Refusal::File(self.path.clone(), error))
    }

    /// The same as text.
    pub fn text(&self) -> Result<String, Refusal> {
        self.read().map(|bytes| decode(bytes.into_owned()))
    }

    /// The bytes of a layout, or of the netlist of one, which may be compressed with gzip.
    fn unpacked(&self) -> Result<Vec<u8>, Refusal> {
        let bytes =
            unpacked(self.read()?.into_owned()).map_err(|message| self.refused(&message))?;
        if bytes.is_empty() {
            return Err(self.refused("the file is empty, and so neither a layout nor a netlist"));
        }
        if is_named_layout(&self.path) && !Layout::is_layout(&bytes) {
            let message = "by its name it is a layout, but its content is not GDSII or OASIS";
            return Err(self.refused(message));
        }
        Ok(bytes)
    }

    fn refused(&self, message: &str) -> Refusal {
        Refusal::Content(Some(self.path.clone()), message.to_owned())
    }
}

/// Whether the name of a file says that it is a layout.
fn is_named_layout(path: &Path) -> bool {
    let name = path.to_string_lossy().to_lowercase();
    let name = name.strip_suffix(".gz").unwrap_or(&name);
    [".gds", ".gds2", ".gdsii", ".oas", ".oasis"].iter().any(|end| name.ends_with(end))
}

/// What to know about a layout to find its devices.
#[derive(Clone, Debug, Default)]
pub struct Process {
    /// The name of a process that Ohmic knows, or the path of a file with its layers.
    pub name: Option<String>,
    /// Nets whose pieces will be connected outside the cell, such as supplies.
    pub joined: Vec<String>,
    /// What the layers do not tell, such as `mim` with `1p0`.
    pub options: Vec<(String, String)>,
    /// Cells whose inside is not read, by name. `*` stands for any text and `?` for one letter. In a
    /// comparison they are black boxes in both files, also if the layout is a netlist.
    pub black_boxes: Vec<String>,
}

impl Process {
    /// Whether anything is given.
    pub(crate) const fn is_given(&self) -> bool {
        self.name.is_some() || !self.joined.is_empty() || !self.options.is_empty()
    }

    fn rules(&self, watch: &mut Watch<'_>) -> Result<Rules, Refusal> {
        let name = self.name.as_deref().ok_or(Refusal::NoProcess)?;
        let text = match Rules::text_of(&name.to_lowercase()) {
            Some(text) => text.to_owned(),
            None if Path::new(name).exists() => {
                Input { path: name.into(), content: None }.text()?
            }
            None => {
                let message = format!("`{name}` is no file and none of {}", known_processes());
                return Err(Refusal::Message(message));
            }
        };
        Rules::read(SourceId(0), &text, &self.options).map_err(|problems| {
            let sources = [SourceFile { path: name.into(), text: text.into() }];
            watch.tell_all(Subject::Rules, &problems, &sources);
            Refusal::Invalid
        })
    }
}

/// The names of the processes that Ohmic knows, for a message.
#[must_use]
pub fn known_processes() -> String {
    Rules::built_in().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
}

/// Why there is no result.
#[derive(Debug)]
pub enum Refusal {
    /// A file that cannot be read.
    File(PathBuf, std::io::Error),
    /// A request that makes no sense.
    Message(String),
    /// A layout whose content is no good, with its path, or one that does not agree with the schematic
    /// on what a device is.
    Content(Option<PathBuf>, String),
    /// A layout without the name of its process.
    NoProcess,
    /// The input has errors, all of which were told.
    Invalid,
    /// The caller asked to stop.
    Cancelled,
}

/// What a message is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    /// The layout, or the netlist of one.
    Layout,
    /// The schematic.
    Schematic,
    /// The rules of a process or of a comparison.
    Rules,
}

/// An error or a warning.
#[derive(Clone, Copy, Debug)]
pub enum Note<'a> {
    /// About a place in a text.
    Text(Subject, &'a Diagnostic, &'a [SourceFile]),
    /// About a place in the layout with this path.
    Layout(&'a Path, &'a Problem),
    /// A process, options or nets to join were given for something that is no layout.
    NoLayout,
}

/// How a caller follows the work.
pub struct Watch<'a> {
    /// Stops the work before its next step.
    pub cancel: &'a CancelToken,
    /// Gets the part that is done, from 0 to 1.
    pub progress: &'a mut dyn FnMut(f64),
    /// Gets errors and warnings.
    pub tell: &'a mut dyn FnMut(Note<'_>),
}

impl Watch<'_> {
    pub(crate) fn step(&mut self, done: f64) -> Result<(), Refusal> {
        (self.progress)(done);
        self.cancel.check().map_err(|_| Refusal::Cancelled)
    }

    pub(crate) fn tell_all<'d>(
        &mut self,
        subject: Subject,
        found: impl IntoIterator<Item = &'d Diagnostic>,
        sources: &[SourceFile],
    ) {
        found.into_iter().for_each(|found| (self.tell)(Note::Text(subject, found, sources)));
    }
}

/// A circuit that was found in a layout.
#[derive(Clone, Debug)]
pub struct Extracted {
    /// What was found.
    pub found: Extraction,
    /// The same as a netlist.
    pub netlist: String,
}

/// What a file holds.
pub(crate) enum Content {
    /// A layout, with its circuit and the rules for comparing its devices.
    Layout(Box<Extracted>, String),
    /// Something else, which should be a netlist.
    Netlist(Vec<u8>),
}

/// Finds the circuit in a layout, in `cell` or in the only cell that no other one uses.
pub fn extracted(
    layout: &Input,
    cell: Option<&str>,
    process: &Process,
    watch: &mut Watch<'_>,
) -> Result<Extracted, Refusal> {
    watch.step(0.0)?;
    let bytes = layout.unpacked()?;
    let rules = process.rules(watch)?;
    let found = circuit(layout, &bytes, cell, (process, &rules), watch)?;
    watch.step(1.0)?;
    Ok(found)
}

/// The same, for a file that may also be a netlist.
pub(crate) fn content(
    layout: &Input,
    cell: Option<&str>,
    process: &Process,
    watch: &mut Watch<'_>,
) -> Result<Content, Refusal> {
    let bytes = layout.unpacked()?;
    if !Layout::is_layout(&bytes) {
        return Ok(Content::Netlist(bytes));
    }
    let rules = process.rules(watch)?;
    let found = circuit(layout, &bytes, cell, (process, &rules), watch)?;
    Ok(Content::Layout(Box::new(found), rules.for_comparison()))
}

fn circuit(
    input: &Input,
    bytes: &[u8],
    cell: Option<&str>,
    (process, rules): (&Process, &Rules),
    watch: &mut Watch<'_>,
) -> Result<Extracted, Refusal> {
    let layout = Layout::read(bytes).map_err(|message| input.refused(&message))?;
    watch.step(0.1)?;
    let options = Options {
        cell: cell.map(str::to_owned),
        joined: process.joined.clone(),
        black_boxes: process.black_boxes.clone(),
    };
    let found = extract(&layout, rules, &options);
    let problems = match &found {
        Ok(found) => &found.warnings,
        Err(problems) => problems,
    };
    problems.iter().for_each(|problem| (watch.tell)(Note::Layout(&input.path, problem)));
    let found = found.map_err(|_| Refusal::Invalid)?;
    let note = format!("`{}` of {}, by ohmic extract", found.cell, input.path.display());
    let netlist = found.netlist(&note);
    Ok(Extracted { found, netlist })
}
