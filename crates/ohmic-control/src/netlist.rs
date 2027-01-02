//! The circuits of a script, on the simulator of Ohmic.

use std::io::Read;
use std::path::{Path, PathBuf};

use ohmic_base::CancelToken;
use ohmic_session::{Dialect, LoadContext, Loaded, Session, compiled_models, decode, source_of};

use crate::lexer::{Line, Place};
use crate::model_files::ModelFiles;
use crate::pausing::Pausing;
use crate::session::{Circuit, Draw, Waiting, again, errors, is_empty, script_lines};
use crate::simulator::{DeviceInfo, Outcome, Simulator, Switch};
use crate::write_access::WriteAccess;

/// Runs scripts on the simulator of Ohmic.
pub struct NetlistSimulator {
    /// The oldest one comes first.
    circuits: Vec<Circuit>,
    /// What `remcirc` removed last, which `mc_source` can build again.
    removed: Option<Circuit>,
    current: usize,
    /// The title of the netlist with the script, which may have no circuit.
    title: String,
    /// Every file read so far, those of removed circuits included.
    files: Vec<PathBuf>,
    draw: Draw,
    /// The dialect of the netlists that the script loads, if it is known.
    dialect: Option<Dialect>,
    /// How they are read besides.
    context: LoadContext,
    /// Where models write their files.
    directory: PathBuf,
    writes: WriteAccess,
    pausing: Pausing,
    /// An analysis that waits, which belongs to the current circuit.
    waiting: Option<Waiting>,
    /// What is on for all circuits.
    switches: Vec<Switch>,
    /// The lines with `osdi` whose models a netlist has got already, with any warnings.
    known_models: Vec<Place>,
    /// What there is to know about the circuits that scripts loaded.
    notes: Vec<String>,
    cancel: CancelToken,
}

impl NetlistSimulator {
    /// Prepares a netlist that was read before. `parameters` are the values
    /// that replaced those of its `.param`.
    #[must_use]
    pub fn new(loaded: &Loaded, parameters: &[(String, f64)], cancel: &CancelToken) -> Self {
        let first = Circuit::new(loaded, parameters, cancel);
        Self {
            current: 0,
            title: first.title(),
            files: first.files(),
            circuits: if is_empty(loaded) { Vec::new() } else { vec![first] },
            removed: None,
            draw: Draw::default(),
            dialect: Some(loaded.dialect).filter(|dialect| *dialect != Dialect::Ngspice),
            context: again(&loaded.context, loaded.dialect),
            directory: PathBuf::new(),
            writes: WriteAccess::default(),
            pausing: Pausing::default(),
            waiting: None,
            switches: Vec::new(),
            known_models: script_lines(loaded).into_iter().map(|line| line.place).collect(),
            notes: Vec::new(),
            cancel: cancel.clone(),
        }
    }

    /// Whether the current netlist asks for results by `.print` or a similar
    /// statement. Then ngspice runs its analyses after the script.
    #[must_use]
    pub fn shows_results(&self) -> bool {
        self.circuit().is_ok_and(Circuit::shows_results)
    }

    /// The current circuit with the changes that scripts made, to run the
    /// analyses of the netlist on it.
    pub fn session(&self) -> Result<Session, String> {
        self.circuit()?.session()
    }

    /// Runs analyses with the files that models may write.
    fn simulate(
        &mut self,
        run: impl FnOnce(&mut Circuit, &mut ModelFiles, &Pausing) -> (Outcome, Option<Waiting>),
    ) -> Outcome {
        let mut files = ModelFiles::new(self.writes.clone().except(self.files()));
        files.move_to(&self.directory);
        let pausing = std::mem::take(&mut self.pausing);
        let (mut outcome, waiting) = self.circuit_mut().map_or_else(
            |error| (Outcome::failed(error), None),
            |circuit| run(circuit, &mut files, &pausing),
        );
        self.waiting = waiting;
        if let Err(error) = files.finish() {
            outcome.error.get_or_insert(error);
        }
        outcome
    }

    fn circuit(&self) -> Result<&Circuit, String> {
        self.circuits.get(self.current).ok_or_else(|| NO_CIRCUIT.to_owned())
    }

    fn circuit_mut(&mut self) -> Result<&mut Circuit, String> {
        self.circuits.get_mut(self.current).ok_or_else(|| NO_CIRCUIT.to_owned())
    }

