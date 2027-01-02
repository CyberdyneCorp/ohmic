//! One circuit of a script, on the simulator of Ohmic.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use ohmic_base::{CancelToken, Diagnostic, Severity, SimResult, SimWarning};
use ohmic_device::{AnalysisSpec, DcSweep, Options};
use ohmic_results::{FilePart, MemorySink, Notes, Observer, Progress, Run, Table, Work};
use ohmic_session::{
    AfterStep, Changes, DeviceSetting, Dialect, LoadContext, Loaded, NetlistFiles, PausedTransient,
    Pauses, Session, Texts, decode, device_name,
};

use ohmic_circuit::code::NO_SOURCE;

use crate::device;
use crate::kept_files::KeptFiles;
use crate::lexer::{Line, Place};
use crate::model_files::ModelFiles;
use crate::pausing::{Pausing, Watch};
use crate::simulator::{DeviceInfo, Outcome, Switch, Usage};

/// The code of the warning that a script is not run.
pub const SCRIPT_SKIPPED: &str = "W0101";

/// Functions of time that sources have.
const WAVEFORMS: [&str; 9] =
    ["pulse", "sin", "sine", "exp", "pwl", "sffm", "am", "trnoise", "trrandom"];

/// The order in which ngspice runs the analyses of a netlist. The last one
/// leaves the current plot.
const ORDER: [&str; 10] = ["ac", "dc", "op", "tran", "pz", "tf", "disto", "noise", "sens", "sp"];

/// Which values the random functions of a netlist take.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Draw {
    /// The seed that `setseed` chose.
    pub(crate) seed: Option<u64>,
    /// How often a circuit took new values since then.
    pub(crate) run: u64,
}

/// A netlist with the changes that scripts made to it.
///
/// Each analysis compiles the netlist with its statement in place of the ones
/// written there, because the shape of some sources depends on the times of
/// `tran`. Changes made by the script are repeated on the new circuit.
#[derive(Clone)]
pub(crate) struct Circuit {
    path: PathBuf,
    text: Arc<str>,
    title: String,
    files: Vec<PathBuf>,
    shows_results: bool,
    /// Parameters that `.csparam` gives to scripts.
    shared: Vec<String>,
    /// Parameters fixed from outside, which `.step` leaves alone.
    parameters: Vec<(String, f64)>,
    /// Parameters that `alterparam` changes at the next reset. They stand for
    /// the values written in the netlist, so `.step` still varies them.
    altered_parameters: Vec<(String, f64)>,
    /// The same for parameters of subcircuits: subcircuit, parameter, value.
    altered_subcircuits: Vec<(String, String, f64)>,
    options: Vec<String>,
    /// The seed and the run of random functions such as `agauss`.
    draw: Draw,
    /// How many analyses ran with noise sources. Each takes new random values.
    noise_run: u64,
    switches: Vec<Switch>,
    /// `.save i(r1)` for each current that the script saves. The analyses of the netlist after the
    /// script do without.
    currents: Vec<String>,
    /// Whether the last analysis had noise sources.
    was_random: bool,
    changes: Changes,
    /// How the netlist is read, with its dialect.
    context: LoadContext,
    /// Its files as they were at first.
    kept: Arc<dyn NetlistFiles>,
    /// What they say, which does not change.
    texts: Texts,
    settings: Vec<DeviceSetting>,
    /// How often anything changed.
    edits: usize,
    /// The circuit for a statement, until something changes.
    compiled: Option<(Option<String>, Session)>,
    /// The last results that devices can be evaluated at, and the sweeps that
    /// made them.
    last: Option<(Table, Vec<DcSweep>)>,
    /// What the analyses warned of and nobody has read yet.
    notes: Notes,
    /// What was said about the netlist: what has no effect, and what is not possible.
    known: Vec<String>,
    /// The same that came up with the statement of a script and nobody has read yet.
    news: Vec<String>,
    /// Tests in the circuit that have failed.
    failures: Vec<String>,
    cancel: CancelToken,
}

/// How to read a netlist again that was read with `context`. Nothing stops that but the script.
pub(crate) fn again(context: &LoadContext, dialect: Dialect) -> LoadContext {
    let cancel = CancelToken::default();
    LoadContext { dialect: Some(dialect), terminal_currents: false, cancel, ..context.clone() }
}

