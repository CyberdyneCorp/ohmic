//! Elaborates a parsed netlist into a compiled circuit.
//!
//! [`load`] reads a netlist with its includes, evaluates parameters, expands
//! subcircuits and builds the devices. It reports as many mistakes as it can
//! find in one pass, each with a code from [`code`] or
//! [`ohmic_syntax::code`].

mod alter;
mod args;
mod bind;
mod bins;
mod changes;
mod chips;
pub mod code;
mod command;
mod compiled;
pub mod context;
mod coupled;
mod declare;
mod derived;
mod detach;
mod drawing;
mod draws;
mod early;
mod elaborate;
mod element;
mod given;
mod identity;
mod lay;
mod link;
mod losses;
mod main_elements;
mod matrices;
mod memory;
mod model;
mod modules;
mod number_file;
mod numerical;
pub mod outline;
mod outside;
mod parsed;
mod parts;
mod probe;
mod ratings;
mod report;
mod request;
mod scale;
pub mod schematic;
mod scope;
mod shrink;
mod source;
mod touchstone;
mod vendor_model;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use lay::Overlays;
use ohmic_base::{BusSpec, Diagnostic, Dialect, Severity, SimError, SourceId, Span};
use ohmic_device::{
    AnalysisSpec, BuildWarning, Circuit, CircuitLayout, DeviceBatch, ElementKind, ElementSpec,
    EventSide, Layout as _, ModelCard, ParamValue, Ratings,
};
use ohmic_event::{CodeInstance, LineInstance, LineLaw, Primitives, Surroundings};
use ohmic_syntax::{Function, Tree};

pub use changes::{Changes, Sample};
pub use compiled::{NoSource, command_words, compiled_models, source_of};
pub use context::{LoadContext, LoadLimits, ModelCache, ModelLimits, NetlistFiles};
use detach::Port;
use draws::Seed;
pub use draws::{Centred, Distribution, DrawPlace, Drawn, Moved};
use elaborate::{Elaborator, ElementInfo};
pub use main_elements::{MainElement, MainElements};
use modules::Modules;
pub use outline::{Outline, outline};
use outside::OutsideModels;
pub use parsed::{Parsed, SCRIPT};
pub use parts::{Change, OpenPin, Part, PartChange, Pin};
use parts::{Parts, is_fault};
use report::Reports;
use scope::ScopeId;

pub use derived::{Derived, DerivedValue, DeviceQuantity};
pub use shrink::Reduction;
pub use source::decode;

pub use request::{FourierRequest, Save, Step, StepTarget, Sweep, TEMPERATURE, device_name};

/// Zero degrees Celsius in kelvin.
const CELSIUS: f64 = 273.15;

/// A netlist ready to simulate.
#[derive(Clone)]
pub struct Deck {
    /// The compiled circuit.
    pub circuit: Circuit,
    /// How many elements it has, those within subcircuits included. A transfer
    /// function counts once more for each degree, a digital device for each
    /// eight nodes, and its expressions for each 64 terms.
    pub elements: usize,
    /// The analyses in the order written.
    pub analyses: Vec<AnalysisSpec>,
    /// `.meas` statements: the text after the keyword, and where it is.
    pub measures: Vec<(String, Span)>,
    /// The seed of random values, if `.option seedinfo` asks to show it.
    pub shown_seed: Option<u64>,
    /// Whether `.option acct` asks for the time and the size of the analyses.
    pub shows_usage: bool,
    /// The functions that `.func` defines outside of subcircuits, by name.
    pub functions: HashMap<String, Arc<Function>>,
    /// Whether a transient analysis ends once it has all these measurements: `.option autostop`.
    pub stops_when_measured: bool,
    /// `.save`, `.print` and `.plot` variables. Empty means all.
    pub saves: Vec<Save>,
    /// Outputs among them, and among those of `.four`, to be computed from others.
    pub derived: Vec<Derived>,
    /// `.four` statements.
    pub fourier: Vec<FourierRequest>,
    /// `.step` statements. The first one varies fastest.
    pub steps: Vec<Step>,
    /// Sweeps of single analyses. The others run once at every point of
    /// `steps`.
    pub sweeps: Vec<Sweep>,
    /// The titles of the `.alter` blocks of HSPICE, see
    /// [`Changes::alteration`].
    pub alterations: Vec<String>,
    /// What `.option rcfreq` took out of the circuit.
    pub reduction: Option<Reduction>,
    /// Top-level parameters after evaluation, for measurements, and the
    /// circuit temperature as [`TEMPERATURE`].
    pub parameters: HashMap<String, f64>,
    /// The dialect of the netlist, which `.meas` expressions follow too.
    pub dialect: Dialect,
    /// Whether a constant depends on the temperature through `temper`. Then
    /// another temperature needs another compilation.
    pub uses_temperature: bool,
    /// Whether a source is random over time: `trnoise` or `trrandom`.
    pub has_noise_sources: bool,
    /// The length that sizes on elements count in, in metres: `.option scale`.
    pub scale: f64,
    /// The full names of all elements in the order of the netlist, those of subcircuits where
    /// their definition is.
    pub names: Vec<String>,
    /// The full name of the model of every element that has one.
    pub models: HashMap<String, String>,
    /// The full names of all transmission lines. Their parameters change by
    /// [`Changes::lines`] and another compilation.
    pub lines: HashSet<String>,
    /// The elements of the main circuit as statements, without what their
    /// subcircuits contain. [`outline()`] turns them into what a drawing shows.
    pub main: MainElements,
    /// The cards in use by full name.
    pub cards: HashMap<String, Arc<ModelCard>>,
    /// The numbers of a function such as `pulse`, by the names of the source
    /// and the function.
    pub waveforms: HashMap<(String, String), Vec<f64>>,
    /// The vectors at the pins of Verilog modules, each set of nodes once.
    pub buses: Vec<BusSpec>,
    /// The sections that the netlist reads with `.lib file section`, without those that
    /// libraries read themselves. [`Changes::sections`] can replace them.
    pub sections: Vec<String>,
    /// What a tolerance or a fault can change.
    pub changeable: Changeable,
}

