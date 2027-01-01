//! Simulates the netlists of logic cells and makes a Liberty file of what they do.
//!
//! What to do stands in a text of its own, which names the netlist. The
//! [guide](https://cyberdynecorp.github.io/ohmic/docs/guide/characterization/) describes it.
//!
//! ```
//! use ohmic_base::CancelToken;
//! use ohmic_liberty::characterize::{Characterization, Selection, Settings};
//! use ohmic_session::LoadContext;
//!
//! let folder = std::env::temp_dir().join(format!("ohmic-cells-{}", std::process::id()));
//! std::fs::create_dir_all(&folder)?;
//! let netlist = "Cells\n.model n nmos vto=0.4 kp=200u\n.model p pmos vto=-0.4 kp=100u\n\
//!                .subckt INV A Y VDD VSS\nMn Y A VSS VSS n w=1u l=0.2u\n\
//!                Mp Y A VDD VDD p w=2u l=0.2u\n.ends\n.end\n";
//! std::fs::write(folder.join("cells.cir"), netlist)?;
//! let text = ".netlist cells.cir\n.supply VDD=1.8 VSS=0\n\
//!             .table slopes=20p,200p loads=5f,20f\n.cell INV out Y=\"!A\"\n";
//!
//! let file = Characterization::parse(folder.join("cells.char"), text.to_owned());
//! let file = file.map_err(|messages| format!("{:?}", messages.diagnostics))?;
//! let (cells, messages) = file.load(LoadContext::default(), &Selection::default());
//! let cells = cells.ok_or_else(|| format!("{:?}", messages.diagnostics))?;
//!
//! let outcome = cells.run(&Settings::new(&CancelToken::default()))?;
//! let cell = outcome.library.groups("cell").next().ok_or("a cell")?;
//! assert_eq!(cell.first_argument(), "INV");
//! # std::fs::remove_dir_all(&folder)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod bench;
mod constraint;
mod emit;
mod file;
mod measure;
mod model;
mod trace;

use std::path::{Path, PathBuf};

use ohmic_base::{CancelToken, Diagnostic, SimResult, Span};
use ohmic_device::Options;
use ohmic_session::{
    Changes, LoadContext, Loaded, Messages, Session, TEMPERATURE, Variation, decode, read_netlist,
};
use ohmic_syntax::Card;
use ohmic_syntax::settings::{BAD_STATEMENT, Corner, MAIN_SOURCE, UNKNOWN_NAME};

use crate::format::Group;
use bench::{Bench, Notes, OPTIONS, QUICK_OPTIONS};
use file::{CellRequest, Document, Supply, rails};
use measure::Job;
use trace::Scale;

/// An element that lets a netlist of nothing but subcircuits compile.
const PROBE: &str = "rchar_probe char_probe 0 1";

/// The text of a characterisation, read but not yet compared with its netlist.
#[derive(Clone, Debug)]
pub struct Characterization {
    path: PathBuf,
    text: String,
    document: Document,
}

/// What to do of a characterisation. The default is everything.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// The name of the corner. It is only necessary if there are several.
    pub corner: Option<String>,
    /// The names of cells. Empty means all.
    pub cells: Vec<String>,
}

/// How to run.
#[derive(Clone, Copy)]
pub struct Settings<'a> {
    /// Number of threads, or zero for one on each CPU core. Results never depend on it.
    pub jobs: usize,
    /// Stops everything when cancelled.
    pub cancel: &'a CancelToken,
    /// Hears of each cell when it is done.
    pub watch: Option<&'a dyn Fn(&CellDone<'_>)>,
}

impl<'a> Settings<'a> {
    /// Runs on every core and reports nothing.
    #[must_use]
    pub const fn new(cancel: &'a CancelToken) -> Self {
        Self { jobs: 0, cancel, watch: None }
    }
}

/// A cell that is done.
#[derive(Clone, Copy, Debug)]
pub struct CellDone<'a> {
    /// Its name.
    pub name: &'a str,
    /// How many are done, this one included.
    pub done: usize,
    /// How many there are.
    pub total: usize,
}

/// What came out.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// The library. Its text is that of the file.
    pub library: Group,
    /// What the simulations had to say, each only once.
    pub notes: Vec<String>,
}