/// The lines of the `.control` blocks of a netlist, with their places.
/// `ohmic_circuit` warns that it does not run them; that is
/// [`SCRIPT_SKIPPED`].
#[must_use]
pub fn script_lines(loaded: &Loaded) -> Vec<Line> {
    let names: Vec<Rc<str>> =
        loaded.sources.iter().map(|file| file.path.display().to_string().into()).collect();
    let line = |(text, span): &(String, ohmic_base::Span)| {
        let source = span.source.0 as usize;
        let place = Place {
            file: names.get(source).cloned().unwrap_or_else(|| "?".into()),
            line: loaded.sources.get(source).map_or(0, |file| span.line_column(&file.text).0),
        };
        Line { text: text.clone(), place }
    };
    loaded.script.iter().map(line).collect()
}

impl Circuit {
    /// Prepares a netlist that was read before. `parameters` are the values
    /// that replaced those of its `.param`.
    pub(crate) fn new(loaded: &Loaded, parameters: &[(String, f64)], cancel: &CancelToken) -> Self {
        let main = loaded.sources.first();
        let text: Arc<str> = main.map(|file| Arc::clone(&file.text)).unwrap_or_default();
        Self {
            path: main.map(|file| file.path.clone()).unwrap_or_default(),
            title: text.lines().next().unwrap_or_default().trim().to_owned(),
            text,
            files: loaded.sources.iter().map(|file| file.path.clone()).collect(),
            shows_results: loaded.shows_results,
            shared: shared_parameters(loaded),
            parameters: parameters.to_vec(),
            altered_parameters: Vec::new(),
            altered_subcircuits: Vec::new(),
            options: Vec::new(),
            draw: Draw::default(),
            noise_run: 0,
            switches: Vec::new(),
            currents: Vec::new(),
            was_random: false,
            changes: Changes::default(),
            context: again(&loaded.context, loaded.dialect),
            kept: Arc::new(KeptFiles::new(&loaded.sources, Arc::clone(&loaded.context.files))),
            texts: Texts::default(),
            settings: Vec::new(),
            edits: 0,
            compiled: None,
            last: None,
            notes: Notes::default(),
            known: remarks(loaded).collect(),
            news: Vec::new(),
            failures: Vec::new(),
            cancel: cancel.clone(),
        }
    }

    /// Keeps the warnings about compiled models without a source, which only the program that
    /// reads the first netlist shows by itself.
    pub(crate) fn tell_of_models(&mut self, loaded: &Loaded) {
        let found = loaded.diagnostics.iter().filter(|found| found.code == NO_SOURCE);
        self.news.extend(found.map(|found| {
            let help = found.help.as_deref().unwrap_or_default();
            format!("{}; {help}", found.message)
        }));
    }

    /// Whether the netlist asks for results by `.print` or a similar
    /// statement. Then ngspice runs its analyses after the script.
    pub(crate) const fn shows_results(&self) -> bool {
        self.shows_results
    }

    /// The circuit with the changes that scripts made, to run the analyses of
    /// the netlist on it.
    pub(crate) fn session(&self) -> Result<Session, String> {
        self.build(None)
    }

    /// Frees what can be computed again.
    pub(crate) fn rest(&mut self) {
        self.changed();
    }

    /// The circuit with `statement` as its only analysis, or with its own.
    fn compile(&mut self, statement: Option<&str>) -> Result<&mut Session, String> {
        let usable = self.compiled.take().filter(|(known, _)| known.as_deref() == statement);
        let session = match usable {
            Some((_, session)) => session,
            None => {
                let (session, loaded) = self.load(statement, &self.currents)?;
                self.report(&loaded);
                session
            }
        };
        let known = statement.map(ToOwned::to_owned);
        Ok(&mut self.compiled.insert((known, session)).1)
    }

    /// Keeps what there is to say about the netlist only with the present statement and changes, once.
    fn report(&mut self, loaded: &Loaded) {
        for message in remarks(loaded) {
            if !self.known.contains(&message) {
                self.known.push(message.clone());
                self.news.push(message);
            }
        }
    }

    fn build(&self, statement: Option<&str>) -> Result<Session, String> {
        self.load(statement, &[]).map(|(session, _)| session)
    }

    /// The circuit with more statements, and what there is to say about its netlist.
    fn load(&self, statement: Option<&str>, more: &[String]) -> Result<(Session, Loaded), String> {
        let mut changes = self.changes.clone();
        changes.noise_run = self.noise_run;
        changes.no_noise_over_time = self.switches.contains(&Switch::NoNoiseOverTime);
        changes.noisy_expressions = self.switches.contains(&Switch::NoisyExpressions);
        (changes.seed, changes.random_run) = (self.draw.seed, self.draw.run);
        changes.replace_analyses = statement.is_some();
        changes.statements.clone_from(&self.options);
        changes.statements.extend(statement.map(|statement| format!(".{statement}")));
        changes.statements.extend_from_slice(more);
        let (path, text) = (self.path.clone(), Arc::clone(&self.text));
        let context = LoadContext { files: Arc::clone(&self.kept), ..self.context.clone() };
        let (session, loaded) =
            Session::parse_again(path, text, &self.parameters, &changes, context, &self.texts);
        let Some(mut session) = session else { return Err(errors(&loaded)) };
        for setting in &self.settings {
            session.alter(setting).map_err(|error| error.to_string())?;
        }
        Ok((session, loaded))
    }

