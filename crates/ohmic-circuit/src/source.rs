//! Reads the netlist with its includes and library sections.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, SourceId, Span};
use ohmic_device::outside::{self, ModelLibrary};
use ohmic_parasitics::Corner;
use ohmic_syntax::{Card, split_cards};

use crate::SourceFile;
use crate::alter::{Block, Place};
use crate::chips::{self, Chips};
use crate::code;
use crate::compiled::{self, compiled_models, source_of};
use crate::context::{LoadContext, LoadLimits, MAX_BYTES, with_variables};
use crate::early::{self, Early};
use crate::lay::Extracted;
use crate::model::is_built_in;
use crate::modules::{ModuleFile, is_digital, is_mixed};
use crate::outside::ModelFile;
use crate::report::Reports;
use crate::schematic;
use crate::verilog;

/// Longest chain of files that include each other.
const MAX_DEPTH: usize = 64;
/// Most `.alter` blocks. Each one compiles the netlist again before it runs.
const MAX_ALTERATIONS: usize = 1000;

/// Every source that was read, and the statements in the order that includes
/// put them.
pub(crate) struct Sources {
    pub(crate) files: Vec<SourceFile>,
    /// See [`Loaded::notes`](crate::Loaded::notes).
    pub(crate) notes: Vec<String>,
    pub(crate) title: String,
    /// Whether the netlist starts as those of KiCad do.
    pub(crate) is_from_kicad: bool,
    /// The lines of every `.control` block, in the order the files are read.
    pub(crate) script: Vec<(String, Span)>,
    /// The files with models, in the order of their statements.
    pub(crate) libraries: Vec<ModelFile>,
    /// The files with digital Verilog.
    pub(crate) modules: Vec<ModuleFile>,
    /// The files with the parasitics of a layout.
    pub(crate) parasitics: Vec<Extracted>,
    /// The IBIS files of buffers.
    pub(crate) chips: Chips,
    /// The sections that `.lib` statements outside of libraries name, as written.
    pub(crate) sections: Vec<String>,
    contents: Vec<Contents>,
    order: Vec<Place>,
    /// The `.alter` blocks of HSPICE.
    blocks: Vec<Block>,
    pub(crate) context: LoadContext,
    pub(crate) dialect: Dialect,
    /// What scripts set before.
    pub(crate) early: Early,
}

/// Counts how much code models read again and again. One file can have many
/// names, so its contents tell whether it is known.
pub(crate) struct Repeats {
    known: HashSet<u64>,
    bytes: usize,
    limit: usize,
}

impl Repeats {
    pub(crate) fn new(limits: LoadLimits) -> Self {
        Self { known: HashSet::new(), bytes: 0, limit: limits.repeated_bytes }
    }

    /// Returns the text of a file, unless there have been too many.
    pub(crate) fn count(&mut self, text: String) -> Result<String, String> {
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        if !self.known.insert(hasher.finish()) {
            self.bytes = self.bytes.saturating_add(text.len());
        }
        if self.bytes <= self.limit {
            return Ok(text);
        }
        Err(format!(
            "code models read the same files too often; beyond the first time that may be {} bytes \
             in all",
            self.limit
        ))
    }
}

impl Sources {
    /// The statements in order.
    pub(crate) fn cards(&self) -> impl Iterator<Item = &Card> {
        self.order.iter().map(|place| card(&self.contents, place))
    }

    /// Frees the statements once they have been taken apart. They take as much memory as the text.
    pub(crate) fn forget_statements(&mut self) {
        self.contents = Vec::new();
        self.order = Vec::new();
    }

    /// The titles of the `.alter` blocks.
    pub(crate) fn alterations(&self) -> Vec<String> {
        self.blocks.iter().map(|block| block.title.clone()).collect()
    }

    /// Applies the first `count` blocks of `.alter`, one after the other.
    pub(crate) fn alter(&mut self, count: usize) {
        for block in self.blocks.iter().take(count) {
            if self.context.cancel.check().is_err() {
                // The first expression reports it.
                return;
            }
            block.apply(&mut self.order, |place| card(&self.contents, place));
        }
    }

    /// Reads a file that is named relative to the folder of the main netlist. Also returns
    /// a warning if its name has other letters in upper case.
    pub(crate) fn read_beside(
        &self,
        name: &str,
        context: &LoadContext,
    ) -> Result<(String, Option<String>), String> {
        let path = self.folder().join(name);
        let error = match context.read_text(&path) {
            Ok(text) => return Ok((text, None)),
            Err(error) => error.to_string(),
        };
        let identity = context.files.locate_any_case(&path).ok_or(error)?;
        let text = context.read_text(&identity).map_err(|error| error.to_string())?;
        Ok((text, Some(other_case(name, &identity))))
    }

    /// The folder of the main netlist.
    pub(crate) fn folder(&self) -> &Path {
        self.files.first().and_then(|main| main.path.parent()).unwrap_or(Path::new(""))
    }

    /// Adds statements as if they ended the netlist. `name` says where they come from.
    pub(crate) fn append(&mut self, name: &str, statements: &[String], reports: &mut Reports) {
        let file = self.files.len();
        let text = statements.join("\n");
        let split = split_cards(SourceId(file as u32), &text, false, self.dialect);
        split.diagnostics.into_iter().for_each(|diagnostic| reports.push(diagnostic));
        let places = 0..split.cards.len();
        self.order.extend(places.map(|card| Place { file, card, library: None }));
        self.contents.push(Contents { cards: split.cards, ..Contents::default() });
        self.files.push(SourceFile { path: PathBuf::from(name), text: text.into() });
    }