impl Characterization {
    /// Reads a file. Fails only when that cannot be read.
    pub fn open(path: &Path) -> std::io::Result<Result<Self, Messages>> {
        let text = decode(std::fs::read(path)?);
        Ok(Self::parse(path.to_owned(), text))
    }

    /// Reads a text. `path` need not exist; the netlist is looked for in its folder.
    pub fn parse(path: PathBuf, text: String) -> Result<Self, Messages> {
        let (document, problems) = file::read(&text);
        if problems.is_empty() {
            Ok(Self { path, text, document })
        } else {
            Err(Messages::new(path, text, problems))
        }
    }

    /// The path of the netlist.
    #[must_use]
    pub fn netlist(&self) -> PathBuf {
        let folder = self.path.parent().unwrap_or(Path::new(""));
        folder.join(self.document.netlist.as_ref().map_or("", |file| &file.path))
    }

    /// Reads and compiles the netlist for each cell, and compares the pins. There are no cells if
    /// that finds an error.
    ///
    /// The dialect in `context` goes before the one in the text.
    #[must_use]
    pub fn load(self, context: LoadContext, selection: &Selection) -> (Option<Cells>, Messages) {
        let netlist = self.netlist();
        let Self { path, text, mut document } = self;
        let mut messages = Messages::new(path, text, Vec::new());
        let result = select(&mut document, selection)
            .and_then(|corner| load(document, corner, netlist, context, &mut messages));
        match result {
            Ok(cells) if !messages.has_errors() => (Some(cells), messages),
            Ok(_) => (None, messages),
            Err(problem) => {
                messages.diagnostics.extend(problem);
                (None, messages)
            }
        }
    }
}

fn error(code: &'static str, message: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::error(code, message, span)
}

/// Leaves only the cells that are asked for, and takes the corner.
fn select(document: &mut Document, selection: &Selection) -> Result<Corner, Option<Diagnostic>> {
    let start = Span::new(MAIN_SOURCE, 0, 0);
    for name in &selection.cells {
        if !document.cells.iter().any(|cell| cell.name.eq_ignore_ascii_case(name)) {
            return Err(Some(error(UNKNOWN_NAME, format!("there is no cell `{name}`"), start)));
        }
    }
    if !selection.cells.is_empty() {
        document
            .cells
            .retain(|cell| selection.cells.iter().any(|name| cell.name.eq_ignore_ascii_case(name)));
    }
    let names: Vec<&str> = document.corners.iter().map(|corner| &*corner.name).collect();
    let corner = match (&selection.corner, &document.corners[..]) {
        (Some(name), corners) => {
            corners.iter().find(|corner| corner.name.eq_ignore_ascii_case(name)).cloned()
        }
        (None, [only]) => Some(only.clone()),
        (None, []) => {
            let (parameters, sections) = (Vec::new(), Vec::new());
            Some(Corner { name: "typical".to_owned(), span: start, parameters, sections })
        }
        (None, [_, second, ..]) => {
            let message = format!("choose one of the corners {}: a file has one", names.join(", "));
            return Err(Some(error(BAD_STATEMENT, message, second.span)));
        }
    };
    let mut corner = corner.ok_or_else(|| {
        let message = format!("there is no such corner; there are {}", names.join(", "));
        Some(error(UNKNOWN_NAME, message, start))
    })?;
    // What is no supply is a parameter of the netlist.
    corner.parameters.retain(|setting| {
        let mut supplies = document.supplies.iter_mut();
        match supplies.find(|supply| supply.name.eq_ignore_ascii_case(&setting.name)) {
            Some(supply) => supply.volts = setting.value,
            None => return true,
        }
        false
    });
    if rails(&document.supplies).is_none() {
        let message = "in this corner the supply pins do not have two different voltages";
        return Err(Some(error(BAD_STATEMENT, message, corner.span)));
    }
    Ok(corner)
}