    /// Runs `statement`, or the analyses that are part of the netlist.
    pub(crate) fn run(
        &mut self,
        statement: Option<&str>,
        files: &mut ModelFiles,
        pausing: &Pausing,
    ) -> (Outcome, Option<Waiting>) {
        if self.was_random {
            // The next analysis takes new random values.
            self.noise_run += 1;
            self.changed();
        }
        let session = match self.compile(statement) {
            Ok(session) => session,
            Err(error) => return (Outcome::failed(error), None),
        };
        let analyses = in_order(session);
        if analyses.is_empty() {
            self.news.push("the netlist asks for no analysis, so `run` has no effect".to_owned());
            return (Outcome::default(), None);
        }
        let statement = statement.map(ToOwned::to_owned);
        let plan = Plan { statement, analyses: analyses.into(), points: 0 };
        self.carry_out(plan, None, files, pausing)
    }

    /// Goes on with an analysis that paused, and with those after it.
    pub(crate) fn resume(
        &mut self,
        Waiting { plan, transient, edits }: Waiting,
        files: &mut ModelFiles,
        pausing: &Pausing,
    ) -> (Outcome, Option<Waiting>) {
        let from = (transient, edits != self.edits);
        let (mut outcome, waiting) = self.carry_out(plan, Some(from), files, pausing);
        outcome.continues = true;
        (outcome, waiting)
    }

    /// The bytes of a file with which an analysis goes on later.
    pub(crate) fn write_snapshot(&mut self, waiting: &mut Waiting) -> Result<Vec<u8>, String> {
        if waiting.edits != self.edits {
            return Err("the circuit has changed since the analysis paused; `resume` first".into());
        }
        if let Some(DeviceSetting { instance, .. }) = self.settings.first() {
            return Err(format!(
                "`alter` changed `{instance}`, which `snload` would not find in the netlist; write \
                 the new value there"
            ));
        }
        let Plan { statement, analyses, points } = &waiting.plan;
        let text = statement.clone().unwrap_or_default();
        let mut bytes = format!("{SNAPSHOT}{} {points} {text}\n", analyses.len()).into_bytes();
        let session = self.compile(statement.as_deref())?;
        let written = waiting.transient.write(&session.deck().circuit, &mut bytes);
        written.map(|()| bytes).map_err(|error| error.to_string())
    }

