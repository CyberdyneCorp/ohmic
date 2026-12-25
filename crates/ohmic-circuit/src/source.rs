//! Reads the netlist with its includes and library sections.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use ohmic_base::{Diagnostic, SourceId, Span};
use ohmic_syntax::{Card, split_cards};

use crate::SourceFile;
use crate::code;
use crate::outside::Request;
use crate::report::Reports;

/// Longest chain of files that include each other.
const MAX_DEPTH: usize = 64;
/// Most include statements that are followed, repetitions counted.
const MAX_INCLUDES: usize = 100_000;
/// Most statements in total, repetitions counted.
const MAX_CARDS: usize = 5_000_000;
/// Largest file in bytes. This also keeps positions within 32 bits.
const MAX_BYTES: u64 = 256 << 20;

/// Every source that was read, and the statements in the order that includes
/// put them.
pub(crate) struct Sources {
    pub(crate) files: Vec<SourceFile>,
    pub(crate) title: String,
    /// The lines of every `.control` block, in the order the files are read.
    pub(crate) script: Vec<(String, Span)>,
    /// Files with compiled models, in the order of their statements.
    pub(crate) libraries: Vec<Request>,
    contents: Vec<Contents>,
    order: Vec<(usize, usize)>,
}

impl Sources {
    /// The statements in order.
    pub(crate) fn cards(&self) -> impl Iterator<Item = &Card> {
        self.order.iter().map(|&(file, card)| &self.contents[file].cards[card])
    }

    /// Reads a file that is named relative to the folder of the main netlist.
    pub(crate) fn read_beside(&self, name: &str) -> Result<String, String> {
        let folder = self.files.first().and_then(|main| main.path.parent());
        let path = folder.unwrap_or(Path::new("")).join(name);
        std::fs::read_to_string(&path).map_err(|error| error.to_string())
    }

    /// Adds statements that a script gave, as if they ended the netlist.
    pub(crate) fn append(&mut self, statements: &[String], reports: &mut Reports) {
        let file = self.files.len();
        let text = statements.join("\n");
        let split = split_cards(SourceId(file as u32), &text, false);
        split.diagnostics.into_iter().for_each(|diagnostic| reports.push(diagnostic));
        self.order.extend((0..split.cards.len()).map(|card| (file, card)));
        self.contents.push(Contents { cards: split.cards, sections: Vec::new() });
        self.files.push(SourceFile { path: PathBuf::from("<script>"), text });
    }

    /// Drops the statements that ask for an analysis.
    pub(crate) fn remove_analyses(&mut self) {
        let contents = &self.contents;
        self.order.retain(|&(file, card)| {
            let keyword = contents[file].cards[card].keyword();
            !matches!(
                keyword.as_str(),
                ".op"
                    | ".dc"
                    | ".tran"
                    | ".ac"
                    | ".noise"
                    | ".tf"
                    | ".sens"
                    | ".pz"
                    | ".sp"
                    | ".disto"
            )
        });
    }

    /// Whether the netlist asks for results to be shown, which makes ngspice
    /// run its analyses even after a script.
    pub(crate) fn shows_results(&self) -> bool {
        const SHOWING: [&str; 8] =
            [".print", ".plot", ".meas", ".measure", ".four", ".fourier", ".op", ".tf"];
        self.cards().any(|card| SHOWING.contains(&card.keyword().as_str()))
    }
}

/// The statements of one file.
#[derive(Default)]
struct Contents {
    cards: Vec<Card>,
    sections: Vec<Section>,
}

/// `.lib name` to `.endl`, by card index. The range leaves out both.
struct Section {
    name: String,
    body: Range<usize>,
}

/// Reads `text`, which came from `path`, and everything it includes.
pub(crate) fn read(path: PathBuf, text: String, reports: &mut Reports) -> Sources {
    let mut reader = Reader {
        reports,
        sources: Sources {
            files: Vec::new(),
            title: String::new(),
            script: Vec::new(),
            libraries: Vec::new(),
            contents: Vec::new(),
            order: Vec::new(),
        },
        known: HashMap::new(),
        open: Vec::new(),
        includes: 0,
    };
    // Typed-in text may have no file, but a real one can include itself.
    let identity = path.canonicalize().unwrap_or_else(|_| path.clone());
    if text.len() as u64 > MAX_BYTES {
        let span = Span::new(SourceId(0), 0, 0);
        reader.reports.push(too_large(&path, span));
        reader.sources.files.push(SourceFile { path, text: String::new() });
        return reader.sources;
    }
    let main = reader.add(path, identity, text, true);
    reader.expand(main, None);
    reader.sources
}

struct Reader<'a> {
    reports: &'a mut Reports,
    sources: Sources,
    /// Files already read, by canonical path.
    known: HashMap<PathBuf, usize>,
    /// The files and sections being expanded.
    open: Vec<(usize, Option<String>)>,
    includes: usize,
}