/// Compiles the netlist with one cell after the other. An error without a message is in
/// `messages` already.
fn load(
    document: Document,
    corner: Corner,
    path: PathBuf,
    context: LoadContext,
    messages: &mut Messages,
) -> Result<Cells, Option<Diagnostic>> {
    let start = Span::new(MAIN_SOURCE, 0, 0);
    let Some(netlist) = &document.netlist else { return Err(None) };
    let text = read_netlist(&path, &context)
        .map_err(|message| Some(error(BAD_STATEMENT, message, netlist.span)))?;
    let context = LoadContext { dialect: context.dialect.or(netlist.dialect), ..context };
    let Variation { parameters, sections, .. } = Variation::of_corner(&corner);
    let compile = |statements: Vec<String>| -> (Option<Session>, Loaded) {
        let changes = Changes { statements, sections: sections.clone(), ..Changes::default() };
        Session::parse_changed_in(
            path.clone(),
            text.clone(),
            &parameters,
            &changes,
            context.clone(),
        )
    };
    let (session, loaded) = compile(vec![PROBE.to_owned()]);
    let sources = loaded.sources.clone();
    messages.add(loaded, &[]);
    let Some(session) = session.filter(|_| !messages.has_errors()) else { return Err(None) };
    if let Some(problem) = unfit(&session) {
        return Err(Some(error(BAD_STATEMENT, problem, netlist.span)));
    }
    check_sections(&session, &corner)?;
    let own = &session.deck().circuit.options;
    let options = [missing_options(own, &OPTIONS), missing_options(own, &QUICK_OPTIONS)];
    let volts: Vec<f64> = document.supplies.iter().map(|supply| supply.volts).collect();
    let mut benches = Vec::new();
    for cell in &document.cells {
        let refuse = |message: String| {
            Some(error(UNKNOWN_NAME, format!("cell `{}`: {message}", cell.name), cell.span))
        };
        let ports = bench::ports(&sources, &cell.name)
            .ok_or_else(|| refuse("the netlist has no such subcircuit".to_owned()))?;
        let statements = bench::statements(cell, &ports, &document.supplies).map_err(refuse)?;
        let mut bench = |options: &Option<String>| -> Result<Bench, Option<Diagnostic>> {
            let statements: Vec<String> = statements.iter().chain(options).cloned().collect();
            let cards: Vec<Card> = statements.iter().map(|_| cell.card.clone()).collect();
            let (session, loaded) = compile(statements);
            messages.add(loaded, &cards);
            let session = session.filter(|_| !messages.has_errors()).ok_or(None)?;
            Ok(Bench {
                session,
                inputs: cell.model.inputs.len(),
                outputs: cell.model.outputs.len(),
                supplies: volts.clone(),
            })
        };
        let slow = bench(&options[0])?;
        let quick = cell.model.storage.as_ref().map(|_| bench(&options[1])).transpose()?;
        benches.push((slow, quick));
    }
    let celsius = session.deck().parameters.get(TEMPERATURE).copied();
    let title = document.title.clone();
    let title = title.unwrap_or_else(|| session.deck().circuit.title.clone());
    let celsius = celsius
        .ok_or_else(|| Some(error(BAD_STATEMENT, "the netlist has no temperature", start)))?;
    Ok(Cells { document, benches, corner: corner.name, celsius, title })
}

/// A section that the netlist does not read cannot be replaced: the library would be one of another corner.
fn check_sections(session: &Session, corner: &Corner) -> Result<(), Diagnostic> {
    let read = &session.deck().sections;
    let is_read = |name: &str| read.iter().any(|section| section.eq_ignore_ascii_case(name));
    let Some(unknown) = corner.sections.iter().find(|section| !is_read(&section.name)) else {
        return Ok(());
    };
    let message = format!("no `.lib` statement of the netlist reads a section `{}`", unknown.name);
    Err(error(BAD_STATEMENT, message, unknown.span))
}

/// Why a netlist is not one of cells only.
fn unfit(session: &Session) -> Option<String> {
    let deck = session.deck();
    if let Some(element) = deck.main.iter().find(|element| !element.name.text.starts_with("rchar_"))
    {
        let name = &element.name.text;
        return Some(format!(
            "the netlist has the element `{name}` outside of subcircuits; it may only have models \
             and the subcircuits of the cells"
        ));
    }
    let extra = [
        (!deck.analyses.is_empty(), "an analysis"),
        (!deck.measures.is_empty(), "`.meas`"),
        (!deck.steps.is_empty() || !deck.sweeps.is_empty(), "a sweep"),
        (!deck.alterations.is_empty(), "`.alter`"),
    ];
    let (_, what) = extra.iter().find(|(is_there, _)| *is_there)?;
    Some(format!("the netlist has {what}, which means nothing when cells are characterised"))
}