    /// Reads an analysis of this circuit from such a file, which can hold anything.
    pub(crate) fn read_snapshot(&mut self, file: &mut dyn Read) -> Result<Waiting, String> {
        let mut file = BufReader::new(file);
        let mut line = Vec::new();
        let first = file.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line);
        first.map_err(|error| error.to_string())?;
        let (count, points, statement) = std::str::from_utf8(&line)
            .ok()
            .and_then(|line| line.strip_prefix(SNAPSHOT)?.strip_suffix('\n'))
            .and_then(|line| {
                let mut parts = line.splitn(3, ' ');
                let mut number = || parts.next()?.parse::<usize>().ok();
                Some((number()?, number()?, parts.next()?.to_owned()))
            })
            .ok_or("this is no snapshot of Ohmic")?;
        let statement = Some(statement).filter(|statement| !statement.is_empty());
        if statement.as_ref().is_some_and(|statement| !statement.starts_with("tran ")) {
            return Err("the snapshot is damaged: it belongs to no transient analysis".to_owned());
        }
        let session = self.compile(statement.as_deref())?;
        let mut analyses: VecDeque<AnalysisSpec> = in_order(session).into();
        while analyses.len() > count {
            analyses.pop_front();
        }
        let first = analyses.front().filter(|_| analyses.len() == count);
        let first = first.ok_or("the snapshot belongs to a netlist with other analyses")?;
        let transient = PausedTransient::read(&session.deck().circuit, first, &mut file)
            .map_err(|error| error.to_string())?;
        let plan = Plan { statement, analyses, points };
        Ok(Waiting { plan, transient, edits: self.edits })
    }

    /// Runs analyses in turn. The first one may go on from where it paused.
    fn carry_out(
        &mut self,
        mut plan: Plan,
        mut from: Option<(PausedTransient, bool)>,
        files: &mut ModelFiles,
        pausing: &Pausing,
    ) -> (Outcome, Option<Waiting>) {
        self.last = None;
        let edits = self.edits;
        let cancel = self.cancel.clone();
        let mut scribe = Scribe { notes: Notes::default(), work: Work::default(), files };
        let session = match self.compile(plan.statement.as_deref()) {
            Ok(session) => session,
            Err(error) => return (Outcome::failed(error), None),
        };
        let is_random = session.deck().has_noise_sources;
        let begun = Instant::now();
        let mut outcome = Outcome::default();
        let mut news = Vec::new();
        let mut transient = None;
        let mut sweeps = Vec::new();
        while let Some(analysis) = plan.analyses.front().cloned() {
            let mut sink = MemorySink::default();
            let mut run = Run { sink: &mut sink, observer: &mut scribe, cancel: &cancel };
            if from.is_none() {
                plan.points = 0;
            }
            let result =
                run_one(session, &analysis, from.take(), (pausing, &mut plan.points), &mut run);
            if let AnalysisSpec::Tran { step, start, stop, .. } = analysis {
                outcome.transient = Some([step, start, stop]);
            }
            sweeps = match analysis {
                AnalysisSpec::Dc(ref sweeps) => sweeps.clone(),
                _ => Vec::new(),
            };
            outcome.tables.append(&mut sink.into_tables());
            match result {
                Ok((paused, unknown)) => {
                    news.extend(unknown);
                    transient = paused;
                }
                Err(error) => {
                    outcome.error = Some(format!("`{}` failed: {error}", analysis.name()));
                    break;
                }
            }
            if transient.is_some() {
                break;
            }
            plan.analyses.pop_front();
        }
        outcome.usage = usage(session, begun, scribe.work);
        self.news.append(&mut news);
        self.was_random = is_random;
        self.notes = scribe.notes;
        let usable = |table: &&Table| {
            matches!(table.info.analysis, "op" | "dc" | "tran") && table.rows() > 0
        };
        self.last = outcome.tables.last().filter(usable).map(|table| (table.clone(), sweeps));
        outcome.waits_at = transient.as_ref().map(PausedTransient::time);
        (outcome, transient.map(|transient| Waiting { plan, transient, edits }))
    }

    /// Changes an inductor or a coupling before the netlist is compiled, so that the
    /// mutual inductances follow.
    fn alter_magnetics(
        &mut self,
        device: &str,
        value: f64,
        list: impl Fn(&mut Changes) -> &mut Vec<(String, f64)>,
    ) -> Result<(), String> {
        if !value.is_finite() {
            return Err(format!("the value of `{device}` cannot be {value}"));
        }
        let kept = list(&mut self.changes).clone();
        list(&mut self.changes).retain(|(name, _)| name != device);
        list(&mut self.changes).push((device.to_owned(), value));
        let result = self.build(None).map(|_| ());
        if result.is_err() {
            *list(&mut self.changes) = kept;
        }
        self.changed();
        result
    }

    /// Changes a parameter of the model with this full name.
    fn change_model(&mut self, model: String, parameter: &str, value: f64) -> Result<(), String> {
        if parameter == "level" {
            return Err(format!("the `level` of `{model}` cannot be changed"));
        }
        let kept = self.changes.models.clone();
        self.changes.models.retain(|(name, known, _)| *name != model || known != parameter);
        self.changes.models.push((model, parameter.to_owned(), value));
        let result = self.load(None, &[]).and_then(|(_, loaded)| has_effect(&loaded, parameter));
        if result.is_err() {
            self.changes.models = kept;
        }
        self.changed();
        result
    }

    /// Changes all numbers of a model at once. Returns what there is to say about them.
    pub(crate) fn alter_model_from(
        &mut self,
        model: &str,
        path: &Path,
    ) -> Result<Vec<String>, String> {
        let text = std::fs::read(path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        let full_name = model.replace(':', ".");
        // A model in a subcircuit has the short name in the file.
        let name = full_name.rsplit('.').next().unwrap_or(&full_name);
        let deck = self.compile(None)?.deck();
        let card = deck.cards.get(&full_name);
        let card = card.ok_or_else(|| format!("no element uses a model `{model}`"))?;
        let (kind, level) = (card.kind.clone(), card.params.number("level"));
        let context = self.context.clone();
        let (new_kind, numbers) =
            ohmic_circuit::read_model((path.to_owned(), decode(text)), name, &context)
                .map_err(|error| format!("`{}`: {error}", path.display()))?;
        let new_level = numbers.iter().find(|(name, _)| name == "level").map(|(_, level)| *level);
        if new_kind != kind || new_level.is_some_and(|new| Some(new) != level) {
            return Err(format!(
                "the model `{model}` in `{}` has another type or level",
                path.display()
            ));
        }
        let kept = self.changes.models.clone();
        for (parameter, value) in numbers.into_iter().filter(|(name, _)| name != "level") {
            let models = &mut self.changes.models;
            models.retain(|(name, known, _)| (name, known) != (&full_name, &parameter));
            models.push((full_name.clone(), parameter, value));
        }
        let result = self.load(None, &[]);
        if result.is_err() {
            self.changes.models = kept;
        }
        self.changed();
        let loaded = result?.1;
        let is_new = |message: &String| !self.known.contains(message);
        Ok(left_out(&loaded).filter(is_new).collect())
    }

    /// Turns something on or off from the next analysis on.
    pub(crate) fn switch(&mut self, switches: &[Switch]) {
        if self.switches != switches {
            self.switches = switches.to_vec();
            self.changed();
        }
    }

    /// Measures the currents through these elements from the next analysis on.
    pub(crate) fn measure(&mut self, elements: &[String]) {
        let currents: Vec<String> =
            elements.iter().map(|name| format!(".save i({name})")).collect();
        if self.currents != currents {
            self.currents = currents;
            self.last = None;
            self.changed();
        }
    }

    /// Forgets the compiled circuit, because it is no longer right.
    fn changed(&mut self) {
        self.edits += 1;
        self.compiled = None;
    }
}