/// What a tolerance or a fault can change, and what it has changed.
#[derive(Clone, Debug, Default)]
pub struct Changeable {
    /// The elements with their pins and values, if [`Changes::lists_parts`] asks for them.
    pub parts: Vec<Part>,
    /// The random functions of the netlist, if they are [centred](Changes::centred).
    pub drawn: Vec<Drawn>,
    /// The pin that a fault opened.
    pub open_pin: Option<OpenPin>,
}

impl Deck {
    /// Whether `.op` and `.tran` have the table of `.losses`.
    #[must_use]
    pub fn has_losses(&self) -> bool {
        self.circuit.detached.as_ref().is_some_and(|detached| detached.losses.is_some())
    }

    /// Whether `.op`, `.dc` and `.tran` have the table of `.ratings`.
    #[must_use]
    pub const fn has_ratings(&self) -> bool {
        self.circuit.ratings.report.is_some()
    }

    /// Numbers as the netlist gives them: those of a function of a source such
    /// as `pulse`, or a parameter of a model that is used, by its full name.
    #[must_use]
    pub fn written(&self, name: &str, parameter: &str) -> Option<Vec<f64>> {
        let of_card = || Some(vec![self.cards.get(name)?.params.number(parameter)?]);
        of_card().or_else(|| self.waveforms.get(&(name.to_owned(), parameter.to_owned())).cloned())
    }
}

/// One source text that was read, in [`ohmic_base::SourceId`] order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    /// Where it came from.
    pub path: PathBuf,
    /// Its full text, which copies share.
    pub text: Arc<str>,
}

/// The outcome of loading a netlist: messages, and the texts that they are about.
///
/// The place of a message is a range in one of the texts:
///
/// ```
/// let netlist = "Mistake\nV1 a 0 5\nR1 a 0 1k5\n.op\n.end\n".to_owned();
/// let loaded = ohmic_circuit::load("mistake.cir".into(), netlist, &[]);
///
/// let mistake = &loaded.diagnostics[0];
/// let source = &loaded.sources[mistake.span.source.0 as usize];
/// assert_eq!(mistake.span.line_column(&source.text), (3, 8));
/// assert_eq!(mistake.to_string(), "error[E0202]: `1k5` is neither a number nor a parameter");
/// ```
#[derive(Clone)]
pub struct Loaded {
    /// The deck, unless there were errors. In what `ohmic_session` returns it is
    /// always `None`, because the session has it.
    pub deck: Option<Deck>,
    /// Errors and warnings in source order.
    pub diagnostics: Vec<Diagnostic>,
    /// What is good to know but no reason to worry: the Verilog-A sources that were read in the
    /// place of compiled models.
    pub notes: Vec<String>,
    /// The texts that diagnostics refer to.
    pub sources: Vec<SourceFile>,
    /// The lines of the `.control` blocks, which this crate does not run.
    pub script: Vec<(String, Span)>,
    /// Whether statements such as `.print` or `.meas` ask for results.
    pub shows_results: bool,
    /// The dialect that the netlist was read in.
    pub dialect: Dialect,
    /// How it was read, for a program that reads it again after a change.
    pub context: LoadContext,
}

