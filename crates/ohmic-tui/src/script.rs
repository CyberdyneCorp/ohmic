//! Runs the `.control` script of a netlist and shows what it computes.

use std::io::Read;
use std::path::{Path, PathBuf};

use ohmic_base::{CancelToken, Dialect, SimError, SimResult};
use ohmic_control::{
    Console, DeviceInfo, Ending, Interpreter, Line, NetlistSimulator, Outcome, Pausing,
    Permissions, SCRIPT_SKIPPED, Script, Simulator, Switch, WriteAccess, script_lines,
};
use ohmic_results::Table;
use ohmic_session::{Loaded, Session};

use crate::event::Event;
use crate::worker::Reporter;

/// The most tables of one script that get a tab. A loop can make thousands.
const MOST_TABLES: usize = 40;

/// Takes the script out of a netlist, with the warning that nobody runs it.
pub(crate) fn take(loaded: &mut Loaded) -> Option<Script> {
    loaded.diagnostics.retain(|found| found.code != SCRIPT_SKIPPED);
    let lines = script_lines(loaded);
    (!lines.is_empty()).then(|| Script::parse(&lines))
}

/// Runs a script of the netlist `path` as `ohmic run` does. Returns the circuit as the script left
/// it when the analyses of the netlist follow. It fails only when cancelled.
pub(crate) fn run(
    script: &Script,
    path: &Path,
    loaded: &Loaded,
    reporter: &Reporter,
    cancel: &CancelToken,
) -> SimResult<Option<Session>> {
    reporter.send(Event::Script)?;
    let netlist = NetlistSimulator::new(loaded, &[], cancel);
    let mut simulator =
        Shown { netlist, reporter, names: Vec::new(), has_tab: false, is_from_file: false };
    let mut output = Output { reporter, line: String::new() };
    let permissions = Permissions { programs: false, writes: WriteAccess::beside(path) };
    let mut interpreter = Interpreter::new(&mut simulator, &mut output, cancel, permissions);
    let report = interpreter.run(script);
    if interpreter.measure_file().is_some() {
        output.warning("`measoutfile` works only in `ohmic run`");
    }
    output.flush();
    let hidden = simulator.names.len().saturating_sub(MOST_TABLES);
    if hidden > 0 {
        let note = format!("(the results of {hidden} more analyses have no tab)");
        reporter.send(Event::Output(vec![note]))?;
    }
    cancel.check()?;
    match report.ending {
        Ending::Interrupted => return Err(SimError::Cancelled),
        Ending::Quit(_) => return Ok(None),
        Ending::Finished => {}
    }
    let netlist = &simulator.netlist;
    if netlist.shows_results() {
        return match netlist.session() {
            Ok(session) => Ok(Some(session)),
            Err(error) => reporter.send(Event::Trouble(error)).map(|()| None),
        };
    }
    if !report.simulated && report.errors == 0 {
        let text = "the script ran no simulation, and the netlist has no `.print` or similar \
                    statement that asks for one";
        reporter.send(Event::Trouble(text.to_owned()))?;
    } else if netlist.session().is_ok_and(|session| !session.analyses().is_empty()) {
        let note = "(only the script ran, as in ngspice: the netlist asks for no results of its \
                    own analyses with .print, .plot, .meas or .op)";
        reporter.send(Event::Output(vec![note.to_owned()]))?;
    }
    Ok(None)
}

/// Sends every table that a script computes to the interface.
struct Shown<'a> {
    netlist: NetlistSimulator,
    reporter: &'a Reporter,
    /// The analyses so far.
    names: Vec<&'static str>,
    /// Whether the last table has a tab, which takes more rows after `resume`.
    has_tab: bool,
    /// Whether the analysis that waits is from a file, and its rows need a tab of their own.
    is_from_file: bool,
}