/// The analyses in the order in which `run` takes them.
fn in_order(session: &Session) -> Vec<AnalysisSpec> {
    let mut analyses = session.analyses().to_vec();
    analyses.sort_by_key(|analysis| {
        ORDER.iter().position(|name| *name == analysis.name()).unwrap_or(ORDER.len())
    });
    analyses
}

/// How a snapshot begins. The rest of its first line are the number of analyses that are left, that of
/// the points so far, and the statement of the script, if there is one. The engine writes what
/// follows.
const SNAPSHOT: &str = "Ohmic transient analysis ";

/// Bytes in that line.
const LONGEST_LINE: u64 = 4096;

/// Analyses that are still to run.
struct Plan {
    /// The one that the script gave, or none for those of the netlist.
    statement: Option<String>,
    analyses: VecDeque<AnalysisSpec>,
    /// How many points the first one has computed.
    points: usize,
}

/// A transient analysis that waits for `resume`, and what comes after it.
pub(crate) struct Waiting {
    plan: Plan,
    transient: PausedTransient,
    /// How often the circuit had changed by then.
    edits: usize,
}

/// Runs one analysis, or goes on with it. Returns where it paused, and what there is to say about
/// `stop`.
fn run_one(
    session: &mut Session,
    analysis: &AnalysisSpec,
    from: Option<(PausedTransient, bool)>,
    (pausing, points): (&Pausing, &mut usize),
    run: &mut Run<'_>,
) -> SimResult<(Option<PausedTransient>, Vec<String>)> {
    let has_pauses = !pausing.stops.is_empty() || pausing.steps.is_some();
    if !matches!(analysis, AnalysisSpec::Tran { .. }) || !(has_pauses || from.is_some()) {
        session.run(analysis, run)?;
        let name = analysis.name();
        let message =
            || format!("`stop` and `step` only interrupt `tran`, so `{name}` ran to its end");
        return Ok((None, has_pauses.then(message).into_iter().collect()));
    }
    let is_due = AtomicBool::new(false);
    let mut sink = Watch::new(&mut *run.sink, pausing, &is_due, points);
    let mut run = Run { sink: &mut sink, observer: &mut *run.observer, cancel: run.cancel };
    let mut after_step = || match is_due.swap(false, Ordering::Relaxed) {
        true => AfterStep::Pause,
        false => AfterStep::GoOn,
    };
    let mut pauses =
        Pauses { times: &pausing.times(), after_step: Some(&mut after_step), ..Pauses::default() };
    let paused = match from {
        Some(from) => session.resume_transient(analysis, from, &mut pauses, &mut run)?,
        None => {
            session.warn_about_external(run.observer);
            session.begin_transient(analysis, &mut pauses, &mut run)?
        }
    };
    let message = |name| format!("`stop`: the analysis has no result `{name}`");
    Ok((paused, sink.unknown.into_iter().map(message).collect()))
}