/// Parses and compiles a netlist. `overrides` replace top-level `.param`
/// values, or the circuit temperature with the name [`TEMPERATURE`]. Includes are resolved relative to the file that contains them,
/// starting from `path`, which need not exist when the text was typed in.
#[must_use]
pub fn load(path: PathBuf, text: String, overrides: &[(String, f64)]) -> Loaded {
    load_changed(path, text, overrides, &Changes::default())
}

/// Like [`load`], with the changes that a script made to the netlist.
#[must_use]
pub fn load_changed(
    path: PathBuf,
    text: String,
    overrides: &[(String, f64)],
    changes: &Changes,
) -> Loaded {
    load_in(path, text, overrides, changes, &LoadContext::default())
}

/// Like [`load_changed`], with limits on what the netlist may read and use.
#[must_use]
pub fn load_in(
    path: PathBuf,
    text: impl Into<Arc<str>>,
    overrides: &[(String, f64)],
    changes: &Changes,
    context: &LoadContext,
) -> Loaded {
    let Parsed { sources, reports, tree, shows_results } =
        Parsed::read(path, text, changes, context);
    let (deck, diagnostics) =
        compile(&sources, reports, Cow::Owned(tree), overrides, changes, context);
    let source::Sources { files, notes, script, dialect, .. } = sources;
    let context = context.clone();
    Loaded { deck, diagnostics, notes, sources: files, script, shows_results, dialect, context }
}

/// The type and the numbers of a model that a file with nothing else describes. As in every netlist
/// the first line is a title. The full name of the model is `name`.
pub fn read_model(
    (path, text): (PathBuf, String),
    name: &str,
    context: &LoadContext,
) -> Result<(String, Vec<(String, f64)>), String> {
    let changes = Changes::default();
    let Parsed { sources, reports, tree, .. } = Parsed::read(path, text, &changes, context);
    let found = elaborate(&sources, reports, Cow::Owned(tree), &[], &changes, context);
    let problems = |diagnostics: Vec<Diagnostic>| {
        let errors = diagnostics.into_iter().filter(|found| found.severity == Severity::Error);
        errors.map(|error| error.message).collect::<Vec<_>>().join("; ")
    };
    let mut elaborator = found.map_err(|reports| problems(reports.finish()))?.0;
    if !elaborator.scopes.has_model(ScopeId::MAIN, name) {
        return Err(format!("there is no model `{name}`"));
    }
    let card = elaborator.scopes.card(ScopeId::MAIN, name);
    let errors = problems(elaborator.scopes.reports.finish());
    let card = card.filter(|_| errors.is_empty()).ok_or(errors)?;
    let mut numbers = Vec::new();
    for (parameter, value) in card.params.iter() {
        match value {
            ParamValue::Number(number) => numbers.push((parameter.to_owned(), *number)),
            _ => return Err(format!("`{parameter}` of `{name}` is not a number")),
        }
    }
    Ok((card.kind.clone(), numbers))
}

/// Compiles statements with these values. A `tree` that is given away is freed on the way.
fn compile(
    sources: &source::Sources,
    reports: Reports,
    tree: Cow<'_, Tree>,
    overrides: &[(String, f64)],
    changes: &Changes,
    context: &LoadContext,
) -> (Option<Deck>, Vec<Diagnostic>) {
    let is_free = |(name, _): &&(String, f64)| !overrides.iter().any(|(given, _)| given == name);
    let changed = changes.parameters.iter().filter(is_free);
    let overrides: Vec<_> = overrides.iter().chain(changed).cloned().collect();
    let resolved = elaborate(sources, reports, tree, &overrides, changes, context);
    match resolved {
        Ok((mut elaborator, parameters)) => {
            let deck = build(&mut elaborator, sources, parameters);
            let at_rest = deck.as_ref().and_then(derived::value_at_rest);
            at_rest.into_iter().for_each(|warning| elaborator.scopes.reports.push(warning));
            (deck, elaborator.scopes.reports.finish())
        }
        Err(reports) => (None, reports.finish()),
    }
}