/// The tolerances for small cells, without those that the netlist sets itself.
fn missing_options(own: &Options, wanted: &[(&str, f64)]) -> Option<String> {
    let usual = Options::default();
    let is_free = |(name, _): &&(&str, f64)| match *name {
        "reltol" => own.reltol == usual.reltol,
        "trtol" => own.trtol == usual.trtol,
        "chgtol" => own.chgtol == usual.chgtol,
        "abstol" => own.abstol == usual.abstol,
        "vntol" => own.vntol == usual.vntol,
        _ => own.gmin == usual.gmin,
    };
    let free: Vec<String> =
        wanted.iter().filter(is_free).map(|(name, value)| format!("{name}={value:e}")).collect();
    (!free.is_empty()).then(|| format!(".options {}", free.join(" ")))
}

/// The cells with their netlists, ready to run.
pub struct Cells {
    document: Document,
    /// Each with a second one if it has constraints.
    benches: Vec<(Bench, Option<Bench>)>,
    corner: String,
    celsius: f64,
    title: String,
}

impl Cells {
    /// The names of the cells in the order of the file.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.document.cells.iter().map(|cell| &*cell.name)
    }

    /// The name of the corner.
    #[must_use]
    pub fn corner(&self) -> &str {
        &self.corner
    }

    /// The title of the file, or else that of the netlist.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Simulates all cells. The first problem ends it.
    pub fn run(&self, settings: &Settings<'_>) -> SimResult<Outcome> {
        let document = &self.document;
        let mut notes = Notes::default();
        let total = document.cells.len();
        let mut groups = Vec::new();
        for (cell, benches) in document.cells.iter().zip(&self.benches) {
            groups.push(self.job(cell, benches, settings).run(&document.supplies, &mut notes)?);
            if let Some(watch) = settings.watch {
                watch(&CellDone { name: &cell.name, done: groups.len(), total });
            }
        }
        let sizes = document.cells.iter().map(|cell| cell.loads.len()).collect();
        let default = format!("{}_{}", document.cells[0].name, self.corner);
        let header = emit::Header {
            name: document.library.as_deref().unwrap_or(&default),
            conditions: &self.corner,
            comment: format!(
                "{} - characterised with Ohmic {}",
                self.title,
                env!("CARGO_PKG_VERSION")
            ),
            celsius: self.celsius,
            supplies: &document.supplies,
            thresholds: document.thresholds,
            max_transition: document.slopes.last().copied().unwrap_or(0.0),
        };
        let (slopes, constraints) = (document.slopes.len(), document.constraints.len());
        let mut library = emit::library(&header, slopes, &sizes, constraints);
        groups.into_iter().for_each(|group| library.push(group));
        Ok(Outcome { library, notes: notes.0 })
    }

    fn job<'a>(
        &'a self,
        cell: &'a CellRequest,
        (bench, quick): &'a (Bench, Option<Bench>),
        settings: &Settings<'a>,
    ) -> Job<'a> {
        let document = &self.document;
        let (low, high) = rails(&document.supplies).unwrap_or_default();
        Job {
            cell,
            bench,
            quick: quick.as_ref(),
            scale: Scale {
                thresholds: document.thresholds,
                waveform: &document.waveform,
                low,
                high,
            },
            slopes: &document.slopes,
            constraints: &document.constraints,
            degrade: document.degrade,
            splits_load: document.splits_load,
            threads: settings.jobs,
            cancel: settings.cancel,
        }
    }
}

impl Job<'_> {
    fn run(&self, supplies: &[Supply], notes: &mut Notes) -> SimResult<Group> {
        let readings = self.readings(notes)?;
        let limits = self.limits(notes)?;
        Ok(self.group(&readings, supplies, limits))
    }
}