/// What a run has taken since it began.
fn usage(session: &Session, begun: Instant, work: Work) -> Usage {
    let circuit = &session.deck().circuit;
    let Options { temperature, nominal_temperature, .. } = circuit.options;
    Usage {
        seconds: begun.elapsed().as_secs_f64(),
        work,
        equations: circuit.topology.unknowns.len(),
        temperatures: [temperature, nominal_temperature].map(|kelvin| kelvin - 273.15),
    }
}

/// Keeps what an analysis says, and writes the files of its models.
struct Scribe<'a> {
    notes: Notes,
    work: Work,
    files: &'a mut ModelFiles,
}

impl Observer for Scribe<'_> {
    fn progress(&mut self, progress: &Progress) {
        if let Progress::Finished(work) = progress {
            self.work = self.work.plus(work);
        }
        self.notes.progress(progress);
    }

    fn warning(&mut self, warning: &SimWarning) {
        self.notes.warning(warning);
    }

    fn file(&mut self, part: &FilePart<'_>) -> Result<(), String> {
        self.files.take(part)
    }
}

/// The messages that a statement or change of a script can bring up: couplings that are not possible,
/// results that are no small signals, currents that cannot be saved, and parts of the netlist that
/// have no effect.
fn remarks(loaded: &Loaded) -> impl Iterator<Item = String> {
    use ohmic_circuit::code::{GIVES_ENERGY, UNKNOWN_OUTPUT, VALUE_AT_REST};
    let is_of_script = |found: &Diagnostic| {
        let file = loaded.sources.get(found.span.source.0 as usize);
        file.is_some_and(|file| file.path == Path::new(ohmic_circuit::SCRIPT))
    };
    let counts = move |found: &&Diagnostic| match found.code {
        GIVES_ENERGY | VALUE_AT_REST => true,
        UNKNOWN_OUTPUT => is_of_script(found),
        _ => false,
    };
    let found = loaded.diagnostics.iter().filter(counts);
    left_out(loaded).chain(found.map(|found| found.message.clone()))
}

/// The messages about parts of the netlist that have no effect.
fn left_out(loaded: &Loaded) -> impl Iterator<Item = String> {
    let is_ignored = |found: &&Diagnostic| found.code == ohmic_circuit::code::INFORMATION_IGNORED;
    loaded.diagnostics.iter().filter(is_ignored).map(|found| found.message.clone())
}

/// Fails when a model of the netlist leaves this parameter out.
fn has_effect(loaded: &Loaded, parameter: &str) -> Result<(), String> {
    let start = format!("`{parameter}` has no effect");
    left_out(loaded).find(|message| message.starts_with(&start)).map_or(Ok(()), Err)
}

/// The names that `.csparam name = value` defines.
fn shared_parameters(loaded: &Loaded) -> Vec<String> {
    let lines = loaded.sources.iter().flat_map(|file| file.text.lines());
    let name = |line: &str| {
        let line = line.trim().to_ascii_lowercase();
        let (name, _) = line.strip_prefix(".csparam")?.split_once('=')?;
        Some(name.trim().to_owned())
    };
    lines.filter_map(name).collect()
}

/// The errors of a netlist as one message.
pub(crate) fn errors(loaded: &Loaded) -> String {
    let errors = loaded.diagnostics.iter().filter(|found| found.severity == Severity::Error);
    let messages: Vec<&str> = errors.map(|found| found.message.as_str()).collect();
    messages.join("; ")
}

/// Whether nothing is wrong with a netlist but that it has no elements.
#[must_use]
pub fn is_empty(loaded: &Loaded) -> bool {
    let mut errors = loaded.diagnostics.iter().filter(|found| found.severity == Severity::Error);
    let first = errors.next();
    first.is_some_and(|error| error.code == ohmic_circuit::code::EMPTY_CIRCUIT)
        && errors.next().is_none()
}

/// The parameter that `alter r1 = 1k` changes.
fn main_parameter(device: &str) -> Option<&'static str> {
    let own = device.rsplit('.').next().unwrap_or(device);
    Some(match own.chars().next()? {
        'r' => "resistance",
        'c' => "capacitance",
        'l' => "inductance",
        'v' | 'i' => "dc",
        'e'..='h' => "gain",
        _ => return None,
    })
}

/// What [`Simulator`](crate::Simulator) asks of the current circuit.
impl Circuit {
    pub(crate) fn title(&self) -> String {
        self.title.clone()
    }

    pub(crate) fn files(&self) -> Vec<PathBuf> {
        self.files.clone()
    }

    pub(crate) fn listing(&self) -> Vec<String> {
        self.text.lines().map(ToOwned::to_owned).collect()
    }