impl Reader<'_> {
    fn add(&mut self, path: PathBuf, identity: PathBuf, text: String, is_main: bool) -> usize {
        let index = self.sources.files.len();
        let split = split_cards(SourceId(index as u32), &text, is_main);
        split.diagnostics.into_iter().for_each(|diagnostic| self.reports.push(diagnostic));
        if is_main {
            self.sources.title = split.title;
        }
        self.sources.script.extend(split.script);
        let sections = self.find_sections(&split.cards);
        self.sources.contents.push(Contents { cards: split.cards, sections });
        self.sources.files.push(SourceFile { path, text });
        self.known.insert(identity, index);
        index
    }

    fn find_sections(&mut self, cards: &[Card]) -> Vec<Section> {
        let mut sections: Vec<Section> = Vec::new();
        let mut open: Option<(String, usize)> = None;
        for (index, card) in cards.iter().enumerate() {
            match card.keyword().as_str() {
                ".lib" => {
                    let Ok([name]) = <[Argument; 1]>::try_from(arguments(card)) else { continue };
                    if open.is_some() {
                        let message = "this section starts inside another one";
                        self.error(code::BAD_INCLUDE, message, card.whole());
                        continue;
                    }
                    open = Some((name.text.to_ascii_lowercase(), index));
                }
                ".endl" => match open.take() {
                    Some((name, start)) => {
                        sections.push(Section { name, body: start + 1..index });
                    }
                    None => {
                        let message = "`.endl` has no matching `.lib`";
                        self.error(code::BAD_INCLUDE, message, card.whole());
                    }
                },
                _ => {}
            }
        }
        if let Some((name, start)) = open {
            let message = format!("the library section `{name}` has no `.endl`");
            let diagnostic = Diagnostic::error(code::BAD_INCLUDE, message, cards[start].whole());
            self.reports.push(
                diagnostic
                    .with_help("to read a whole file, use `.include`; `.lib` needs a section"),
            );
            sections.push(Section { name, body: start + 1..cards.len() });
        }
        sections
    }

    /// Adds the statements of a file, or of one of its sections, to the order.
    fn expand(&mut self, file: usize, section: Option<String>) {
        let ranges = match &section {
            Some(name) => self.sources.contents[file]
                .sections
                .iter()
                .filter(|section| section.name == *name)
                .map(|section| section.body.clone())
                .collect(),
            None => self.outside_sections(file),
        };
        self.open.push((file, section));
        for index in ranges.into_iter().flatten() {
            let keyword = self.sources.contents[file].cards[index].keyword();
            match keyword.as_str() {
                ".include" | ".inc" | ".incl" => self.include(file, index, false),
                ".lib" => self.include(file, index, true),
                ".osdi" | ".pre_osdi" => self.library(file, index),
                _ if self.sources.order.len() == MAX_CARDS => {
                    let span = self.sources.contents[file].cards[index].whole();
                    let message = format!("includes give more than {MAX_CARDS} statements");
                    self.error(code::INCLUDE_LIMIT, &message, span);
                    break;
                }
                _ => self.sources.order.push((file, index)),
            }
        }
        self.open.pop();
    }

    fn outside_sections(&mut self, file: usize) -> Vec<Range<usize>> {
        let contents = &self.sources.contents[file];
        let mut ranges = Vec::new();
        let mut start = 0;
        for section in &contents.sections {
            ranges.push(start..section.body.start - 1);
            start = section.body.end + 1;
        }
        ranges.push(start.min(contents.cards.len())..contents.cards.len());
        if let Some(section) = contents.sections.first() {
            let message = "the library sections of this file are not read here";
            let span = contents.cards[section.body.start - 1].whole();
            self.reports.push(
                Diagnostic::warning(code::SECTIONS_SKIPPED, message, span)
                    .with_help("read a section with `.lib file section`"),
            );
        }
        ranges
    }

    /// Follows the `.include` or `.lib` at `index` of `file`.
    fn include(&mut self, file: usize, index: usize, needs_section: bool) {
        let card = &self.sources.contents[file].cards[index];
        let (whole, found) = (card.whole(), arguments(card));
        let (path, section) = match (&found[..], needs_section) {
            ([path], false) => (path, None),
            ([path, section], true) => (path, Some(section)),
            _ => {
                let expected =
                    if needs_section { "`.lib file section`" } else { "`.include file`" };
                let message = format!("expected {expected}; put quotes around a name with spaces");
                return self.error(code::BAD_INCLUDE, &message, whole);
            }
        };
        self.includes += 1;
        if self.open.len() == MAX_DEPTH || self.includes > MAX_INCLUDES {
            let message = "includes nest too deeply or are too many";
            return self.error(code::INCLUDE_LIMIT, message, whole);
        }
        let Some(target) = self.open_file(file, path) else { return };
        let name = section.map(|section| section.text.to_ascii_lowercase());
        if let (Some(name), Some(section)) = (&name, section)
            && !self.sources.contents[target].sections.iter().any(|known| known.name == *name)
        {
            return self.unknown_section(target, section);
        }
        let entry = (target, name);
        if self.open.contains(&entry) {
            let shown = self.sources.files[target].path.display();
            let message = format!("`{shown}` includes itself, directly or through other files");
            return self.error(code::INCLUDE_CYCLE, &message, path.span);
        }
        self.expand(target, entry.1);
    }

    fn unknown_section(&mut self, target: usize, section: &Argument) {
        let shown = self.sources.files[target].path.display();
        let message = format!("`{shown}` has no section `{}`", section.text);
        let known: Vec<&str> = self.sources.contents[target]
            .sections
            .iter()
            .map(|known| known.name.as_str())
            .collect();
        let help = if known.is_empty() {
            "it has no sections; read it with `.include`".to_owned()
        } else {
            format!("its sections are: {}", known.join(", "))
        };
        self.reports
            .push(Diagnostic::error(code::UNKNOWN_SECTION, message, section.span).with_help(help));
    }

    /// Takes note of `.osdi file ...`. Like an include, it does not depend on
    /// the `.if` or `.subckt` around it.
    fn library(&mut self, file: usize, index: usize) {
        let card = &self.sources.contents[file].cards[index];
        let (whole, names) = (card.whole(), arguments(card));
        if names.is_empty() {
            return self.error(code::BAD_INCLUDE, "expected `.osdi file`", whole);
        }
        for name in names {
            let path = self.folder(file).join(&name.text);
            self.sources.libraries.push(Request { path, span: name.span });
        }
    }

    /// Where relative paths in `file` start.
    fn folder(&self, file: usize) -> &Path {
        self.sources.files[file].path.parent().unwrap_or(Path::new(""))
    }

    /// Finds or reads the file that `argument` names inside `file`.
    fn open_file(&mut self, file: usize, argument: &Argument) -> Option<usize> {
        let path = self.folder(file).join(&argument.text);
        match read_file(&path) {
            Ok(File::Known(identity)) if self.known.contains_key(&identity) => {
                self.known.get(&identity).copied()
            }
            Ok(File::Known(identity)) => match std::fs::read(&identity) {
                Ok(bytes) => {
                    // Old libraries use other encodings in their comments.
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    Some(self.add(path, identity, text, false))
                }
                Err(error) => self.unreadable(&path, &error.to_string(), argument.span),
            },
            Ok(File::TooLarge) => {
                self.reports.push(too_large(&path, argument.span));
                None
            }
            Err(error) => self.unreadable(&path, &error.to_string(), argument.span),
        }
    }

    fn unreadable(&mut self, path: &Path, error: &str, span: Span) -> Option<usize> {
        let message = format!("cannot read `{}`: {error}", path.display());
        self.error(code::UNREADABLE, &message, span);
        None
    }

    fn error(&mut self, code: &'static str, message: &str, span: Span) {
        self.reports.push(Diagnostic::error(code, message, span));
    }
}

