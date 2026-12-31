#![doc = include_str!("../README.md")]
//!
//! [`read`] makes a [`Netlist`] of the first sheet of a drawing. The other files come from
//! [`Files`], so a program decides what a drawing may reach.

mod chip;
pub mod code;
mod device;
mod hierarchy;
mod library;
mod names;
mod nets;
mod part;
mod project;
mod report;
mod sexpr;
mod sheet;
mod source;
mod spice;
mod statement;
mod symbols;
mod turn;
mod value;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ohmic_base::{Diagnostic, Dialect, SourceId, Span};

pub use crate::report::Files;

use crate::hierarchy::{Instance, Library};
use crate::nets::{Doubt, DoubtKind, Finding, Names, Nets, Wired};
use crate::project::Project;
use crate::report::Reports;
use crate::statement::Meaning;

/// The part of a drawing that lines of the netlist come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The bytes of the lines.
    pub lines: Range<u32>,
    /// Such as ``the symbol `R1` on the sheet `/` ``.
    pub name: String,
    /// Where it is in the files.
    pub span: Span,
}

/// The netlist of a drawing.
#[derive(Clone, Debug, Default)]
pub struct Netlist {
    /// The netlist, also if there are errors: then parts are missing.
    pub text: String,
    /// Where its lines come from, in their order.
    pub origins: Vec<Origin>,
    /// The files of the drawing. The first one has the [`SourceId`] 1 in the diagnostics.
    pub files: Vec<(PathBuf, String)>,
    /// What cannot be simulated, and what is odd.
    pub diagnostics: Vec<Diagnostic>,
    /// The program whose models the project asks for.
    pub dialect: Option<Dialect>,
}

/// Whether a file is a schematic of KiCad by its name.
#[must_use]
pub fn is_schematic(path: &Path) -> bool {
    path.extension().is_some_and(|end| end.eq_ignore_ascii_case("kicad_sch"))
}

/// Makes the netlist of the drawing whose first sheet is `text`, which came from `path`.
///
/// Libraries are named as in the drawing, from the folder of `path`, or with `is_absolute` by
/// their whole path, for a netlist that goes to another folder.
///
/// ```
/// use std::path::{Path, PathBuf};
///
/// #[derive(Debug)]
/// struct NoFiles;
///
/// impl ohmic_kicad::Files for NoFiles {
///     fn locate(&self, _: &Path) -> Result<PathBuf, String> {
///         Err("there are no files here".to_owned())
///     }
///     fn read(&self, _: &Path) -> Result<String, String> {
///         Err("there are no files here".to_owned())
///     }
///     fn variable(&self, _: &str) -> Option<String> {
///         None
///     }
/// }
///
/// let drawing = r#"(kicad_sch (version 20250114) (uuid "a")
///   (text ".op" (at 0 0 0)))"#;
/// let netlist = ohmic_kicad::read("board.kicad_sch".as_ref(), drawing.to_owned(), &NoFiles, false);
/// assert_eq!(netlist.text, ".title KiCad schematic\n.op\n.end\n");
/// assert!(netlist.diagnostics.is_empty());
/// ```
#[must_use]
pub fn read(path: &Path, text: String, files: &dyn Files, is_absolute: bool) -> Netlist {
    let mut reader = Reader::new(path, text, files);
    let mut writer = Writer::default();
    writer.text.push_str(".title KiCad schematic\n");
    // Whoever reads the netlist without the project needs to know it, too.
    if let Some(dialect) = reader.project.dialect.filter(|dialect| !dialect.is_ngspice()) {
        writer.text += &format!(".options dialect={}\n", dialect.name());
    }
    reader.libraries_and_parts(path, files, is_absolute, &mut writer);
    writer.text.push_str(".end\n");
    Netlist {
        text: writer.text,
        origins: writer.origins,
        files: reader.reports.files,
        diagnostics: reader.reports.list,
        dialect: reader.project.dialect,
    }
}