    pub(crate) fn constants(&mut self) -> Vec<(String, f64)> {
        if self.shared.is_empty() {
            return Vec::new();
        }
        let shared = self.shared.clone();
        // Errors are reported by the first command that needs the circuit.
        let Ok(session) = self.compile(None) else { return Vec::new() };
        let known = &session.deck().parameters;
        shared
            .into_iter()
            .filter_map(|name| Some((known.get(&name).copied()?, name)))
            .map(|(value, name)| (name, value))
            .collect()
    }

    pub(crate) fn alter(
        &mut self,
        device: &str,
        parameter: Option<&str>,
        values: &[f64],
    ) -> Result<(), String> {
        let device = device_name(device);
        if let Some(waveform) = parameter.filter(|name| WAVEFORMS.contains(name)) {
            let kept = self.changes.waveforms.clone();
            self.changes.waveforms.retain(|(name, ..)| name != device);
            let change = (device.to_owned(), waveform.to_owned(), values.to_vec());
            self.changes.waveforms.push(change);
            let result = self.build(None).map(|_| ());
            if result.is_err() {
                self.changes.waveforms = kept;
            }
            self.changed();
            return result;
        }
        let &[value] = values else {
            return Err(format!("one value is needed, not {}", values.len()));
        };
        let own = device.rsplit('.').next().unwrap_or(device);
        if own.starts_with('l') && matches!(parameter, None | Some("l" | "inductance")) {
            return self.alter_magnetics(device, value, |changes| &mut changes.inductances);
        }
        // A `K` between lines makes them one.
        if own.starts_with('k')
            && matches!(parameter, None | Some("k" | "coefficient"))
            // Between two changes the couplings may be impossible, which is nobody's concern.
            && !self.build(None)?.deck().lines.contains(device)
        {
            return self.alter_magnetics(device, value, |changes| &mut changes.couplings);
        }
        let parameter = match parameter {
            Some("ac") => "acmag",
            Some(parameter) => parameter,
            None => main_parameter(device)
                .ok_or_else(|| format!("name the parameter of `{device}` to change"))?,
        };
        let setting =
            DeviceSetting { instance: device.to_owned(), parameter: parameter.to_owned(), value };
        let statement = self.compiled.as_ref().and_then(|(statement, _)| statement.clone());
        let session = self.compile(statement.as_deref())?;
        session.alter(&setting).map_err(|error| error.to_string())?;
        self.settings.retain(|known| {
            known.instance != setting.instance || known.parameter != setting.parameter
        });
        self.settings.push(setting);
        self.edits += 1;
        Ok(())
    }

    pub(crate) fn alter_model(
        &mut self,
        model: &str,
        parameter: &str,
        value: f64,
    ) -> Result<(), String> {
        // ngspice joins the path and the name of a model with a colon.
        let model = model.replace(':', ".");
        let result = self.change_model(model.clone(), parameter, value);
        if result.is_err() {
            // The name of a device stands for its model.
            let session = self.compile(None)?;
            let of_device = session.deck().models.get(device_name(&model)).cloned();
            if let Some(model) = of_device {
                return self.change_model(model, parameter, value);
            }
        }
        result
    }

    pub(crate) fn alter_parameter(&mut self, name: &str, value: f64) -> Result<(), String> {
        let session = self.compile(None)?;
        if !session.deck().parameters.contains_key(name) {
            return Err(format!("the netlist has no parameter `{name}`"));
        }
        self.altered_parameters.retain(|(known, _)| known != name);
        self.altered_parameters.push((name.to_owned(), value));
        Ok(())
    }

    pub(crate) fn alter_subcircuit(
        &mut self,
        name: &str,
        parameter: &str,
        value: f64,
    ) -> Result<(), String> {
        let is_this = |known: &(String, String, f64)| {
            (known.0.as_str(), known.1.as_str()) == (name, parameter)
        };
        let mut wanted = self.altered_subcircuits.clone();
        wanted.retain(|known| !is_this(known));
        wanted.push((name.to_owned(), parameter.to_owned(), value));
        // Tried now, so that a mistake is reported at the right command.
        let used = self.changes.subcircuits.clone();
        self.changes.subcircuits.clone_from(&wanted);
        let result = self.build(None).map(|_| ());
        self.changes.subcircuits = used;
        if result.is_ok() {
            self.altered_subcircuits = wanted;
        }
        result
    }