    /// Adds a circuit and makes it the current one.
    fn add(&mut self, mut circuit: Circuit) -> Result<(), String> {
        let draw = self.next_draw();
        circuit.switch(&self.switches);
        circuit.reset(draw)?;
        for file in circuit.files() {
            if !self.files.contains(&file) {
                self.files.push(file);
            }
        }
        self.leave();
        self.current = self.circuits.len();
        self.circuits.push(circuit);
        Ok(())
    }

    /// Frees the memory of the current circuit before another one follows.
    fn leave(&mut self) {
        self.waiting = None;
        if let Ok(circuit) = self.circuit_mut() {
            circuit.rest();
        }
    }

    /// The next set of random values. The first circuit has the first one.
    const fn next_draw(&mut self) -> Draw {
        self.draw.run += 1;
        self.draw
    }

    fn take(&mut self, session: Option<Session>, loaded: &Loaded) -> Result<Vec<Line>, String> {
        let script = script_lines(loaded);
        if session.is_none() {
            // A file may hold nothing but a script for the present circuit.
            if !script.is_empty() && is_empty(loaded) {
                return Ok(script);
            }
            return Err(errors(loaded));
        }
        self.known_models.extend(script.iter().map(|line| line.place.clone()));
        let mut circuit = Circuit::new(loaded, &[], &self.cancel);
        circuit.tell_of_models(loaded);
        self.notes.extend(loaded.notes.iter().cloned());
        self.add(circuit)?;
        Ok(script)
    }
}

const NO_CIRCUIT: &str = "there is no circuit";

impl Simulator for NetlistSimulator {
    fn title(&self) -> String {
        self.circuit().map_or_else(|_| self.title.clone(), Circuit::title)
    }

    fn files(&self) -> Vec<PathBuf> {
        let mut files = self.circuit().map(Circuit::files).unwrap_or_default();
        let others: Vec<PathBuf> =
            self.files.iter().filter(|file| !files.contains(file)).cloned().collect();
        files.extend(others);
        files.extend(self.context.files.read_so_far());
        files
    }

    fn protect(&mut self, file: &Path) {
        if !self.files.iter().any(|known| known == file) {
            self.files.push(file.to_owned());
        }
    }

    fn listing(&self) -> Vec<String> {
        self.circuit().map(Circuit::listing).unwrap_or_default()
    }

    fn constants(&mut self) -> Vec<(String, f64)> {
        self.circuit_mut().map(Circuit::constants).unwrap_or_default()
    }

    fn run_netlist(&mut self) -> Outcome {
        self.simulate(|circuit, files, pausing| circuit.run(None, files, pausing))
    }

    fn analyze(&mut self, statement: &str) -> Outcome {
        self.simulate(|circuit, files, pausing| circuit.run(Some(statement), files, pausing))
    }

    fn pause_at(&mut self, pausing: Pausing) {
        self.pausing = pausing;
    }

    fn measure(&mut self, elements: &[String]) {
        if let Ok(circuit) = self.circuit_mut() {
            circuit.measure(elements);
        }
    }

    fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    fn resume(&mut self) -> Outcome {
        let Some(waiting) = self.waiting.take() else {
            return Outcome::failed("no analysis waits for `resume`");
        };
        self.simulate(|circuit, files, pausing| circuit.resume(waiting, files, pausing))
    }

    fn write_snapshot(&mut self) -> Result<Vec<u8>, String> {
        let circuit = self.circuits.get_mut(self.current).ok_or(NO_CIRCUIT)?;
        let waiting = self.waiting.as_mut().ok_or("no transient analysis waits; pause it first")?;
        circuit.write_snapshot(waiting)
    }

    fn read_snapshot(&mut self, file: &mut dyn Read) -> Result<(), String> {
        self.waiting = None;
        self.waiting = Some(self.circuit_mut()?.read_snapshot(file)?);
        Ok(())
    }

    fn set_directory(&mut self, directory: &Path) {
        directory.clone_into(&mut self.directory);
    }

    fn set_write_access(&mut self, access: &WriteAccess) {
        access.clone_into(&mut self.writes);
    }

    fn alter(
        &mut self,
        device: &str,
        parameter: Option<&str>,
        values: &[f64],
    ) -> Result<(), String> {
        self.circuit_mut()?.alter(device, parameter, values)
    }

    fn alter_model(&mut self, model: &str, parameter: &str, value: f64) -> Result<(), String> {
        self.circuit_mut()?.alter_model(model, parameter, value)
    }

    fn alter_model_from(&mut self, model: &str, file: &Path) -> Result<Vec<String>, String> {
        let found = self.circuit_mut()?.alter_model_from(model, file)?;
        self.protect(file);
        Ok(found)
    }

