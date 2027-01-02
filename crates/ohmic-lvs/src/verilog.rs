//! A schematic that is a netlist in Verilog, as place and route write it.
//!
//! Every module becomes a subcircuit of SPICE, and the rest of the comparison is the same. What Verilog
//! has and SPICE has not is in an [`Origin`]: ports that `assign` makes one net. Cells without a module
//! come from libraries in SPICE. What is not understood is an error, and what had to be guessed is a
//! warning and a line in the report.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{Diagnostic, Severity, SourceId, Span};
use ohmic_circuit::{Changes, LoadContext, Parsed, SourceFile};
use ohmic_syntax::{Arg, Command, Node, Statement, Subcircuit, Value, Word};
use ohmic_verilog::wiring::Wiring;
use ohmic_verilog::{Library, Options};
use ohmic_veriloga::{NoFiles, Place, Problem};

use crate::code;
use crate::read::instances;
use crate::rules::{Rules, start_of};

mod cells;
mod module;

use cells::Cells;
use module::Translator;

/// Endings of the names of files with Verilog.
const ENDINGS: [&str; 5] = ["v", "vg", "vh", "sv", "verilog"];
/// Most bytes of a file. A routed block of a million cells has about 200 MB.
const MAX_BYTES: usize = 1 << 28;
/// Most words and signs of a file.
const MAX_TOKENS: usize = 100_000_000;
/// Most errors that are reported.
const MAX_PROBLEMS: usize = 50;

/// What a netlist cannot say about the Verilog that it was made from.
#[derive(Clone, Debug, Default)]
pub struct Origin {
    /// By module, the ports that are one net, with the net of the whole circuit that they are.
    pub(crate) joined: HashMap<String, Vec<Joined>>,
    /// By cell, further names of the nets at its ports.
    pub(crate) labels: HashMap<String, Vec<(String, Vec<String>)>>,
    /// The files that are not in SPICE.
    pub(crate) sources: HashSet<u32>,
    /// Cells whose pins have names and no known order.
    pub(crate) unordered: HashSet<String>,
    pub(crate) warnings: Vec<Diagnostic>,
    /// What had to be guessed.
    pub(crate) guesses: Vec<String>,
}

/// Names of one net of a cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Joined {
    pub(crate) ports: Vec<String>,
    pub(crate) global: Option<String>,
}

impl Origin {
    /// An origin for the netlist of a layout, with further labels of nets that are pins of its cell.
    /// They count only if the other side knows them.
    #[must_use]
    pub fn of_labels(cell: &str, nets: impl IntoIterator<Item = (String, Vec<String>)>) -> Self {
        let lower = |name: String| name.to_lowercase();
        let labels = nets.into_iter().map(|(net, more)| (lower(net), more.into_iter().map(lower)));
        let labels = labels.map(|(net, more)| (net, more.collect())).collect();
        Self { labels: HashMap::from([(cell.to_lowercase(), labels)]), ..Self::default() }
    }

    /// Adds what the netlist does not tell and the verdict has to name.
    #[must_use]
    pub fn with_unchecked(mut self, gaps: impl IntoIterator<Item = String>) -> Self {
        self.guesses.extend(gaps);
        self
    }
}

/// A schematic in Verilog as a netlist.
pub struct Drawn {
    /// The statements. The first file is the Verilog itself.
    pub parsed: Parsed,
    /// What to give to [`Netlist::with_origin`](crate::Netlist::with_origin).
    pub origin: Origin,
}

/// Why a schematic cannot be used.
#[derive(Debug)]
pub struct Mistakes {
    /// The errors, and warnings that came up before them.
    pub found: Vec<Diagnostic>,
    /// The files that they refer to.
    pub files: Vec<SourceFile>,
}

/// Whether a file holds Verilog, by its name or by a line with `endmodule`.
#[must_use]
pub fn is_verilog(path: &Path, text: &str) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str()).unwrap_or_default();
    if ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known)) {
        return true;
    }
    let begins = |word: &str| {
        text.lines().any(|line| line.split(|c: char| !c.is_alphanumeric()).next() == Some(word))
    };
    begins("endmodule") && begins("module")
}

/// Reads a schematic in Verilog. `libraries` have the cells that it uses, in SPICE, or more modules.
pub fn read_verilog(
    main: SourceFile,
    libraries: &[SourceFile],
    rules: &Rules,
    context: &LoadContext,
) -> Result<Drawn, Box<Mistakes>> {
    let (modules, others): (Vec<_>, Vec<_>) =
        libraries.iter().cloned().partition(|file| is_verilog(&file.path, &file.text));
    let changes = Changes::default();
    let path: PathBuf = main.path.clone();
    let mut parsed = Parsed::read_with_libraries(path, "*\n", &others, &changes, context);
    let first = parsed.files().len() as u32;
    let mut origin = Origin::default();
    let mut problems = parsed.diagnostics();
    problems.retain(|found| found.severity == Severity::Error);
    let mut wirings: Vec<(SourceId, Wiring)> = Vec::new();
    for (at, file) in std::iter::once(&main).chain(&modules).enumerate() {
        let source = SourceId(if at == 0 { 0 } else { first + at as u32 - 1 });
        origin.sources.insert(source.0);
        match wirings_of(file, source) {
            Ok((found, warnings)) => {
                wirings.extend(found.into_iter().map(|wiring| (source, wiring)));
                origin.warnings.extend(warnings);
            }
            Err(found) => problems.extend(found),
        }
    }
    let mut nodes = Vec::new();
    if problems.is_empty() {
        match translate(&wirings, &parsed, rules, &mut origin) {
            Ok(found) => nodes = found,
            Err(found) => problems = found,
        }
    }
    parsed.translate(main.text, modules, nodes);
    if problems.is_empty() {
        return Ok(Drawn { parsed, origin });
    }
    problems.truncate(MAX_PROBLEMS);
    Err(Box::new(Mistakes { found: problems, files: parsed.files().to_vec() }))
}

