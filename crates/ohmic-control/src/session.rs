//! A netlist on the simulator of Ohmic.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use ohmic_base::{CancelToken, Severity};
use ohmic_device::{AnalysisSpec, DcSweep};
use ohmic_results::{MemorySink, Run, Table, Warnings};
use ohmic_session::{Changes, DeviceSetting, Loaded, Session};

use crate::device;
use crate::lexer::{Line, Place};
use crate::simulator::{Outcome, Simulator};

/// The code of the warning that a script is not run.
pub const SCRIPT_SKIPPED: &str = "W0101";

/// Functions of time that sources have.
const WAVEFORMS: [&str; 9] =
    ["pulse", "sin", "sine", "exp", "pwl", "sffm", "am", "trnoise", "trrandom"];

/// The order in which ngspice runs the analyses of a netlist. The last one
/// leaves the current plot.
const ORDER: [&str; 10] = ["ac", "dc", "op", "tran", "pz", "tf", "disto", "noise", "sens", "sp"];

/// Runs scripts on the simulator of Ohmic.
///
/// Each analysis compiles the netlist with its statement in place of the ones
/// written there, because the shape of some sources depends on the times of
/// `tran`. Changes made by the script are repeated on the new circuit.
pub struct NetlistSimulator {
    path: PathBuf,
    text: String,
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
    /// How many analyses ran with noise sources. Each takes new random values.
    noise_run: u64,
    /// Whether the last analysis had noise sources.
    was_random: bool,
    changes: Changes,
    settings: Vec<DeviceSetting>,
    /// The circuit for a statement, until something changes.
    compiled: Option<(Option<String>, Session)>,
    /// The last results that devices can be evaluated at, and the sweeps that
    /// made them.
    last: Option<(Table, Vec<DcSweep>)>,
    /// What the analyses warned of and nobody has read yet.
    warnings: Warnings,
    cancel: CancelToken,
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

impl NetlistSimulator {
    /// Prepares a netlist that was read before. `parameters` are the values
    /// that replaced those of its `.param`.
    #[must_use]
    pub fn new(loaded: &Loaded, parameters: &[(String, f64)], cancel: &CancelToken) -> Self {
        let main = loaded.sources.first();
        let text = main.map(|file| file.text.clone()).unwrap_or_default();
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
            noise_run: 0,
            was_random: false,
            changes: Changes::default(),
            settings: Vec::new(),
            compiled: None,
            last: None,
            warnings: Warnings::default(),
            cancel: cancel.clone(),
        }
    }

    /// Whether the netlist asks for results by `.print` or a similar
    /// statement. Then ngspice runs its analyses after the script.
    #[must_use]
    pub const fn shows_results(&self) -> bool {
        self.shows_results
    }

    /// The circuit with the changes that scripts made, to run the analyses of
    /// the netlist on it.
    pub fn session(&self) -> Result<Session, String> {
        self.build(None)
    }

    /// The circuit with `statement` as its only analysis, or with its own.
    fn compile(&mut self, statement: Option<&str>) -> Result<&mut Session, String> {
        let usable = self.compiled.take().filter(|(known, _)| known.as_deref() == statement);
        let session = match usable {
            Some((_, session)) => session,
            None => self.build(statement)?,
        };
        let known = statement.map(ToOwned::to_owned);
        Ok(&mut self.compiled.insert((known, session)).1)
    }

    fn build(&self, statement: Option<&str>) -> Result<Session, String> {
        let mut changes = self.changes.clone();
        changes.noise_run = self.noise_run;
        changes.replace_analyses = statement.is_some();
        changes.statements.clone_from(&self.options);
        changes.statements.extend(statement.map(|statement| format!(".{statement}")));
        let (path, text) = (self.path.clone(), self.text.clone());
        let (session, loaded) = Session::parse_changed(path, text, &self.parameters, &changes);
        let Some(mut session) = session else { return Err(errors(&loaded)) };
        for setting in &self.settings {
            session.alter(setting).map_err(|error| error.to_string())?;
        }
        Ok(session)
    }

    /// Runs the analyses that are part of the compiled netlist.
    fn run(&mut self, statement: Option<&str>) -> Outcome {
        self.last = None;
        if self.was_random {
            // The next analysis takes new random values.
            self.noise_run += 1;
            self.changed();
        }
        let cancel = self.cancel.clone();
        let mut warnings = Warnings::default();
        let session = match self.compile(statement) {
            Ok(session) => session,
            Err(error) => return Outcome::failed(error),
        };
        let is_random = session.deck().has_noise_sources;
        let mut analyses = session.analyses().to_vec();
        analyses.sort_by_key(|analysis| {
            ORDER.iter().position(|name| *name == analysis.name()).unwrap_or(ORDER.len())
        });
        if analyses.is_empty() {
            return Outcome::failed("the netlist asks for no analysis");
        }
        let mut outcome = Outcome::default();
        let mut sweeps = Vec::new();
        for analysis in analyses {
            let mut sink = MemorySink::default();
            let mut run = Run { sink: &mut sink, observer: &mut warnings, cancel: &cancel };
            let result = session.run(&analysis, &mut run);
            if let AnalysisSpec::Tran { step, start, stop, .. } = analysis {
                outcome.transient = Some([step, start, stop]);
            }
            sweeps = match analysis {
                AnalysisSpec::Dc(ref sweeps) => sweeps.clone(),
                _ => Vec::new(),
            };
            outcome.tables.append(&mut sink.into_tables());
            if let Err(error) = result {
                outcome.error = Some(format!("`{}` failed: {error}", analysis.name()));
                break;
            }
        }
        self.was_random = is_random;
        self.warnings = warnings;
        let usable = |table: &&Table| {
            matches!(table.info.analysis, "op" | "dc" | "tran") && table.rows() > 0
        };
        self.last = outcome.tables.last().filter(usable).map(|table| (table.clone(), sweeps));
        outcome
    }