impl Shown<'_> {
    fn show(&mut self, outcome: Outcome) -> Outcome {
        let continues = outcome.continues && !std::mem::take(&mut self.is_from_file);
        for (index, table) in outcome.tables.iter().enumerate() {
            // Nobody listens once the interface has closed, which also
            // cancels the script.
            let _ = if index == 0 && continues { self.send_rows(table) } else { self.send(table) };
        }
        outcome
    }

    fn send(&mut self, table: &Table) -> SimResult<()> {
        let name = table.info.analysis;
        let before = self.names.iter().filter(|other| **other == name).count();
        self.names.push(name);
        self.has_tab = self.names.len() <= MOST_TABLES;
        if !self.has_tab {
            return Ok(());
        }
        let label = if before == 0 { name.to_owned() } else { format!("{name} {}", before + 1) };
        self.reporter.send(Event::Begin { label, info: table.info.clone() })?;
        self.send_rows(table)
    }

    /// Adds the rows of a table to the last tab.
    fn send_rows(&self, table: &Table) -> SimResult<()> {
        if !self.has_tab {
            return Ok(());
        }
        let rows = table.columns.iter().map(Vec::len).min().unwrap_or(0);
        let width = if table.info.complex { 2 } else { 1 };
        let row = |row: usize| {
            table.columns.iter().flat_map(move |column| &column[row * width..(row + 1) * width])
        };
        self.reporter.send(Event::Rows((0..rows / width).flat_map(row).copied().collect()))?;
        for (at, column, is_open) in table.openings.in_order() {
            self.reporter.send(Event::Opening { at, column, is_open })?;
        }
        self.reporter.send(Event::End)
    }
}