/// Resolves every statement. An error means that the blocks do not match.
fn elaborate(
    sources: &source::Sources,
    mut reports: Reports,
    tree: Cow<'_, Tree>,
    overrides: &[(String, f64)],
    changes: &Changes,
    context: &LoadContext,
) -> Result<(Elaborator, HashMap<String, f64>), Reports> {
    let Tree { diagnostics, lost_definition, .. } = &*tree;
    // When a library cannot be read, everything it defines would be an error.
    reports.ignore_missing_names = *lost_definition || reports.has_errors();
    // With a block left open, the rest of the netlist is in the wrong place.
    let misplaced = diagnostics.iter().any(|diagnostic| diagnostic.code.starts_with("E03"));
    let incomplete = diagnostics.iter().any(|diagnostic| diagnostic.severity == Severity::Error);
    diagnostics.iter().for_each(|diagnostic| reports.push(diagnostic.clone()));
    if misplaced {
        return Err(reports);
    }
    let outside = OutsideModels::new(&sources.libraries, &mut reports);
    let mut elaborator = Elaborator::new(reports, incomplete);
    elaborator.options.with_noise = changes.with_noise;
    elaborator.scopes.changes = changes.clone();
    elaborator.parts = Parts::new(&changes.parts, changes.lists_parts);
    elaborator.scopes.seed = Seed::of_script(changes);
    elaborator.scopes.outside = outside;
    elaborator.scopes.modules = Modules::new(&sources.modules, context);
    elaborator.scopes.chips = sources.chips.clone();
    elaborator.scopes.context = context.clone();
    sources.folder().clone_into(&mut elaborator.scopes.folder);
    elaborator.scopes.dialect = sources.dialect;
    elaborator.is_from_kicad = sources.is_from_kicad;
    elaborator.early = sources.early.clone();
    elaborator.shrink.script = sources.script.iter().map(|(line, _)| line.clone()).collect();
    elaborator.overlays = Overlays::new(&sources.parasitics);
    let parameters = elaborator.main(tree, overrides);
    Ok((elaborator, parameters))
}

/// Whether there are elements and no errors.
fn is_complete(elaborator: &mut Elaborator) -> bool {
    if elaborator.elements.is_empty() && !elaborator.scopes.reports.has_errors() {
        let start = Span::new(SourceId(0), 0, 0);
        elaborator.scopes.error(code::EMPTY_CIRCUIT, "the netlist has no elements", start);
    }
    !elaborator.scopes.reports.has_errors()
}

/// The options for the devices, which say whether an analysis needs the noise of all of them.
fn options(elaborator: &mut Elaborator) -> ohmic_device::Options {
    elaborator.options.with_noise |=
        elaborator.requests.analyses.iter().any(AnalysisSpec::has_noise);
    elaborator.options.reltol *= elaborator.scopes.changes.tightened.unwrap_or(1.0);
    elaborator.options.clone()
}

/// The elements, and for each the ports of the main circuit behind its terminals.
fn finished_elements(elaborator: &mut Elaborator) -> (Vec<ElementSpec>, Vec<Vec<Option<Port>>>) {
    let drafts = std::mem::take(&mut elaborator.drafts);
    drafts.into_iter().map(|draft| (draft.spec, draft.ports)).unzip()
}

fn changeable(
    elaborator: &mut Elaborator,
    specs: &[ElementSpec],
    layout: &CircuitLayout,
) -> Changeable {
    let digital = &elaborator.digital;
    let name = |node| layout.name(node).to_owned();
    let is_all = elaborator.lines.is_empty() && elaborator.code_drafts.is_empty();
    Changeable {
        parts: elaborator.parts.finish(name, |node| digital.contains_key(&node)),
        drawn: std::mem::take(&mut elaborator.scopes.drawn),
        open_pin: elaborator.parts.open(specs, is_all),
    }
}