    /// Changes an inductor before the netlist is compiled, so that the mutual
    /// inductance of its couplings follows.
    fn alter_inductance(&mut self, device: &str, value: f64) -> Result<(), String> {
        if !value.is_finite() {
            return Err(format!("the inductance of `{device}` cannot be {value}"));
        }
        let kept = self.changes.inductances.clone();
        self.changes.inductances.retain(|(name, _)| name != device);
        self.changes.inductances.push((device.to_owned(), value));
        let result = self.build(None).map(|_| ());
        if result.is_err() {
            self.changes.inductances = kept;
        }
        self.changed();
        result
    }

    /// Changes a parameter of the model with this full name.
    fn change_model(&mut self, model: String, parameter: &str, value: f64) -> Result<(), String> {
        let kept = self.changes.models.clone();
        self.changes.models.retain(|(name, known, _)| *name != model || known != parameter);
        self.changes.models.push((model, parameter.to_owned(), value));
        let result = self.build(None).map(|_| ());
        if result.is_err() {
            self.changes.models = kept;
        }
        self.changed();
        result
    }

    /// Forgets the compiled circuit, because it is no longer right.
    fn changed(&mut self) {
        self.compiled = None;
    }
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
fn errors(loaded: &Loaded) -> String {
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

/// The name without the letter that ngspice puts in front of the path of an
/// element in a subcircuit: `r.x1.r1` is `x1.r1` here.
fn device_name(name: &str) -> &str {
    let Some((letter, rest)) = name.split_once('.') else { return name };
    let own = rest.rsplit('.').next().unwrap_or(rest);
    if letter.len() == 1 && rest.contains('.') && own.starts_with(letter) { rest } else { name }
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

impl Simulator for NetlistSimulator {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn files(&self) -> Vec<PathBuf> {
        self.files.clone()
    }

    fn listing(&self) -> Vec<String> {
        self.text.lines().map(ToOwned::to_owned).collect()
    }

    fn constants(&mut self) -> Vec<(String, f64)> {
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

    fn run_netlist(&mut self) -> Outcome {
        self.run(None)
    }

    fn analyze(&mut self, statement: &str) -> Outcome {
        self.run(Some(statement))
    }

    fn alter(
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
            return self.alter_inductance(device, value);
        }
        if own.starts_with('k') {
            return Err(format!("the coupling `{device}` cannot be changed yet"));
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
        Ok(())
    }

    fn alter_model(&mut self, model: &str, parameter: &str, value: f64) -> Result<(), String> {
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

    fn alter_parameter(&mut self, name: &str, value: f64) -> Result<(), String> {
        let session = self.compile(None)?;
        if !session.deck().parameters.contains_key(name) {
            return Err(format!("the netlist has no parameter `{name}`"));
        }
        self.altered_parameters.retain(|(known, _)| known != name);
        self.altered_parameters.push((name.to_owned(), value));
        Ok(())
    }

    fn alter_subcircuit(&mut self, name: &str, parameter: &str, value: f64) -> Result<(), String> {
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

    fn set_option(&mut self, name: &str, value: Option<&str>) -> Result<(), String> {
        let value = value.map(|value| format!("={value}")).unwrap_or_default();
        let statement = format!(".options {name}{value}");
        // Compiling the statement alone tells whether it means anything.
        let check = Changes { statements: vec![statement.clone()], ..Changes::default() };
        let text = "option\nr1 a 0 1\n".to_owned();
        let (_, loaded) = Session::parse_changed(PathBuf::new(), text, &[], &check);
        if let Some(problem) = loaded.diagnostics.first() {
            return Err(problem.message.clone());
        }
        let prefix = format!(".options {name}=");
        self.options.retain(|known| *known != statement && !known.starts_with(&prefix));
        self.options.push(statement);
        self.changed();
        Ok(())
    }

    fn reset(&mut self) -> Result<(), String> {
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

    fn device(&mut self, device: &str, quantity: &str) -> Result<Vec<f64>, String> {
        let device = device_name(device).to_owned();
        let last = self.last.take();
        let cancel = self.cancel.clone();
        let statement = self.compiled.as_ref().and_then(|(statement, _)| statement.clone());
        let session = self.compile(statement.as_deref())?;
        let mut warnings = Warnings::default();
        let results = match last {
            Some(last) => Ok(last),
            None => device::operating_point(session, &cancel, &mut warnings)
                .map(|table| (table, Vec::new())),
        };
        let found = results.map(|(table, sweeps)| {
            let values = device::quantity(session, &sweeps, &device, quantity, &table);
            (values, (table, sweeps))
        });
        self.warnings = warnings;
        let (values, last) = found?;
        self.last = Some(last);
        values
    }

    fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings).0.iter().map(ToString::to_string).collect()
    }

    fn load(&mut self, path: &Path) -> Result<Vec<Line>, String> {
        let text = std::fs::read(path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        let text = String::from_utf8_lossy(&text).into_owned();
        let (session, loaded) = Session::parse(path.to_owned(), text, &[]);
        let script = script_lines(&loaded);
        if session.is_none() {
            // A file may hold nothing but a script for the present circuit.
            if !script.is_empty() && is_empty(&loaded) {
                return Ok(script);
            }
            return Err(format!("`{}` has errors: {}", path.display(), errors(&loaded)));
        }
        *self = Self::new(&loaded, &[], &self.cancel);
        Ok(script)
    }
}