impl Simulator for Shown<'_> {
    fn title(&self) -> String {
        self.netlist.title()
    }

    fn files(&self) -> Vec<PathBuf> {
        self.netlist.files()
    }

    fn protect(&mut self, file: &Path) {
        self.netlist.protect(file);
    }

    fn set_directory(&mut self, directory: &Path) {
        self.netlist.set_directory(directory);
    }

    fn set_write_access(&mut self, access: &WriteAccess) {
        self.netlist.set_write_access(access);
    }

    fn listing(&self) -> Vec<String> {
        self.netlist.listing()
    }

    fn constants(&mut self) -> Vec<(String, f64)> {
        self.netlist.constants()
    }

    fn run_netlist(&mut self) -> Outcome {
        let outcome = self.netlist.run_netlist();
        self.show(outcome)
    }

    fn analyze(&mut self, statement: &str) -> Outcome {
        let outcome = self.netlist.analyze(statement);
        self.show(outcome)
    }

    fn pause_at(&mut self, pausing: Pausing) {
        self.netlist.pause_at(pausing);
    }

    fn is_waiting(&self) -> bool {
        self.netlist.is_waiting()
    }

    fn resume(&mut self) -> Outcome {
        let outcome = self.netlist.resume();
        self.show(outcome)
    }

    fn write_snapshot(&mut self) -> Result<Vec<u8>, String> {
        self.netlist.write_snapshot()
    }

    fn read_snapshot(&mut self, file: &mut dyn Read) -> Result<(), String> {
        self.netlist.read_snapshot(file)?;
        self.is_from_file = true;
        Ok(())
    }

    fn measure(&mut self, elements: &[String]) {
        self.netlist.measure(elements);
    }

    fn alter(
        &mut self,
        device: &str,
        parameter: Option<&str>,
        values: &[f64],
    ) -> Result<(), String> {
        self.netlist.alter(device, parameter, values)
    }

    fn alter_model(&mut self, model: &str, parameter: &str, value: f64) -> Result<(), String> {
        self.netlist.alter_model(model, parameter, value)
    }

    fn alter_model_from(&mut self, model: &str, file: &Path) -> Result<Vec<String>, String> {
        self.netlist.alter_model_from(model, file)
    }

    fn switch(&mut self, switch: Switch, is_on: bool) {
        self.netlist.switch(switch, is_on);
    }

    fn alter_parameter(&mut self, name: &str, value: f64) -> Result<(), String> {
        self.netlist.alter_parameter(name, value)
    }

    fn alter_subcircuit(&mut self, name: &str, parameter: &str, value: f64) -> Result<(), String> {
        self.netlist.alter_subcircuit(name, parameter, value)
    }

    fn set_option(&mut self, name: &str, value: Option<&str>) -> Result<Option<String>, String> {
        self.netlist.set_option(name, value)
    }

    fn reset(&mut self) -> Result<(), String> {
        self.netlist.reset()
    }

    fn set_seed(&mut self, seed: u64) {
        self.netlist.set_seed(seed);
    }

    fn written(&mut self, name: &str, parameter: &str) -> Option<Vec<f64>> {
        self.netlist.written(name, parameter)
    }

    fn device(&mut self, device: &str, quantity: &str) -> Result<Vec<f64>, String> {
        self.netlist.device(device, quantity)
    }

    fn device_values(
        &mut self,
        wanted: &[(String, Vec<String>)],
    ) -> Result<Vec<Vec<Option<f64>>>, String> {
        self.netlist.device_values(wanted)
    }

    fn devices(&mut self) -> Result<Vec<DeviceInfo>, String> {
        self.netlist.devices()
    }

    fn take_texts(&mut self) -> Vec<String> {
        self.netlist.take_texts()
    }

    fn take_warnings(&mut self) -> Vec<String> {
        let mut warnings = self.netlist.take_warnings();
        // The analyses that may follow the script need not repeat them.
        warnings.retain(|warning| self.reporter.is_new(warning));
        warnings
    }

    fn take_notes(&mut self) -> Vec<String> {
        self.netlist.take_notes()
    }

    fn take_failures(&mut self) -> Vec<String> {
        self.netlist.take_failures()
    }

    fn set_dialect(&mut self, dialect: Dialect) {
        self.netlist.set_dialect(dialect);
    }

    fn add_models(&mut self, line: &Line) -> Vec<String> {
        self.netlist.add_models(line)
    }

    fn load(&mut self, path: &Path) -> Result<Vec<Line>, String> {
        self.netlist.load(path)
    }

    fn load_text(&mut self, path: &Path, text: String) -> Result<Vec<Line>, String> {
        self.netlist.load_text(path, text)
    }

    fn copy_circuit(&mut self) -> Result<(), String> {
        self.netlist.copy_circuit()
    }

    fn circuits(&self) -> (Vec<String>, usize) {
        self.netlist.circuits()
    }

    fn choose_circuit(&mut self, index: usize) -> Result<(), String> {
        self.netlist.choose_circuit(index)
    }

    fn remove_circuit(&mut self) -> Result<(), String> {
        self.netlist.remove_circuit()
    }
}

/// Collects what a script prints into lines.
struct Output<'a> {
    reporter: &'a Reporter,
    /// The line that is not complete yet.
    line: String,
}

impl Output<'_> {
    fn send(&self, event: Event) {
        // Nobody listens once the interface has closed, which is fine.
        let _ = self.reporter.send(event);
    }

    fn flush(&mut self) {
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            self.send(Event::Output(vec![line]));
        }
    }
}

impl Console for Output<'_> {
    fn output(&mut self, text: &str) {
        self.line.push_str(text);
        if let Some(end) = self.line.rfind('\n') {
            let rest = self.line.split_off(end + 1);
            let lines = self.line.lines().map(ToOwned::to_owned).collect();
            self.line = rest;
            self.send(Event::Output(lines));
        }
    }

    fn error(&mut self, message: &str) {
        self.send(Event::Trouble(message.to_owned()));
    }

    fn warning(&mut self, message: &str) {
        self.flush();
        self.send(Event::Output(vec![format!("warning: {message}")]));
    }

    fn note(&mut self, message: &str) {
        self.flush();
        self.send(Event::Output(vec![format!("({message})")]));
    }
}