/// Hands the elements to the device models, unless there were errors.
fn build(
    elaborator: &mut Elaborator,
    sources: &source::Sources,
    parameters: HashMap<String, f64>,
) -> Option<Deck> {
    if !is_complete(elaborator) {
        return None;
    }
    let (mut specs, ports) = finished_elements(elaborator);
    let main = main_elements(&specs, elaborator);
    let lines = lines(elaborator);
    let cards = cards_in_use(&specs);
    let ratings = ratings(elaborator, &mut specs);
    let wanted = elaborator.requests.losses.map(|window| losses::Wanted::new(window, elaborator));
    let mut layout = std::mem::take(&mut elaborator.layout);
    let changeable = changeable(elaborator, &specs, &layout);
    let is_detached = elaborator.scopes.context.terminal_currents || wanted.is_some();
    let without_devices = is_detached.then(|| layout.clone());
    let options = options(elaborator);
    let mut batches = build_devices(elaborator, &specs, &options, &mut layout)?;
    let vectors = elaborator.primitives.buses();
    let events = build_code_models(elaborator, sources, &specs, &mut layout, &mut batches)?;
    let requests = std::mem::take(&mut elaborator.requests);
    let topology = layout.finish();
    let detached = without_devices.as_ref().and_then(|layout| {
        detach::detach(&detach::Source {
            specs: &specs,
            main: &main,
            ports: &ports,
            instances: &elaborator.main_instances,
            layout,
            options: &options,
            outside: &elaborator.scopes.outside,
            topology: &topology,
            context: &elaborator.scopes.context,
            losses: wanted.as_ref(),
        })
    });
    if let Some(wanted) = wanted.filter(|_| detached.is_none()) {
        wanted.refuse(elaborator);
    }
    let circuit = Circuit {
        title: requests.title.unwrap_or_else(|| sources.title.clone()),
        topology,
        batches,
        options,
        nodesets: requests.nodesets,
        initial_conditions: requests.initial_conditions,
        events,
        detached: detached.map(Box::new),
        ratings,
        identity: identity::of(&specs),
    };
    let (derived, missing) = known(elaborator, &circuit, requests.derived);
    Some(Deck {
        buses: vectors.into_iter().map(|vector| vector.named(&circuit.topology)).collect(),
        circuit,
        main,
        elements: elaborator.elements.len() + elaborator.states,
        derived,
        analyses: requests.analyses,
        measures: requests.measures,
        saves: requests.saves.into_iter().filter(|save| !missing.contains(&save.signal)).collect(),
        fourier: requests.fourier,
        steps: requests.steps,
        sweeps: requests.sweeps,
        shown_seed: requests.shows_seed.then(|| elaborator.scopes.seed.number()),
        shows_usage: requests.shows_usage,
        functions: elaborator.scopes.functions(),
        stops_when_measured: requests.stops_when_measured,
        alterations: sources.alterations(),
        reduction: elaborator.shrink.outcome,
        parameters,
        dialect: sources.dialect,
        uses_temperature: elaborator.scopes.used_temperature,
        has_noise_sources: elaborator.has_noise_sources,
        scale: elaborator.scale,
        names: element_names(std::mem::take(&mut elaborator.elements)),
        models: model_names(&specs, &elaborator.lines),
        lines,
        cards,
        waveforms: std::mem::take(&mut elaborator.written),
        sections: sources.sections.clone(),
        changeable,
    })
}

/// Builds all devices but those with a physical description.
fn build_devices(
    elaborator: &mut Elaborator,
    specs: &[ElementSpec],
    options: &ohmic_device::Options,
    layout: &mut CircuitLayout,
) -> Option<Vec<Box<dyn DeviceBatch>>> {
    let mut warnings = Vec::new();
    let outside = elaborator.scopes.outside.clone();
    let mut allowance = elaborator.scopes.context.allowance();
    let built = outside.build(specs, options, layout, &mut allowance, &mut warnings);
    let batches = built.map_err(|error| reject(elaborator, layout, specs, &error)).ok()?;
    warn(elaborator, &warnings);
    Some(batches)
}

/// Builds the devices with a physical description, which come last.
fn build_numerical(
    elaborator: &mut Elaborator,
    specs: &[ElementSpec],
    layout: &mut CircuitLayout,
) -> Option<Vec<Box<dyn DeviceBatch>>> {
    let mut warnings = Vec::new();
    match numerical::build(specs, &elaborator.options, layout, &mut warnings) {
        Ok(batches) => {
            warn(elaborator, &warnings);
            numerical::warn_of_gaps(elaborator, specs);
            Some(batches)
        }
        Err(error) => {
            reject(elaborator, layout, specs, &error);
            None
        }
    }
}

/// The names of all lines, those that others contain included. Also says what
/// `.sens` leaves out.
fn lines(elaborator: &mut Elaborator) -> HashSet<String> {
    let is_sensitivity =
        |analysis: &AnalysisSpec| matches!(analysis, AnalysisSpec::Sensitivity { .. });
    if elaborator.requests.analyses.iter().any(is_sensitivity) {
        for line in &elaborator.lines {
            if matches!(line.law, LineLaw::Coupled(_) | LineLaw::Sampled(_)) {
                let message = format!(
                    "`.sens` has a column for the length of `{}`, but none for its matrices",
                    line.name
                );
                let span = elaborator.elements[&line.name].span;
                elaborator.scopes.warn(code::INFORMATION_IGNORED, message, span);
            }
        }
    }
    let of_letter = |(name, info): (&String, &ElementInfo)| {
        // What a `U` contains has its name before a `#`.
        let is_line = matches!(info.letter, 't' | 'o' | 'y' | 'p' | 'u') && !name.contains('#');
        is_line.then(|| name.clone())
    };
    let named = elaborator.elements.iter().filter_map(of_letter);
    named.chain(elaborator.lines.iter().map(|line| line.name.clone())).collect()
}