    fn switch(&mut self, switch: Switch, is_on: bool) {
        self.switches.retain(|known| *known != switch);
        self.switches.extend(is_on.then_some(switch));
        for circuit in &mut self.circuits {
            circuit.switch(&self.switches);
        }
    }

    fn alter_parameter(&mut self, name: &str, value: f64) -> Result<(), String> {
        self.circuit_mut()?.alter_parameter(name, value)
    }

    fn alter_subcircuit(&mut self, name: &str, parameter: &str, value: f64) -> Result<(), String> {
        self.circuit_mut()?.alter_subcircuit(name, parameter, value)
    }

    fn set_option(&mut self, name: &str, value: Option<&str>) -> Result<Option<String>, String> {
        self.circuit_mut()?.set_option(name, value)
    }

    fn reset(&mut self) -> Result<(), String> {
        let draw = self.next_draw();
        self.waiting = None;
        self.circuit_mut()?.reset(draw)
    }

    fn set_seed(&mut self, seed: u64) {
        self.draw = Draw { seed: Some(seed), run: 0 };
    }

    fn written(&mut self, name: &str, parameter: &str) -> Option<Vec<f64>> {
        self.circuit_mut().ok()?.written(name, parameter)
    }

    fn device(&mut self, device: &str, quantity: &str) -> Result<Vec<f64>, String> {
        self.circuit_mut()?.device(device, quantity)
    }

    fn device_values(
        &mut self,
        wanted: &[(String, Vec<String>)],
    ) -> Result<Vec<Vec<Option<f64>>>, String> {
        self.circuit_mut()?.device_values(wanted)
    }

    fn devices(&mut self) -> Result<Vec<DeviceInfo>, String> {
        self.circuit_mut()?.devices()
    }

    fn take_texts(&mut self) -> Vec<String> {
        self.circuit_mut().map(Circuit::take_texts).unwrap_or_default()
    }

    fn take_warnings(&mut self) -> Vec<String> {
        self.circuit_mut().map(Circuit::take_warnings).unwrap_or_default()
    }

    fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    fn take_failures(&mut self) -> Vec<String> {
        self.circuit_mut().map(Circuit::take_failures).unwrap_or_default()
    }

    fn set_dialect(&mut self, dialect: Dialect) {
        self.dialect = Some(dialect);
    }

    fn add_models(&mut self, line: &Line) -> Vec<String> {
        let folder = |file: &Path| file.parent().unwrap_or(Path::new("")).to_owned();
        let main = self.files.first().map(|file| folder(file)).unwrap_or_default();
        let folders = [folder(Path::new(&*line.place.file)), main, PathBuf::new()];
        let mut warnings = Vec::new();
        for name in compiled_models(line.arguments()) {
            match source_of(&name, &folders, &self.context) {
                Ok(source) if self.context.models_at_hand.contains(&source) => {}
                Ok(source) => self.context.models_at_hand.push(source),
                Err(_) if self.known_models.contains(&line.place) => {}
                Err(problem) => warnings.push(format!("{}: {problem}", line.place)),
            }
        }
        warnings
    }

    fn load(&mut self, path: &Path) -> Result<Vec<Line>, String> {
        let text = std::fs::read(path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        self.load_text(path, decode(text))
    }

    fn load_text(&mut self, path: &Path, text: String) -> Result<Vec<Line>, String> {
        let context = LoadContext { dialect: self.dialect, ..self.context.clone() };
        let (session, loaded) = Session::parse_in(path.to_owned(), text, &[], context);
        self.take(session, &loaded)
            .map_err(|error| format!("`{}` has errors: {error}", path.display()))
    }

    fn copy_circuit(&mut self) -> Result<(), String> {
        self.leave();
        let copy = match (self.circuit(), &self.removed) {
            (Err(_), Some(removed)) => removed.clone(),
            (circuit, _) => circuit?.clone(),
        };
        self.add(copy)
    }

    fn circuits(&self) -> (Vec<String>, usize) {
        let titles = self.circuits.iter().rev().map(Circuit::title).collect();
        (titles, self.circuits.len().saturating_sub(self.current + 1))
    }

    fn choose_circuit(&mut self, index: usize) -> Result<(), String> {
        let count = self.circuits.len();
        if index >= count {
            return Err(format!("there is no circuit {}, only {count}", index + 1));
        }
        self.leave();
        self.current = count - 1 - index;
        Ok(())
    }

    fn remove_circuit(&mut self) -> Result<(), String> {
        self.circuit()?;
        self.waiting = None;
        self.removed = Some(self.circuits.remove(self.current));
        self.current = self.circuits.len().saturating_sub(1);
        Ok(())
    }
}