    /// Drops the statements that ask for an analysis.
    pub(crate) fn remove_analyses(&mut self) {
        let contents = &self.contents;
        self.order.retain(|place| {
            let keyword = card(contents, place).keyword();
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
                    | ".stb"
                    | ".pss"
                    | ".hb"
                    | ".pnoise"
                    | ".loadpull"
                    | ".env"
            )
        });
    }

    /// Whether the netlist asks for results to be shown, which makes ngspice
    /// run its analyses even after a script.
    pub(crate) fn shows_results(&self) -> bool {
        const SHOWING: [&str; 8] =
            [".print", ".plot", ".meas", ".measure", ".four", ".fourier", ".op", ".tf"];
        let is_showing = |keyword: &str| SHOWING.contains(&keyword);
        // `.print/dgtlchg` of PSpice is a `.print`.
        self.cards().any(|card| card.keyword().split('/').next().is_some_and(is_showing))
    }
}

fn card<'a>(contents: &'a [Contents], place: &Place) -> &'a Card {
    &contents[place.file].cards[place.card]
}

/// The statements of one file.
#[derive(Default)]
struct Contents {
    cards: Vec<Card>,
    sections: Vec<Section>,
    /// The lines of its scripts.
    script: Vec<(String, Span)>,
}

/// `.lib name` to `.endl`, by card index. The range leaves out both.
struct Section {
    name: String,
    body: Range<usize>,
}

/// Reads `text`, which came from `path`, and everything it includes, and then `libraries`. `sections`
/// are those of [`Changes`](crate::Changes::sections).
pub(crate) fn read(
    path: PathBuf,
    text: Arc<str>,
    libraries: &[SourceFile],
    sections: &[(String, String)],
    context: &LoadContext,
    reports: &mut Reports,
) -> Sources {
    let is_drawing = schematic::is_schematic(&path) && text.len() as u64 <= MAX_BYTES;
    let (path, text, drawing) = if is_drawing {
        let mut drawing = schematic::netlist(&path, text.to_string(), context, false);
        let text = std::mem::take(&mut drawing.text).into();
        (schematic::name_of_netlist(&path), text, Some(drawing))
    } else {
        (path, text, None)
    };
    let mut reader = Reader {
        reports,
        sources: Sources {
            files: Vec::new(),
            notes: Vec::new(),
            title: String::new(),
            is_from_kicad: false,
            script: Vec::new(),
            libraries: Vec::new(),
            modules: Vec::new(),
            parasitics: Vec::new(),
            chips: Chips::default(),
            sections: Vec::new(),
            contents: Vec::new(),
            order: Vec::new(),
            blocks: Vec::new(),
            context: context.clone(),
            dialect: context
                .dialect
                .or_else(|| written_dialect(&text))
                .or_else(|| drawing.as_ref()?.dialect)
                .unwrap_or(context.usual_dialect),
            early: Early::default(),
        },
        known: HashMap::new(),
        open: Vec::new(),
        includes: 0,
        statements: 0,
        depth: 0,
        calls: Vec::new(),
        library: None,
        replaced: sections,
        compiled: Vec::new(),
    };
    // Typed-in text may have no file, but a real one can include itself.
    let identity = context.files.locate(&path).unwrap_or_else(|_| path.clone());
    if text.len() as u64 > MAX_BYTES {
        let span = Span::new(SourceId(0), 0, 0);
        let message = format!("`{}` is larger than {} MiB", path.display(), MAX_BYTES >> 20);
        reader.reports.push(Diagnostic::error(code::INCLUDE_LIMIT, message, span));
        reader.sources.files.push(SourceFile { path, text: "".into() });
        return reader.sources;
    }
    if let Some(drawing) = &drawing {
        reader.reports.set_origins(drawing.origins.clone());
    }
    let main = reader.add(path, identity, text, true);
    if let Some(drawing) = drawing {
        reader.drawing(drawing);
    }
    reader.expand(main, None);
    libraries.iter().for_each(|library| reader.library(library));
    reader.models_at_hand();
    reader.early_commands();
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
    /// Statements in the netlist and in every `.alter` block.
    statements: usize,
    /// How many `.subckt` and `.if` are open.
    depth: usize,
    /// The file and the section of every `.lib` outside other libraries.
    calls: Vec<(usize, Option<String>)>,
    /// The one being read.
    library: Option<usize>,
    /// Sections to read in place of others.
    replaced: &'a [(String, String)],
    /// The arguments of `.osdi`, and their places.
    compiled: Vec<(String, Span)>,
}