    /// Changes an option for all analyses to come. Returns the warning about one without effect.
    pub(crate) fn set_option(
        &mut self,
        name: &str,
        value: Option<&str>,
    ) -> Result<Option<String>, String> {
        let value = value.map(|value| format!("={value}")).unwrap_or_default();
        let statement = format!(".options {name}{value}");
        // Compiling the statement alone tells whether it means anything.
        let check = Changes { statements: vec![statement.clone()], ..Changes::default() };
        let text = "option\nr1 a 0 1\n".to_owned();
        let (_, loaded) = Session::parse_changed(PathBuf::new(), text, &[], &check);
        if let Some(problem) = loaded.diagnostics.first() {
            let message = problem.message.clone();
            let is_error = problem.severity == Severity::Error;
            return if is_error { Err(message) } else { Ok(Some(message)) };
        }
        let prefix = format!(".options {name}=");
        self.options.retain(|known| *known != statement && !known.starts_with(&prefix));
        self.options.push(statement);
        self.changed();
        Ok(None)
    }

    pub(crate) fn reset(&mut self, draw: Draw) -> Result<(), String> {
        self.draw = draw;
        let mut altered = self.altered_parameters.clone();
        for (name, value) in &mut self.parameters {
            if let Some(at) = altered.iter().position(|(known, _)| known == name) {
                *value = altered.swap_remove(at).1;
            }
        }
        let subcircuits = self.altered_subcircuits.clone();
        self.changes = Changes { parameters: altered, subcircuits, ..Changes::default() };
        self.settings.clear();
        self.options.clear();
        self.last = None;
        self.changed();
        self.compile(None).map(|_| ())
    }

    pub(crate) fn written(&mut self, name: &str, parameter: &str) -> Option<Vec<f64>> {
        let statement = self.compiled.as_ref().and_then(|(statement, _)| statement.clone());
        let parameter = if parameter == "sine" { "sin" } else { parameter };
        self.compile(statement.as_deref()).ok()?.deck().written(device_name(name), parameter)
    }

    pub(crate) fn device(&mut self, device: &str, quantity: &str) -> Result<Vec<f64>, String> {
        let device = device_name(device).to_owned();
        self.with_results(|session, sweeps, table| {
            device::quantity(session, sweeps, &device, quantity, table)
        })
    }

    pub(crate) fn device_values(
        &mut self,
        wanted: &[(String, Vec<String>)],
    ) -> Result<Vec<Vec<Option<f64>>>, String> {
        self.with_results(|session, sweeps, table| {
            device::last_quantities(session, sweeps, wanted, table)
        })
    }

    /// Reads the last results, or an operating point if there are none.
    fn with_results<T>(
        &mut self,
        read: impl FnOnce(&Session, &[DcSweep], &Table) -> Result<T, String>,
    ) -> Result<T, String> {
        let last = self.last.take();
        let cancel = self.cancel.clone();
        let statement = self.compiled.as_ref().and_then(|(statement, _)| statement.clone());
        let session = self.compile(statement.as_deref())?;
        let mut notes = Notes::default();
        let results = match last {
            Some(last) => Ok(last),
            None => device::operating_point(session, &cancel, &mut notes)
                .map(|table| (table, Vec::new())),
        };
        let found = results.map(|(table, sweeps)| {
            let values = read(session, &sweeps, &table);
            (values, (table, sweeps))
        });
        self.notes = notes;
        let (values, last) = found?;
        self.last = Some(last);
        values
    }

    /// The elements in the order of the netlist, with their models.
    pub(crate) fn devices(&mut self) -> Result<Vec<DeviceInfo>, String> {
        let statement = self.compiled.as_ref().and_then(|(statement, _)| statement.clone());
        let deck = self.compile(statement.as_deref())?.deck();
        let of = |name: &String| {
            let card = deck.models.get(name).and_then(|model| deck.cards.get(model));
            DeviceInfo { name: name.clone(), model: card.cloned() }
        };
        Ok(deck.names.iter().map(of).collect())
    }

    pub(crate) fn take_texts(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes.texts)
    }

    pub(crate) fn take_warnings(&mut self) -> Vec<String> {
        let mut warnings = std::mem::take(&mut self.news);
        let of_analyses = std::mem::take(&mut self.notes.warnings).0;
        let (failures, others): (Vec<_>, Vec<_>) =
            of_analyses.iter().partition(|warning| warning.is_failure());
        warnings.extend(others.iter().map(ToString::to_string));
        self.failures.extend(failures.iter().map(ToString::to_string));
        warnings
    }

    /// Takes the tests in the circuit that have failed, after [`Self::take_warnings`].
    pub(crate) fn take_failures(&mut self) -> Vec<String> {
        std::mem::take(&mut self.failures)
    }
}