/// The pins that are connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    /// The name as KiCad shows it, such as `/power/VCC` or `Net-(R1-Pad2)`.
    pub name: String,
    /// The references of the symbols and the numbers of the pins, both in their order.
    pub pins: Vec<(String, String)>,
}

/// All that a drawing connects.
#[derive(Clone, Debug, Default)]
pub struct Connections {
    /// The nets, in the order of their names.
    pub nets: Vec<Net>,
    /// The files of the drawing. The first one has the [`SourceId`] 1 in the diagnostics.
    pub files: Vec<(PathBuf, String)>,
    /// Where `KiCad` may connect something else, and what is odd.
    pub diagnostics: Vec<Diagnostic>,
}

/// The nets of a drawing with all its symbols, also those without a model.
///
/// # Errors
///
/// Returns the files and what is wrong with them if the drawing cannot be read as a whole.
pub fn nets(path: &Path, text: String, files: &dyn Files) -> Result<Connections, Box<Netlist>> {
    let mut reader = Reader::new(path, text, files);
    let is_error = |found: &Diagnostic| found.severity == ohmic_base::Severity::Error;
    if reader.reports.list.iter().any(is_error) {
        let Reports { files, list, .. } = reader.reports;
        return Err(Box::new(Netlist { files, diagnostics: list, ..Netlist::default() }));
    }
    let names = reader.names();
    let nets = symbols::nets(&reader.instances, &reader.wired, &names);
    let Reports { files, list, .. } = reader.reports;
    Ok(Connections { nets, files, diagnostics: list })
}

/// The files that the sheets in a drawing name, such as `power.kicad_sch`. A text that is no
/// drawing has none.
#[must_use]
pub fn sheet_files(text: &str) -> Vec<String> {
    let Ok(tree) = sexpr::Tree::read(text) else { return Vec::new() };
    let fields = tree.root().lists("sheet").flat_map(|sheet| sheet.lists("property"));
    let files = fields.filter(|field| {
        field.value(0).is_some_and(|name| matches!(&*name, "Sheetfile" | "Sheet file"))
    });
    files.filter_map(|field| Some(field.value(1)?.into_owned())).collect()
}

/// The project beside the drawing. Without one there are no variables.
fn project_of(path: &Path, files: &dyn Files, reports: &mut Reports) -> Project {
    let path = path.with_extension("kicad_pro");
    let Ok(text) = files.locate(&path).and_then(|identity| files.read(&identity)) else {
        return Project::default();
    };
    Project::read(&text).unwrap_or_else(|error| {
        let message = format!("the project `{}` cannot be read: {error}", path.display());
        reports.push(Diagnostic::warning(code::BAD_PROJECT, message, start()));
        Project::default()
    })
}

const fn start() -> Span {
    Span::new(SourceId(1), 0, 0)
}

struct Reader {
    reports: Reports,
    nets: Nets,
    /// Short names of buses, from all sheets.
    aliases: HashMap<String, Vec<String>>,
    project: Project,
    instances: Vec<Instance>,
    /// What each of the instances has.
    wired: Vec<Wired>,
}

/// The netlist so far.
#[derive(Default)]
struct Writer {
    text: String,
    origins: Vec<Origin>,
}

impl Writer {
    fn add(&mut self, lines: &[String], name: String, span: Span) {
        let start = self.text.len() as u32;
        for line in lines {
            // A field can have several lines, an element has one.
            self.text += &line.replace(['\n', '\r'], " ");
            self.text.push('\n');
        }
        self.origins.push(Origin { lines: start..self.text.len() as u32, name, span });
    }
}

impl Reader {
    /// Reads and connects a drawing.
    fn new(path: &Path, text: String, files: &dyn Files) -> Self {
        let mut reports = Reports::default();
        let project = project_of(path, files, &mut reports);
        let mut reader = Self {
            reports,
            nets: Nets::default(),
            aliases: HashMap::new(),
            project,
            instances: Vec::new(),
            wired: Vec::new(),
        };
        reader.sheets(path, text, files);
        reader
    }