/// The elements that the netlist has, without the parts that are made for others. Nothing needs
/// what is known about each one after that, so the names move out.
fn element_names(elements: HashMap<String, ElementInfo>) -> Vec<String> {
    let own = elements.into_iter().filter(|(name, _)| !name.contains('#') && !is_fault(name));
    let mut names: Vec<(Span, String)> = own.map(|(name, info)| (info.span, name)).collect();
    names.sort_unstable_by(|(a, first), (b, second)| {
        (a.source.0, a.start, first).cmp(&(b.source.0, b.start, second))
    });
    let mut names: Vec<String> = names.into_iter().map(|(_, name)| name).collect();
    // The list has the memory of the longer one that it was made from.
    names.shrink_to_fit();
    names
}

/// Takes the ratings from the devices if they are to be checked.
fn ratings(elaborator: &Elaborator, specs: &mut [ElementSpec]) -> Ratings {
    let (scopes, requests) = (&elaborator.scopes, &elaborator.requests);
    if !scopes.reads_ratings() {
        return Ratings::default();
    }
    let most = requests.most_warnings.unwrap_or(ratings::USUAL_COUNT);
    let report = scopes.reported_ratings;
    Ratings {
        limits: ratings::take(specs, &requests.areas),
        most: if scopes.checks_ratings { most } else { 0 },
        report,
        devices: report.map_or(Vec::new(), |_| losses::rated_devices(specs, elaborator)),
    }
}

fn cards_in_use(specs: &[ElementSpec]) -> HashMap<String, Arc<ModelCard>> {
    let cards = specs.iter().filter_map(|spec| spec.model.as_ref());
    cards.map(|card| (card.name.clone(), Arc::clone(card))).collect()
}

/// The name of the model of every element that has one.
fn model_names(specs: &[ElementSpec], lines: &[LineInstance]) -> HashMap<String, String> {
    let of_spec = |spec: &ElementSpec| Some((spec.name.clone(), spec.model.as_ref()?.name.clone()));
    let of_line = |line: &LineInstance| Some((line.name.clone(), line.law.card()?.name.clone()));
    specs.iter().filter_map(of_spec).chain(lines.iter().filter_map(of_line)).collect()
}

/// The elements of the main circuit, with their models.
fn main_elements(specs: &[ElementSpec], elaborator: &mut Elaborator) -> MainElements {
    let main = std::mem::take(&mut elaborator.main);
    main.finish(&cards_by_element(specs, elaborator))
}

/// The model of every element that has one, code models too, by the name of the element.
fn cards_by_element<'a>(
    specs: &'a [ElementSpec],
    elaborator: &'a Elaborator,
) -> HashMap<&'a str, &'a ModelCard> {
    let of_spec = |spec: &'a ElementSpec| Some((spec.name.as_str(), spec.model.as_deref()?));
    let of_code = elaborator.code_drafts.iter().map(|draft| &draft.instance);
    let of_code = of_code.map(|instance| (instance.name.as_str(), &*instance.model));
    let of_line = |line: &'a LineInstance| {
        // A line that gives its values itself has a card of its own name.
        let card = line.law.card().filter(|card| card.name != line.name)?;
        Some((line.name.as_str(), &**card))
    };
    let of_lines = elaborator.lines.iter().filter_map(of_line);
    specs.iter().filter_map(of_spec).chain(of_code).chain(of_lines).collect()
}

/// The outputs that exist, and the names of the others, which get a warning.
fn known(
    elaborator: &mut Elaborator,
    circuit: &Circuit,
    derived: Vec<Derived>,
) -> (Vec<Derived>, Vec<String>) {
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    let has = derived::quantities_of(circuit);
    let mut without: Option<Lacking> = None;
    for output in derived {
        let is_missing = |wanted: &&DeviceQuantity| !has(&wanted.device, &wanted.quantity);
        if let Some(DeviceQuantity { device, quantity }) =
            output.value.quantities().iter().find(is_missing)
        {
            if output.is_of_option {
                let first = || Lacking { device: device.clone(), span: output.span, count: 0 };
                without.get_or_insert_with(first).count += 1;
                missing.push(output.name);
                continue;
            }
            let message =
                format!("there is no `{quantity}` of a device `{device}`, so this is left out");
            elaborator.scopes.warn(code::UNKNOWN_OUTPUT, message, output.span);
            missing.push(output.name);
        } else {
            found.push(output);
        }
    }
    if let Some(lacking) = without {
        lacking.report(elaborator);
    }
    (found, missing)
}