type Found = (Vec<Wiring>, Vec<Diagnostic>);

fn wirings_of(file: &SourceFile, source: SourceId) -> Result<Found, Vec<Diagnostic>> {
    let mut options = Options::default();
    (options.limits.bytes, options.limits.tokens) = (MAX_BYTES, MAX_TOKENS);
    let name = file.path.display().to_string();
    let told = |problems: &[Problem]| -> Vec<Diagnostic> {
        problems.iter().map(|problem| diagnostic(problem, source)).collect()
    };
    let library = Library::parse(&name, &file.text, &NoFiles, &options)
        .map_err(|failure| told(&failure.problems))?;
    let wirings = library.wirings().map_err(|problems| told(&problems))?;
    Ok((wirings, told(&library.warnings)))
}

fn diagnostic(problem: &Problem, source: SourceId) -> Diagnostic {
    Diagnostic { span: span(problem.place, source), ..problem.diagnostic() }
}

/// The place in the file with the number `source`. Each file counts its own texts from 0.
pub(super) fn span(place: Place, source: SourceId) -> Span {
    if place.span.source == SourceId(0) { Span { source, ..place.span } } else { start_of(source) }
}

/// Makes subcircuits of modules.
fn translate(
    wirings: &[(SourceId, Wiring)],
    parsed: &Parsed,
    rules: &Rules,
    origin: &mut Origin,
) -> Result<Vec<Node>, Vec<Diagnostic>> {
    let library = &parsed.tree().nodes;
    let cells = Cells::new(wirings, library, rules)?;
    let order = cells.order()?;
    let mut globals = HashSet::new();
    globals_of(library, &mut globals);
    let mut translator = Translator::new(&cells, rules, &globals, origin);
    order.into_iter().for_each(|module| translator.module(module));
    let (mut nodes, used, mut problems) = translator.finish();
    nodes.extend(cells.definitions());
    origin.unordered.extend(cells.unordered());
    for name in used.iter().filter(|name| !globals.contains(*name) && !is_ground(name)) {
        problems.extend(hidden_use(library, name));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    nodes.extend(used.iter().map(|name| global(name)));
    Ok(nodes)
}

pub(crate) fn is_ground(name: &str) -> bool {
    matches!(name, "0" | "gnd")
}

/// The statement `.global`.
fn global(name: &str) -> Node {
    let word = |text: &str| Word { text: text.to_owned(), span: start_of(SourceId(0)) };
    Node::Statement(Statement::Command(Arc::new(Command {
        name: word("global"),
        args: vec![Arg::Value(Value::Word(word(name)))],
        text: name.to_owned(),
        text_span: start_of(SourceId(0)),
    })))
}

fn globals_of(nodes: &[Node], found: &mut HashSet<String>) {
    for node in nodes {
        match node {
            Node::Statement(Statement::Command(command)) if command.name.text == "global" => {
                found.extend(command.args.iter().filter_map(word_of).map(|word| word.text.clone()));
            }
            Node::Statement(_) => {}
            Node::Subcircuit(cell) => globals_of(&cell.body, found),
            Node::If(conditional) => {
                conditional.branches.iter().for_each(|(_, body)| globals_of(body, found));
            }
        }
    }
}

fn word_of(arg: &Arg) -> Option<&Word> {
    match arg {
        Arg::Value(Value::Word(word)) => Some(word),
        _ => None,
    }
}

/// An error if a cell of a library has an inner net with the name of a supply, which would become a
/// part of it.
fn hidden_use(library: &[Node], name: &str) -> Option<Diagnostic> {
    let is_port = |cell: &Subcircuit| {
        let optional = cell.optional.iter().map(|(port, _)| port);
        cell.ports.iter().chain(optional).any(|port| port.text == name)
    };
    library.iter().find_map(|node| match node {
        Node::Subcircuit(cell) if !is_port(cell) => hidden_use(&cell.body, name),
        Node::Statement(Statement::Element(element)) => {
            let word = element.args.iter().filter_map(word_of).find(|word| word.text == name)?;
            let message = format!(
                "this cell has an inner net `{name}`, and `.supply` makes that a net of the whole \
                 circuit"
            );
            let help = format!("write `.global {name}` into the library if they are the same net");
            let problem = Diagnostic::error(code::DUPLICATE, message, word.span);
            Some(problem.with_help(help))
        }
        Node::If(conditional) => {
            conditional.branches.iter().find_map(|(_, body)| hidden_use(body, name))
        }
        _ => None,
    })
}

/// An error if a cell in SPICE calls a module.
fn called_from_library(
    library: &[Node],
    modules: &BTreeMap<String, usize>,
    wirings: &[(SourceId, Wiring)],
) -> Vec<Diagnostic> {
    let mut used = HashSet::new();
    instances(library, &mut used);
    let has_inside = |at: usize| !cells::is_empty(&wirings[at].1);
    let called = modules.iter().filter(|(name, at)| used.contains(&name[..]) && has_inside(**at));
    let problem = |(name, &at): (&String, &usize)| {
        let (source, wiring) = &wirings[at];
        let message =
            format!("a library in SPICE uses the module `{name}`, which is not supported");
        Diagnostic::error(code::UNKNOWN_DEVICE, message, span(wiring.name.place, *source))
    };
    called.map(problem).collect()
}