    /// Reads and connects all sheets.
    fn sheets(&mut self, path: &Path, text: String, files: &dyn Files) {
        let mut library = Library::new(files);
        let Some(first) = library.first(path, text, &mut self.reports) else { return };
        self.instances.push(first);
        let mut index = 0;
        while index < self.instances.len() {
            let sheet = Rc::clone(&self.instances[index].sheet);
            for (name, members) in &sheet.aliases {
                self.aliases.entry(name.clone()).or_insert_with(|| members.clone());
            }
            for number in 0..sheet.sheets.len() {
                let found = library.below(&self.instances, index, number, &mut self.reports);
                self.instances.extend(found);
            }
            index += 1;
        }
        // A sheet comes after the one that it is on.
        for instance in &self.instances {
            let ports = instance.above.map(|(above, number)| &self.wired[above].ports[number]);
            let variables = &self.project.variables;
            let wired = self.nets.connect(instance, ports, &self.aliases, variables);
            self.wired.push(wired);
            if self.nets.is_exhausted() {
                break;
            }
        }
        if self.nets.is_exhausted() {
            let message =
                "the drawing has too many pins, signals of buses, or lines on top of each other";
            self.reports.push(Diagnostic::error(code::TOO_LARGE, message, start()));
        }
    }

    fn libraries_and_parts(
        &mut self,
        path: &Path,
        files: &dyn Files,
        is_absolute: bool,
        writer: &mut Writer,
    ) {
        self.findings();
        let folder = path.parent().unwrap_or(Path::new("")).to_owned();
        let names = self.names();
        let mut libraries = library::Folder::new(files, folder.clone(), is_absolute);
        let parts = symbols::parts(
            &self.instances,
            &self.wired,
            &names,
            &self.project.variables,
            &mut self.reports,
        );
        let mut done = Vec::new();
        let mut included = HashSet::new();
        for (part, place) in &parts {
            match part.lines(&mut libraries) {
                Ok(lines) => {
                    for warning in &lines.warnings {
                        let message = format!("{}: {warning}", place.name);
                        self.reports.push(Diagnostic::warning(code::IGNORED, message, place.span));
                    }
                    if let Some(library) = &lines.library
                        && included.insert(library.clone())
                    {
                        let include = format!(".include \"{library}\"");
                        writer.add(&[include], place.name.clone(), place.span);
                    }
                    done.push((lines.lines, place));
                }
                Err(trouble) => {
                    let message = format!("{}: {}", place.name, trouble.message);
                    let mut problem = Diagnostic::error(trouble.code, message, place.span);
                    problem.help = trouble.help;
                    self.reports.push(problem);
                }
            }
        }
        self.statements(&folder, files, writer);
        for (lines, place) in done {
            writer.add(&lines, place.name.clone(), place.span);
        }
    }

    /// The nets of all nodes, with a report of what `KiCad` may connect in another way.
    fn names(&mut self) -> Names {
        let names = std::mem::take(&mut self.nets).finish();
        self.doubts(&names.doubts);
        names
    }

    /// Reports nets with two names that KiCad may connect in another way.
    fn doubts(&mut self, doubts: &[Doubt]) {
        for Doubt { sheet, place, net, other, kind } in doubts {
            let instance = &self.instances[*sheet];
            let (path, span) = (&instance.path, Reports::span(instance.file, place));
            let consequence = match kind {
                DoubtKind::Pin => {
                    "KiCad may also connect the pin of a sheet with this name there; the simulation does not"
                }
                DoubtKind::Global => {
                    "KiCad may also connect the net with this name on all sheets; the simulation does not"
                }
                DoubtKind::Division => {
                    "KiCad may leave apart what only this second name connects; the simulation connects it"
                }
                DoubtKind::Bus => {
                    "KiCad may leave apart what a bus connects with it; the simulation connects it"
                }
                DoubtKind::Overlap => {
                    let message = format!(
                        "the buses at the pins `{net}` and `{other}` on the sheet `{path}` have no \
                         labels, but signals with the same names. KiCad may connect one of them to \
                         the labels of the sheet; the simulation does not"
                    );
                    let found = Diagnostic::warning(code::TWO_NAMES, message, span);
                    self.reports.push(found.with_help("give each bus a label"));
                    continue;
                }
            };
            // A label with the text of the global name: only the sheet tells them apart.
            let sheet = if net == other { path.as_str() } else { "" };
            let message = format!(
                "the net `{net}` has the name `{sheet}{other}` as well on the sheet `{path}`. {consequence}"
            );
            let found = Diagnostic::warning(code::TWO_NAMES, message, span);
            self.reports.push(found.with_help("give the net one name on all sheets"));
        }
    }