/// Currents of `.option savecurrents` that the models of some devices do not give.
struct Lacking {
    /// The first of these devices.
    device: String,
    span: Span,
    count: usize,
}

impl Lacking {
    fn report(self, elaborator: &mut Elaborator) {
        let Self { device, span, count } = self;
        let message = format!(
            "the models of some devices, such as `{device}`, do not give the current into every \
             terminal, so {count} currents are left out"
        );
        let warning = Diagnostic::warning(code::UNKNOWN_OUTPUT, message, span);
        let help = "`.probe i(m1)` measures those of an element of the main circuit";
        elaborator.scopes.reports.push(warning.with_help(help));
    }
}

fn follows_time(analysis: &AnalysisSpec) -> bool {
    matches!(analysis, AnalysisSpec::Tran { .. } | AnalysisSpec::PeriodicSteadyState(_))
}

/// Reports each file that an `A` element found only by ignoring upper and lower case.
fn warn_of_names(
    elaborator: &mut Elaborator,
    instances: &[CodeInstance],
    renamed: &[(String, String)],
) {
    let mut seen = HashSet::new();
    for (name, message) in renamed.iter().filter(|(name, _)| seen.insert(name.clone())) {
        let names_it = |instance: &&CodeInstance| {
            let mut values = instance.model.params.iter();
            values.any(
                |(_, value)| matches!(value, ohmic_device::ParamValue::Text(text) if text == name),
            )
        };
        if let Some(instance) = instances.iter().find(names_it) {
            let span = elaborator.elements[&instance.name].span;
            elaborator.scopes.warn(code::OTHER_CASE, message.as_str(), span);
        }
    }
}

/// When the longest transient analysis ends.
fn stop_time(analyses: &[AnalysisSpec]) -> Option<f64> {
    let stops = analyses.iter().filter_map(|analysis| match analysis {
        AnalysisSpec::Tran { stop, .. } => Some(*stop),
        _ => None,
    });
    stops.reduce(f64::max)
}

/// Builds the `A` elements and the lines, and then what has to be last. The outer `None` means
/// that an error was reported.
#[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
fn build_code_models(
    elaborator: &mut Elaborator,
    sources: &source::Sources,
    specs: &[ElementSpec],
    layout: &mut CircuitLayout,
    batches: &mut Vec<Box<dyn DeviceBatch>>,
) -> Option<Option<Box<dyn EventSide>>> {
    let drafts = std::mem::take(&mut elaborator.code_drafts);
    let instances: Vec<CodeInstance> = drafts.into_iter().map(|draft| draft.instance).collect();
    let lines = std::mem::take(&mut elaborator.lines);
    let primitives = elaborator.primitives.take();
    let no_primitives = Primitives::default();
    let repeats = RefCell::new(source::Repeats::new(elaborator.scopes.context.limits));
    let context = elaborator.scopes.context.clone();
    let renamed: RefCell<Vec<(String, String)>> = RefCell::default();
    let read = |name: &str| {
        let (text, warning) = sources.read_beside(name, &context)?;
        renamed.borrow_mut().extend(warning.map(|warning| (name.to_owned(), warning)));
        repeats.borrow_mut().count(text)
    };
    let is_meter = |instance: &CodeInstance| matches!(&*instance.model.kind, "cmeter" | "lmeter");
    // What these find may depend on the temperature.
    let has_meters = instances.iter().any(is_meter);
    elaborator.scopes.used_temperature |= has_meters;
    let options = elaborator.options.clone();
    // Only meters ask for sizes, for which the elements are built once more.
    let scratch = RefCell::new(if has_meters { layout.clone() } else { CircuitLayout::new() });
    let size_of =
        |spec: &ElementSpec| ohmic_models::storage_size(spec, &options, &mut *scratch.borrow_mut());
    let analyses = &elaborator.requests.analyses;
    let is_at_rest = |analysis| matches!(analysis, &AnalysisSpec::Op | &AnalysisSpec::Dc(_));
    let surroundings = Surroundings {
        elements: specs,
        size_of: &size_of,
        stop_time: stop_time(analyses),
        has_time: analyses.iter().any(follows_time),
        always_at_rest: analyses.iter().all(is_at_rest),
        options: &options,
        read_file: &read,
        cancel: &elaborator.scopes.context.cancel.clone(),
        most_cells: elaborator.scopes.context.limits.elements,
        primitives: &primitives,
    };
    let built = ohmic_event::build(&instances, &lines, layout, surroundings);
    warn_of_names(elaborator, &instances, &renamed.take());
    match built {
        Ok(built) => {
            batches.extend(built.batches);
            for (instance, message) in built.warnings {
                let span = elaborator.elements[&instance].span;
                elaborator.scopes.warn(code::INFORMATION_IGNORED, message, span);
            }
            batches.extend(build_numerical(elaborator, specs, layout)?);
            Some(built.events)
        }
        Err(SimError::Cancelled) if elaborator.scopes.is_stopped() => None,
        Err(first) => {
            let alone =
                |instances: &[CodeInstance], lines: &[LineInstance], primitives: &Primitives| {
                    let mut layout = layout.clone();
                    let surroundings = Surroundings { primitives, ..surroundings };
                    ohmic_event::build(instances, lines, &mut layout, surroundings).err()
                };
            let shared = || Primitives {
                constants: primitives.constants.clone(),
                open: primitives.open.clone(),
                options: primitives.options,
                ..Primitives::default()
            };
            let of_models = instances.chunks(1).filter_map(|one| alone(one, &[], &no_primitives));
            let of_lines = lines.chunks(1).filter_map(|one| alone(&[], one, &no_primitives));
            let of_primitives = primitives.devices.iter().filter_map(|device| {
                alone(&[], &[], &Primitives { devices: vec![device.clone()], ..shared() })
            });
            let of_inputs = primitives.inputs.iter().filter_map(|input| {
                alone(&[], &[], &Primitives { inputs: vec![input.clone()], ..shared() })
            });
            let of_outputs = primitives.outputs.iter().filter_map(|output| {
                alone(&[], &[], &Primitives { outputs: vec![output.clone()], ..shared() })
            });
            let errors = of_models.chain(of_lines).chain(of_primitives);
            let errors = errors.chain(of_inputs).chain(of_outputs).collect();
            report_devices(elaborator, errors, &first);
            None
        }
    }
}