impl Reader<'_> {
    /// Adds the files of a drawing, whose netlist was added before, and what there is to say
    /// about them.
    fn drawing(&mut self, drawing: schematic::Netlist) {
        for file in schematic::sources(drawing.files) {
            self.sources.files.push(file);
            self.sources.contents.push(Contents::default());
        }
        drawing.diagnostics.into_iter().for_each(|diagnostic| self.reports.push(diagnostic));
        // Names can be missing because their symbols are.
        self.reports.ignore_missing_names |= self.reports.has_errors();
    }

    /// Reads what scripts set before the netlist, and adds the bridges that they describe.
    fn early_commands(&mut self) {
        let (mut early, mut texts, problems) = Early::read(&self.sources.script);
        for (message, span) in problems {
            self.error(code::BAD_VALUE, &message, span);
        }
        for family in self.families() {
            for direction in ["in", "out", "inout"] {
                let name = early::bridge_name(Some(&family), direction);
                let file = format!("{}.subcir", early::file_bridge(&family, direction));
                let path = self.sources.folder().join(file);
                if !early.bridges.contains_key(&name)
                    && self.sources.context.files.locate(&path).is_ok()
                {
                    texts.push(early.bridge_from(&family, direction));
                }
            }
        }
        self.sources.early = early;
        for early::Written { name, text } in texts {
            let path = self.sources.folder().join(format!("<{name}>"));
            let file = self.add(path.clone(), path, text, false);
            self.expand(file, None);
        }
    }

    /// The values of `family=name` in the statements.
    fn families(&self) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for card in self.sources.cards() {
            let text = card.text().to_ascii_lowercase();
            for (_, rest) in
                text.match_indices("family").map(|(at, word)| text.split_at(at + word.len()))
            {
                let Some(value) = rest.trim_start().strip_prefix('=') else { continue };
                let is_part = |c: char| c.is_ascii_alphanumeric() || "_-".contains(c);
                let value = value.trim_start().trim_start_matches(['"', '\'']);
                let value = value.split(|c| !is_part(c)).next().unwrap_or_default();
                found.extend((!value.is_empty()).then(|| value.to_owned()));
            }
        }
        found
    }

    fn add(
        &mut self,
        path: PathBuf,
        identity: PathBuf,
        text: impl Into<Arc<str>>,
        is_main: bool,
    ) -> usize {
        let text = text.into();
        let index = self.sources.files.len();
        let split = split_cards(SourceId(index as u32), &text, is_main, self.sources.dialect);
        split.diagnostics.into_iter().for_each(|diagnostic| self.reports.push(diagnostic));
        if is_main {
            self.sources.title = split.title;
            self.sources.is_from_kicad = split.starts_with_title;
        }
        let sections = self.find_sections(&split.cards);
        self.sources.contents.push(Contents { cards: split.cards, sections, script: split.script });
        self.sources.files.push(SourceFile { path, text });
        self.known.insert(identity, index);
        index
    }

    fn find_sections(&mut self, cards: &[Card]) -> Vec<Section> {
        let mut sections: Vec<Section> = Vec::new();
        // `.lib file` reads all of a file in some dialects.
        let has_ends = cards.iter().any(|card| card.keyword() == ".endl");
        if self.sources.dialect.reads_pspice_models() && !has_ends {
            return sections;
        }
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
        let limit = self.sources.context.limits.statements;
        let is_hspice = self.sources.dialect == Dialect::Hspice;
        'ranges: for range in ranges {
            // A section begins behind its `.lib` and ends before its `.endl`.
            let start_of = |index: usize| {
                self.sources.contents[file].cards.get(index).map(|card| card.whole().start)
            };
            let mut done = range.start.checked_sub(1).and_then(start_of).unwrap_or(0);
            let end = start_of(range.end).unwrap_or(u32::MAX);
            for index in range {
                let start = self.sources.contents[file].cards[index].whole().start;
                self.scripts(file, done..start);
                done = start;
                let keyword = self.sources.contents[file].cards[index].keyword();
                match keyword.as_str() {
                    ".include" | ".inc" | ".incl" => self.include(file, index, false),
                    ".lib" => self.include(file, index, true),
                    ".hdl" => self.models(file, index),
                    ".parasitics" => self.parasitics(file, index),
                    ".osdi" | ".pre_osdi" => {
                        let card = &self.sources.contents[file].cards[index];
                        let text = card.text();
                        let names = text.split_once(char::is_whitespace).unwrap_or_default().1;
                        self.compiled.push((names.to_owned(), card.whole()));
                    }
                    ".alter" if is_hspice => self.alteration(file, index),
                    ".del" if is_hspice => self.delete_library(file, index),
                    ".print" | ".plot" | ".save" if !self.sources.blocks.is_empty() => {
                        let message =
                            format!("`{keyword}` cannot change in `.alter`; move it above");
                        let span = self.sources.contents[file].cards[index].whole();
                        self.error(code::BAD_COMMAND, &message, span);
                    }
                    _ if self.statements == limit => {
                        let span = self.sources.contents[file].cards[index].whole();
                        let message = format!("includes give more than {limit} statements");
                        self.error(code::INCLUDE_LIMIT, &message, span);
                        break 'ranges;
                    }
                    _ => {
                        self.statements += 1;
                        self.chip(file, index);
                        match keyword.as_str() {
                            ".subckt" | ".macro" | ".if" => self.depth += 1,
                            ".ends" | ".eom" | ".endif" => {
                                self.depth = self.depth.saturating_sub(1);
                            }
                            _ => {}
                        }
                        let place = Place { file, card: index, library: self.library };
                        self.places().push(place);
                    }
                }
            }
            self.scripts(file, done..end);
        }
        self.open.pop();
    }

    /// Adds the lines of scripts between two places of `file`, so that a script of an
    /// included file or section runs at the place of the statement that reads it.
    fn scripts(&mut self, file: usize, places: Range<u32>) {
        let Sources { contents, script, context, .. } = &mut self.sources;
        let lines = contents[file].script.iter().filter(|(_, span)| places.contains(&span.start));
        let room = context.limits.statements.saturating_sub(script.len());
        let count = lines.clone().count();
        script.extend(lines.take(room).cloned());
        if count > room {
            let message = "the files give too many lines of scripts";
            self.error(code::INCLUDE_LIMIT, message, Span::new(SourceId(file as u32), 0, 0));
        }
    }

    /// Where the statements go: into the last `.alter` block if there is one.
    fn places(&mut self) -> &mut Vec<Place> {
        let Sources { order, blocks, .. } = &mut self.sources;
        blocks.last_mut().map_or(order, |block| &mut block.places)
    }

    /// Starts a block at `.alter title`.
    fn alteration(&mut self, file: usize, index: usize) {
        let card = &self.sources.contents[file].cards[index];
        let (whole, text) = (card.whole(), card.text());
        let title = text.split_once(char::is_whitespace).map_or("", |(_, title)| title);
        let title = title.trim().trim_matches(['\'', '"']).to_owned();
        if self.open.len() > 1 {
            let message = "`.alter` belongs in the main netlist, not in a file that it reads";
            return self.error(code::BAD_COMMAND, message, whole);
        }
        if self.sources.blocks.len() == MAX_ALTERATIONS {
            let message = format!("the netlist has more than {MAX_ALTERATIONS} `.alter` blocks");
            return self.error(code::INCLUDE_LIMIT, &message, whole);
        }
        self.sources.blocks.push(Block { title, places: Vec::new(), deleted: Vec::new() });
    }

    /// `.del lib file section`, which takes back a `.lib` of the netlist.
    fn delete_library(&mut self, file: usize, index: usize) {
        let card = &self.sources.contents[file].cards[index];
        let (whole, found) = (card.whole(), arguments(card));
        let [kind, path, section] = &found[..] else {
            return self.error(code::BAD_COMMAND, "expected `.del lib file section`", whole);
        };
        if !kind.text.eq_ignore_ascii_case("lib") {
            return self.error(code::BAD_COMMAND, "only `.del lib` exists", kind.span);
        }
        if self.sources.blocks.is_empty() {
            let message = "`.del lib` belongs in an `.alter` block";
            return self.error(code::BAD_COMMAND, message, whole);
        }
        let Some(target) = self.open_file(file, path) else { return };
        let library = (target, Some(self.replacement(section.text.to_ascii_lowercase())));
        let calls = self.calls.iter().enumerate().filter(|(_, call)| **call == library);
        let calls: Vec<usize> = calls.map(|(index, _)| index).collect();
        let is_deleted =
            |call| self.sources.blocks.iter().any(|block| block.deleted.contains(call));
        if calls.iter().all(is_deleted) {
            let message = "no `.lib` of the netlist reads this section, so nothing is deleted";
            self.reports.push(Diagnostic::warning(code::COMMAND_IGNORED, message, whole));
        }
        let gone = |place: &Place| place.library.is_some_and(|call| calls.contains(&call));
        self.places().retain(|place| !gone(place));
        if let Some(block) = self.sources.blocks.last_mut() {
            block.deleted.extend(calls);
        }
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
            ([path], true) if self.sources.dialect.reads_pspice_models() => (path, None),
            ([path, section], true) => (path, Some(section)),
            _ => {
                let expected =
                    if needs_section { "`.lib file section`" } else { "`.include file`" };
                let message = format!("expected {expected}; put quotes around a name with spaces");
                return self.error(code::BAD_INCLUDE, &message, whole);
            }
        };
        self.includes += 1;
        if self.open.len() == MAX_DEPTH || self.includes > self.sources.context.limits.includes {
            let message = "includes nest too deeply or are too many";
            return self.error(code::INCLUDE_LIMIT, message, whole);
        }
        let Some(target) = self.open_file(file, path) else { return };
        let mut name = section.map(|section| section.text.to_ascii_lowercase());
        if self.library.is_none() {
            self.sources.sections.extend(name.clone());
            name = name.map(|name| self.replacement(name));
        }
        if let (Some(name), Some(section)) = (&name, section)
            && !self.sources.contents[target].sections.iter().any(|known| known.name == *name)
        {
            return self.unknown_section(target, name, section.span);
        }
        let entry = (target, name);
        if self.open.contains(&entry) {
            let shown = self.sources.files[target].path.display();
            let message = format!("`{shown}` includes itself, directly or through other files");
            return self.error(code::INCLUDE_CYCLE, &message, path.span);
        }
        let start = self.sources.order.len();
        let is_whole_library = needs_section && entry.1.is_none();
        let outer = self.library;
        if needs_section && outer.is_none() {
            self.library = Some(self.calls.len());
            self.calls.push(entry.clone());
        }
        self.expand(target, entry.1);
        self.library = outer;
        if is_whole_library && self.sources.dialect == Dialect::Ltspice {
            self.drop_loose_elements(start, ", as in LTspice");
        }
    }

    /// Adds the subcircuits of a file that the netlist does not name.
    fn library(&mut self, library: &SourceFile) {
        let SourceFile { path, text } = library.clone();
        let identity = self.sources.context.files.locate(&path).unwrap_or_else(|_| path.clone());
        let file = match self.known.get(&identity) {
            Some(&known) => known,
            None => self.add(path, identity, text, false),
        };
        let start = self.sources.order.len();
        self.expand(file, None);
        self.drop_loose_elements(start, "");
    }

    /// `LTspice` takes no elements from the main level of a library. Such ones
    /// often show how to use it.
    fn drop_loose_elements(&mut self, start: usize, reason: &str) {
        let contents = &self.sources.contents;
        let mut depth = 0_usize;
        let mut dropped = Vec::new();
        let library = self.sources.order.split_off(start);
        for place in library {
            let card = card(contents, &place);
            match card.keyword().as_str() {
                ".subckt" | ".macro" => depth += 1,
                ".ends" | ".eom" => depth = depth.saturating_sub(1),
                word if depth == 0 && !word.starts_with('.') => {
                    dropped.push(card.whole());
                    continue;
                }
                _ => {}
            }
            self.sources.order.push(place);
        }
        if let Some(first) = dropped.first() {
            let message = format!(
                "the {} elements outside the subcircuits of this library are not read{reason}",
                dropped.len()
            );
            self.reports.push(Diagnostic::warning(code::SECTIONS_SKIPPED, message, *first));
        }
    }

    /// The section to read where the netlist names this one.
    fn replacement(&self, name: String) -> String {
        let new = self.replaced.iter().find(|(old, _)| *old == name);
        new.map_or(name, |(_, new)| new.clone())
    }

    fn unknown_section(&mut self, target: usize, section: &str, span: Span) {
        let shown = self.sources.files[target].path.display();
        let message = format!("`{shown}` has no section `{section}`");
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
        self.reports.push(Diagnostic::error(code::UNKNOWN_SECTION, message, span).with_help(help));
    }

    /// Reads the models of `.hdl file [define=name[=value] ...]`. Like an include, it
    /// does not depend on the `.if` or `.subckt` around it.
    fn models(&mut self, file: usize, index: usize) {
        let card = &self.sources.contents[file].cards[index];
        let (whole, words) = (card.whole(), arguments(card));
        let Some((name, options)) = words.split_first() else {
            return self.error(code::BAD_INCLUDE, "expected `.hdl file`", whole);
        };
        let mut defines = Vec::new();
        for option in options {
            let Some(define) = definition(&option.text) else {
                let message = "after the file, only `define=name` or `define=name=value` may \
                               follow; all modules of the file are read";
                return self.error(code::BAD_INCLUDE, message, option.span);
            };
            defines.push(define);
        }
        self.includes += 1;
        if self.includes > self.sources.context.limits.includes {
            return self.error(code::INCLUDE_LIMIT, "the netlist reads too many files", whole);
        }
        if self.sources.context.cancel.check().is_err() {
            return self.error(code::LOADING_STOPPED, "the loading was stopped", whole);
        }
        self.model_file(file, name, defines);
    }

    /// Reads a file with models that a statement of `file` names.
    fn model_file(&mut self, file: usize, name: &Argument, defines: Vec<(String, String)>) {
        let path = self.path_of(file, name);
        if is_digital(&name.text) {
            if !self.sources.modules.iter().any(|known| known.is(&path, &defines)) {
                self.modules(file, name, (path, defines));
            }
            return;
        }
        if is_mixed(&name.text) && !self.mixed(file, name, (&path, &defines)) {
            return;
        }
        if self.sources.libraries.iter().any(|known| known.is(&path, &defines)) {
            return;
        }
        // The program itself may have models of this name.
        let host = outside::host().and_then(|host| host.open(&path).transpose());
        let library: Arc<dyn ModelLibrary> = match host {
            Some(Ok(library)) => library,
            Some(Err(error)) => {
                let message = format!("cannot load `{}`: {error}", path.display());
                return self.error(code::OUTSIDE_LIBRARY, &message, name.span);
            }
            None => match self.compile(file, name, &defines) {
                Some(models) => models,
                None => return,
            },
        };
        self.sources.libraries.push(ModelFile { path, defines, library, span: name.span });
    }

    /// Reads the IBIS file of a buffer.
    fn chip(&mut self, file: usize, index: usize) {
        let card = &self.sources.contents[file].cards[index];
        let Some((text, span)) = chips::file_of(card) else { return };
        let name = Argument { text, span, is_whole: false };
        if self.sources.chips.get(span, &name.text).is_some() {
            return;
        }
        let Some((path, identity)) = self.locate(file, &name) else { return };
        if self.sources.chips.knows(span, &name.text, &identity) {
            return;
        }
        self.includes += 1;
        if self.includes > self.sources.context.limits.includes {
            return self.error(code::INCLUDE_LIMIT, "the netlist reads too many files", span);
        }
        let text = match self.sources.context.files.read(&identity) {
            Ok(bytes) => decode(bytes),
            Err(error) => {
                self.unreadable(&path, &error.to_string(), span);
                return;
            }
        };
        let source = SourceId(self.sources.files.len() as u32);
        let messages = self.sources.chips.add((span, &name.text), identity, &text, source);
        self.add_texts(&[SourceFile { path, text: text.into() }]);
        messages.into_iter().for_each(|message| self.reports.push(message));
    }

    /// Reads the file of `.parasitics file [instance=name] [corner=min|typ|max]`.
    fn parasitics(&mut self, file: usize, index: usize) {
        let card = &self.sources.contents[file].cards[index];
        let (whole, words) = (card.whole(), arguments(card));
        let Some((name, options)) = words.split_first() else {
            let message = "expected `.parasitics file [instance=name] [corner=min|typ|max]`";
            return self.error(code::BAD_INCLUDE, message, whole);
        };
        if !self.sources.blocks.is_empty() {
            let message = "`.parasitics` cannot change in `.alter`; move it above";
            return self.error(code::BAD_COMMAND, message, whole);
        }
        if self.depth > 0 {
            let message = "`.parasitics` belongs in the main circuit, not in `.subckt` or `.if`; \
                           `instance=name` lays a file on an instance";
            return self.error(code::BAD_COMMAND, message, whole);
        }
        let (mut instance, mut corner) = (None, None);
        for option in options {
            let text = option.text.to_ascii_lowercase();
            match text.split_once('=') {
                Some(("instance", name)) if !name.is_empty() => instance = Some(name.to_owned()),
                Some(("corner", name)) if name.parse::<Corner>().is_ok() => {
                    corner = name.parse().ok().map(|corner| (corner, option.span));
                }
                _ => {
                    let message = "after the file, only `instance=name` and `corner=min`, `typ` or \
                                   `max` may follow, without spaces around the equal sign";
                    return self.error(code::BAD_INCLUDE, message, option.span);
                }
            }
        }
        self.includes += 1;
        if self.includes > self.sources.context.limits.includes {
            return self.error(code::INCLUDE_LIMIT, "the netlist reads too many files", whole);
        }
        let Some((path, text)) = self.text_of(file, name) else { return };
        let source = SourceId(self.sources.files.len() as u32);
        let chosen = corner.map_or(Corner::default(), |(corner, _)| corner);
        let (network, messages) = ohmic_parasitics::read(&text, source, chosen);
        if let Some((_, span)) = corner.filter(|_| !network.is_spef) {
            let message = "`corner` has no effect: only SPEF files have several values";
            self.reports.push(Diagnostic::warning(code::COMMAND_IGNORED, message, span));
        }
        self.add_texts(&[SourceFile { path, text: text.into() }]);
        messages.into_iter().for_each(|message| self.reports.push(message));
        let network = Arc::new(network);
        self.sources.parasitics.push(Extracted { network, instance, span: whole });
    }

    /// Reads the files with Verilog-A that a `.model` of the netlist needs: those of the context,
    /// and the sources of the compiled models that the netlist and its scripts name.
    fn models_at_hand(&mut self) {
        let given = std::mem::take(&mut self.sources.context.models_at_hand);
        let mut paths: Vec<(PathBuf, Option<Span>)> =
            given.into_iter().map(|path| (path, None)).collect();
        paths.extend(self.sources_of_compiled().into_iter().map(|(path, span)| (path, Some(span))));
        if paths.is_empty() {
            return;
        }
        let blocks = self.sources.blocks.iter().flat_map(|block| &block.places);
        let places = self.sources.order.iter().chain(blocks);
        let cards = places.map(|place| card(&self.sources.contents, place));
        let types = cards.filter_map(|card| Some((model_type(card)?, card.whole())));
        let (hidden, mut missing): (BTreeMap<String, Span>, BTreeMap<String, Span>) =
            types.partition(|(kind, _)| is_built_in(kind));
        let mut files: Vec<_> = paths
            .into_iter()
            .map(|(path, span)| {
                let text = self.sources.context.read_text(&path).unwrap_or_default();
                (path, span, compiled::modules_of(&text))
            })
            .collect();
        // A file that only may have a model is not compiled if another one has it.
        files.sort_by_key(|(.., modules)| {
            !modules.names.iter().any(|name| missing.contains_key(name))
        });
        for (path, span, modules) in files {
            self.warn_of_hidden(&path, &modules.names, &hidden);
            let libraries = self.sources.libraries.iter();
            let given: Vec<String> = libraries.flat_map(|file| file.library.kinds()).collect();
            missing.retain(|kind, _| !given.contains(kind));
            let Some((_, &first)) = missing.first_key_value() else { continue };
            let needed = modules.names.iter().find_map(|name| missing.get(name)).copied();
            let Some(model) = needed.or(modules.may_have_more.then_some(first)) else { continue };
            let text = path.to_string_lossy().into_owned();
            let name = Argument { text, span: span.unwrap_or(model), is_whole: true };
            self.model_file(model.source.0 as usize, &name, Vec::new());
            self.note_source(&path, &missing);
        }
    }

    /// Warns of a model that an `N` element may mean, but that has the name of a built-in type.
    fn warn_of_hidden(&mut self, path: &Path, names: &[String], types: &BTreeMap<String, Span>) {
        let Some((kind, &span)) = names.iter().find_map(|name| types.get_key_value(name)) else {
            return;
        };
        if self.sources.cards().any(|card| card.text().starts_with(['n', 'N'])) {
            let shown = path.display();
            let message = format!("the model `{kind}` of `{shown}` is hidden by the built-in one");
            self.reports.push(Diagnostic::warning(code::HIDDEN_MODEL, message, span));
        }
    }

    /// Tells which types of `.model` a file has given that the netlist does not name itself.
    fn note_source(&mut self, path: &Path, missing: &BTreeMap<String, Span>) {
        let library = self.sources.libraries.last().filter(|last| last.path == path);
        let kinds = library.map(|last| last.library.kinds()).unwrap_or_default();
        let used: Vec<String> = kinds
            .iter()
            .filter(|kind| missing.contains_key(*kind))
            .map(|kind| format!("`{kind}`"))
            .collect();
        if !used.is_empty() {
            let (kinds, path) = (used.join(", "), path.display());
            self.sources
                .notes
                .push(format!("the Verilog-A source `{path}` gives the model {kinds}"));
        }
    }

    /// The Verilog-A sources of the compiled models that `.osdi` and the scripts name. Scripts
    /// run later, but the circuit needs the models now.
    fn sources_of_compiled(&mut self) -> Vec<(PathBuf, Span)> {
        let mut commands = std::mem::take(&mut self.compiled);
        commands.extend(
            early::joined(&self.sources.script)
                .into_iter()
                .filter_map(|(line, span)| Some((compiled::arguments_of(&line)?.to_owned(), span))),
        );
        let mut found = Vec::new();
        for (arguments, span) in commands {
            let names = compiled_models(&arguments);
            if names.is_empty() {
                let message = "this names no compiled model, so it has no effect";
                self.reports.push(Diagnostic::warning(code::NO_SOURCE, message, span));
            }
            for name in names {
                self.includes += 1;
                if self.includes > self.sources.context.limits.includes {
                    self.error(code::INCLUDE_LIMIT, "the netlist reads too many files", span);
                    return found;
                }
                // The advice to name the source with `.hdl` was followed.
                let source = compiled::source_name(Path::new(&name));
                let is_source =
                    |known: &ModelFile| known.path.file_name().map(Path::new) == source.as_deref();
                if self.sources.libraries.iter().any(is_source) {
                    continue;
                }
                // ngspice also looks in the folder that it runs in.
                let folders =
                    [self.folder(span.source.0 as usize), self.sources.folder(), Path::new("")];
                match source_of(&name, &folders.map(Path::to_owned), &self.sources.context) {
                    Ok(path) => found.push((path, span)),
                    Err(problem) => self.reports.push(
                        Diagnostic::warning(code::NO_SOURCE, problem.message, span)
                            .with_help(problem.help),
                    ),
                }
            }
        }
        found
    }

    /// Compiles a Verilog-A file. Its messages point into it.
    fn compile(
        &mut self,
        file: usize,
        name: &Argument,
        defines: &[(String, String)],
    ) -> Option<Arc<dyn ModelLibrary>> {
        let (path, text) = self.text_of(file, name)?;
        let compiled = verilog::load(&path, text, defines.to_vec(), &self.sources.context);
        let (messages, models) = match compiled {
            Ok(compiled) => (compiled.messages, Some(compiled.contents as Arc<dyn ModelLibrary>)),
            Err(messages) => (messages, None),
        };
        self.show(&messages);
        models
    }

    /// Reads the modules of a file with digital Verilog. What is wrong in one of them
    /// shows only when an element uses it, so the texts of the file stay at hand.
    fn modules(
        &mut self,
        file: usize,
        name: &Argument,
        (path, defines): (PathBuf, Vec<(String, String)>),
    ) {
        let Some((found, text)) = self.text_of(file, name) else { return };
        let context = &self.sources.context;
        let library = match verilog::load_modules(&found, text, defines.clone(), context) {
            Ok(compiled) => compiled.contents,
            Err(messages) => return self.show(&messages),
        };
        self.add_modules(library, path, defines);
    }

    fn add_modules(
        &mut self,
        library: Arc<ohmic_verilog::Library>,
        path: PathBuf,
        defines: Vec<(String, String)>,
    ) {
        let first = self.sources.files.len();
        let mut warnings = verilog::diagnostics(&library.warnings, &library.sources);
        verilog::move_after(&mut warnings, first);
        self.add_texts(&verilog::texts(&library.sources));
        warnings.into_iter().for_each(|warning| self.reports.push(warning));
        self.sources.modules.push(ModuleFile { path, defines, library, first });
    }

    /// Reads a file of Verilog-AMS. Returns whether the compiler for Verilog-A has to read it.
    fn mixed(
        &mut self,
        file: usize,
        name: &Argument,
        (path, defines): (&Path, &[(String, String)]),
    ) -> bool {
        if self.sources.modules.iter().any(|known| known.is(path, defines)) {
            return false;
        }
        let Some((found, text)) = self.text_of(file, name) else { return false };
        match verilog::load_mixed(&found, text, defines.to_vec(), &self.sources.context) {
            Ok(None) => return true,
            Ok(Some(library)) => {
                self.add_modules(library, path.to_owned(), defines.to_vec());
            }
            Err(messages) => self.show(&messages),
        }
        false
    }

    /// Finds and reads a file for a compiler.
    fn text_of(&mut self, file: usize, name: &Argument) -> Option<(PathBuf, String)> {
        let (path, identity) = self.locate(file, name)?;
        match self.sources.context.files.read(&identity) {
            Ok(bytes) => Some((path, decode(bytes))),
            Err(error) => {
                self.unreadable(&path, &error.to_string(), name.span);
                None
            }
        }
    }

    /// Reports what a compiler says, with the texts that it is about.
    fn show(&mut self, messages: &verilog::Messages) {
        let (diagnostics, texts) = messages.after(self.sources.files.len());
        self.add_texts(texts);
        diagnostics.into_iter().for_each(|diagnostic| self.reports.push(diagnostic));
    }

    fn add_texts(&mut self, texts: &[SourceFile]) {
        self.sources.files.extend_from_slice(texts);
        // Every file has contents.
        self.sources.contents.resize_with(self.sources.files.len(), Contents::default);
    }

    /// Where relative paths in `file` start.
    fn folder(&self, file: usize) -> &Path {
        self.sources.files[file].path.parent().unwrap_or(Path::new(""))
    }

    /// The path that `argument` means inside `file`, as written.
    fn path_of(&self, file: usize, argument: &Argument) -> PathBuf {
        if argument.is_whole {
            return PathBuf::from(&argument.text);
        }
        self.folder(file).join(&argument.text)
    }

    /// Finds the file that `argument` names inside `file`: its path and its identity.
    fn locate(&mut self, file: usize, argument: &Argument) -> Option<(PathBuf, PathBuf)> {
        if argument.is_whole {
            let path = self.path_of(file, argument);
            return match self.sources.context.files.locate(&path) {
                Ok(identity) => Some((path, identity)),
                Err(error) => {
                    self.unreadable(&path, &error.to_string(), argument.span);
                    None
                }
            };
        }
        // Other programs run on Windows, too.
        let name = match self.sources.dialect {
            dialect if dialect.is_ngspice() => argument.text.clone(),
            _ => argument.text.replace('\\', "/"),
        };
        // A name without a value stays, since files can have a `$` in their names.
        let name = with_variables(&name, &self.sources.context.variable).unwrap_or(name);
        let path = self.folder(file).join(&name);
        let files = self.sources.context.files.clone();
        let error = match files.locate(&path) {
            Ok(identity) => return Some((path, identity)),
            Err(error) => error,
        };
        for folder in &self.sources.context.folders {
            let path = folder.join(&name);
            if let Ok(identity) = files.locate(&path) {
                return Some((path, identity));
            }
        }
        let Some(identity) = files.locate_any_case(&path) else {
            let message = format!("cannot read `{}`: {error}", path.display());
            let diagnostic = Diagnostic::error(code::UNREADABLE, message, argument.span);
            self.reports.push(match missing_help(&name, &self.sources.context) {
                Some(help) => diagnostic.with_help(help),
                None => diagnostic,
            });
            return None;
        };
        if self.sources.dialect.is_ngspice() {
            let message = other_case(&argument.text, &identity);
            self.reports.push(Diagnostic::warning(code::OTHER_CASE, message, argument.span));
        }
        Some((path, identity))
    }

    /// Finds or reads the file that `argument` names inside `file`.
    fn open_file(&mut self, file: usize, argument: &Argument) -> Option<usize> {
        let (path, identity) = self.locate(file, argument)?;
        if let Some(&known) = self.known.get(&identity) {
            return Some(known);
        }
        match self.sources.context.files.read(&identity) {
            Ok(bytes) => Some(self.add(path, identity, decode(bytes), false)),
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

/// The dialect that `.options dialect=name` of the main netlist chooses. It is
/// needed before the statements can be told apart, so only the text is searched.
/// The option itself is checked with the others later.
fn written_dialect(text: &str) -> Option<Dialect> {
    let lines = text.lines().skip(1).map(str::trim_start);
    lines.filter(|line| line.starts_with('.')).find_map(|line| {
        let line = line.split(';').next()?.to_ascii_lowercase();
        let keyword = line.split_whitespace().next()?;
        if !matches!(keyword, ".option" | ".options" | ".opt") {
            return None;
        }
        let (before, after) = line.split_once("dialect")?;
        let value = after.trim_start().strip_prefix('=')?.split_whitespace().next()?;
        before.ends_with(char::is_whitespace).then(|| value.parse().ok())?
    })
}

/// What to do about a file that does not exist.
fn missing_help(name: &str, context: &LoadContext) -> Option<String> {
    if let Err(variable) = with_variables(name, &context.variable) {
        return Some(format!("there is no environment variable `{variable}`"));
    }
    (!Path::new(name).is_absolute() && context.folders.is_empty()).then(|| {
        "if a design kit names its folders with `sourcepath` in a `.spiceinit`, put that file \
         beside the netlist or name it with `--spiceinit`"
            .to_owned()
    })
}

/// The type in `.model name type(...)`, in lower case.
fn model_type(card: &Card) -> Option<String> {
    let text = card.text().to_ascii_lowercase();
    let mut words = text.strip_prefix(".model")?.split(|c: char| c.is_whitespace() || c == '(');
    words.by_ref().filter(|word| !word.is_empty()).nth(1).map(str::to_owned)
}

/// The mark that DOS puts behind a text, Ctrl-Z.
const END_OF_FILE: u8 = 0x1a;

/// The text of a file. Netlists of Windows programs may be in UTF-16, or in
/// Latin-1, where `\u{b5}` is one byte.
#[must_use]
pub fn decode(mut bytes: Vec<u8>) -> String {
    // Old programs mark the end of a file with this character.
    if bytes.last() == Some(&END_OF_FILE) {
        bytes.pop();
    }
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks().0.iter().map(|&pair| unit(pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match &bytes[..] {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => String::from_utf8(bytes)
            .unwrap_or_else(|error| error.as_bytes().iter().copied().map(char::from).collect()),
    }
}

/// A file or section name.
struct Argument {
    text: String,
    span: Span,
    /// Whether it is a path that was found before, and not relative to the file that has it.
    is_whole: bool,
}

/// The macro of `define=name` or `define=name=value`, and its text.
fn definition(text: &str) -> Option<(String, String)> {
    let (keyword, rest) = text.split_once('=')?;
    let (name, value) = rest.split_once('=').unwrap_or((rest, ""));
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let is_right = keyword.eq_ignore_ascii_case("define")
        && name.starts_with(|c: char| is_name(c) && !c.is_ascii_digit())
        && name.chars().all(is_name);
    is_right.then(|| (name.to_owned(), value.to_owned()))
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
        let (word, span) = (text[inside.clone()].to_owned(), card.span(inside));
        found.push(Argument { text: word, span, is_whole: false });
        at = end;
    }
}
/// ngspice only finds the exact name where the file system tells the cases apart, but has
/// the text of a parameter in lower case.
fn other_case(name: &str, found: &Path) -> String {
    let found = found.file_name().unwrap_or_default().display();
    format!("there is no file `{name}`, but `{found}`, which is read instead")
}