    /// Reports what the sheets have that connects nothing.
    fn findings(&mut self) {
        for (instance, wired) in self.instances.iter().zip(&mut self.wired) {
            for (finding, place) in std::mem::take(&mut wired.findings) {
                let span = Reports::span(instance.file, &place);
                let sheet = &instance.path;
                self.reports.push(match finding {
                    Finding::Junction => Diagnostic::warning(
                        code::NOT_CONNECTED,
                        format!(
                            "a junction on the sheet `{sheet}` is on the middle of two wires, which \
                             it does not connect"
                        ),
                        span,
                    )
                    .with_help("end one of the wires at the junction, as KiCad does when it is drawn"),
                    Finding::BusOnWire(name) => Diagnostic::error(
                        code::BAD_BUS,
                        format!("the label `{name}` on the sheet `{sheet}` names a bus, but is on a wire"),
                        span,
                    )
                    .with_help("draw a bus there, or write `{brace}` for the sign `{` in a name"),
                });
            }
        }
    }

    /// The texts of all sheets that are statements, and the analyses of the workbook if the
    /// drawing has none.
    fn statements(&mut self, folder: &Path, files: &dyn Files, writer: &mut Writer) {
        let mut has_analysis = false;
        let mut seen = HashSet::new();
        for instance in self.instances.iter().filter(|instance| !instance.is_excluded) {
            // A statement holds for the whole circuit, however often its sheet is used.
            if !seen.insert(instance.file) {
                continue;
            }
            for text in &instance.sheet.texts {
                let span = Reports::span(instance.file, &text.place);
                let name = format!("a text on the sheet `{}`", instance.path);
                let lines = names::with_variables(&text.text, &self.project.variables);
                match statement::meaning(&lines) {
                    Meaning::Note => {}
                    Meaning::Unknown => {
                        let mut dotted =
                            lines.lines().filter(|line| line.trim_start().starts_with('.'));
                        let message = format!(
                            "{name} is no statement that Ohmic knows, so it counts as a note: `{}`",
                            dotted.next().unwrap_or_default()
                        );
                        let help = "a statement begins with its dot, without a space before it, as in KiCad";
                        let found = Diagnostic::warning(code::IGNORED, message, span);
                        self.reports.push(found.with_help(help));
                    }
                    Meaning::Statements => {
                        has_analysis |= statement::has_analysis(&lines);
                        let is_end = |line: &&str| line.trim().eq_ignore_ascii_case(".end");
                        let lines = lines.lines().filter(|line| !is_end(line)).map(str::to_owned);
                        writer.add(&lines.collect::<Vec<_>>(), name, span);
                    }
                }
            }
        }
        if !has_analysis && let Some(workbook) = &self.project.workbook {
            let path = folder.join(workbook);
            let text = files.locate(&path).and_then(|identity| files.read(&identity));
            match text.and_then(|text| project::analyses(&text)) {
                Ok(lines) => writer.add(&lines, format!("the workbook `{workbook}`"), start()),
                Err(error) => {
                    let message = format!("the workbook `{workbook}` cannot be read: {error}");
                    self.reports.push(Diagnostic::warning(code::BAD_PROJECT, message, start()));
                }
            }
        }
    }
}