enum File {
    /// An ordinary file, by canonical path.
    Known(PathBuf),
    TooLarge,
}

/// Checks a file before reading it: a device such as `/dev/zero` never ends.
fn read_file(path: &Path) -> std::io::Result<File> {
    let identity = path.canonicalize()?;
    let data = identity.metadata()?;
    if !data.is_file() {
        return Err(std::io::Error::other("it is not an ordinary file"));
    }
    Ok(if data.len() > MAX_BYTES { File::TooLarge } else { File::Known(identity) })
}

fn too_large(path: &Path, span: Span) -> Diagnostic {
    let message = format!("`{}` is larger than {} MiB", path.display(), MAX_BYTES >> 20);
    Diagnostic::error(code::INCLUDE_LIMIT, message, span)
}

/// A file or section name.
struct Argument {
    text: String,
    span: Span,
}

/// The words after the keyword. File names may be quoted and keep their case.
fn arguments(card: &Card) -> Vec<Argument> {
    let text = card.text();
    let mut at = text.find(char::is_whitespace).unwrap_or(text.len());
    let mut found = Vec::new();
    loop {
        at += text[at..].len() - text[at..].trim_start().len();
        let rest = &text[at..];
        let Some(first) = rest.chars().next() else { return found };
        let quoted = matches!(first, '"' | '\'')
            .then(|| rest[1..].find(first))
            .flatten()
            .map(|length| (at + 1..at + 1 + length, at + length + 2));
        let (inside, end) = quoted.unwrap_or_else(|| {
            let end = at + rest.find(char::is_whitespace).unwrap_or(rest.len());
            (at..end, end)
        });
        found.push(Argument { text: text[inside.clone()].to_owned(), span: card.span(inside) });
        at = end;
    }
}