/// Reports the warnings of the device models at the parameters they name.
fn warn(elaborator: &mut Elaborator, warnings: &[BuildWarning]) {
    if warnings.is_empty() {
        return;
    }
    let models = model::in_use(&elaborator.scopes);
    let place = |warning: &BuildWarning| {
        let command = models.get(warning.model.as_deref()?)?;
        model::parameter_span(command, &warning.parameter)
    };
    let places: Vec<Option<Span>> = warnings.iter().map(place).collect();
    for (warning, place) in warnings.iter().zip(places) {
        let element = || elaborator.elements.get(&warning.instance).map(|element| element.span);
        let span = place.or_else(element).unwrap_or(Span::new(SourceId(0), 0, 0));
        elaborator.scopes.warn(code::INFORMATION_IGNORED, warning.message.clone(), span);
    }
}

/// Reports the errors of the device models at the elements they name. The
/// models stop at the first one, so each element is tried alone, as long as all of them
/// together take no more work than a circuit may. A coupling is nothing without its inductors.
/// A mistake in a model is reported only
/// at the first element that uses it.
fn reject(
    elaborator: &mut Elaborator,
    layout: &mut CircuitLayout,
    specs: &[ElementSpec],
    first: &SimError,
) {
    let outside = elaborator.scopes.outside.clone();
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut allowance = elaborator.scopes.context.allowance();
    let is_coupling = |spec: &&ElementSpec| matches!(spec.kind, ElementKind::Coupling { .. });
    for spec in specs.iter().filter(|spec| !is_coupling(spec)) {
        if elaborator.scopes.is_stopped() {
            return;
        }
        let one = std::slice::from_ref(spec);
        let options = &elaborator.options;
        let result = outside.build(one, options, layout, &mut allowance, &mut warnings);
        errors.extend(result.err());
        errors.extend(numerical::build(one, options, layout, &mut warnings).err());
        if allowance.values == 0 {
            break;
        }
    }
    report_devices(elaborator, errors, first);
    warn(elaborator, &warnings);
}

/// Reports errors at the elements they name, and equal ones only once. Without any, an
/// element is wrong only together with others, and `first` tells which.
fn report_devices(elaborator: &mut Elaborator, errors: Vec<SimError>, first: &SimError) {
    let mut seen = HashSet::new();
    let joint = errors.is_empty().then_some(first);
    for error in errors.iter().chain(joint) {
        let SimError::Device { instance, message } = error else { continue };
        if let Some(element) = elaborator.elements.get(instance)
            && seen.insert(message.clone())
        {
            let span = element.span;
            elaborator.scopes.error(code::REJECTED_ELEMENT, error.to_string(), span);
        }
    }
    if seen.is_empty() {
        let start = Span::new(SourceId(0), 0, 0);
        elaborator.scopes.error(code::REJECTED_ELEMENT, first.to_string(), start);
    }
}

#[cfg(test)]
mod tests;
mod verilog;
