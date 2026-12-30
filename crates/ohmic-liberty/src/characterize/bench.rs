//! The circuit around a cell, and its simulation from event to event.

use std::sync::{Arc, Mutex, PoisonError};

use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};
use ohmic_device::AnalysisSpec;
use ohmic_results::{Observer, ResultSink, Run, TableInfo};
use ohmic_session::{DeviceSetting, PausedTransient, Pauses, Session, SourceFile};

use super::file::{CellRequest, Supply};
use super::model::Situation;
use super::trace::{Ramp, Scale, Trace};

/// An output at rest is so close to its level, as a share of the supply.
const AT_REST: f64 = 0.01;
/// The charge that still flows from a source at rest, as a share of that of the event.
const CHARGE_AT_REST: f64 = 1e-2;
/// More is rest, too, if waiting does not help: a node between closed transistors goes on to its
/// last voltage with a current that falls like 1/t, so that the same charge flows in 1 ns, in the
/// next 2 ns and in the 4 ns after them. In small gates this can be a few percent.
const CHARGE_OF_TAIL: f64 = 5e-2;
/// A share that falls to less than this while the time doubles goes on falling.
const TAIL: f64 = 0.8;
/// An event that moves less than this, in coulombs, counts as if it moved so much.
const LEAST_CHARGE: f64 = 1e-18;
/// How far a level may be from its rail while the functions are checked.
const LEVEL: f64 = 0.1;
/// In seconds. The engine derives its shortest step from it, which has to suit fast edges.
const LONGEST_STEP: f64 = 1e-6;
/// Options of the simulation of delays, energies and leakage, unless the netlist has others: the charges are femtocoulombs and the leakage
/// picoamperes, for which the usual values are too large.
pub(super) const OPTIONS: [(&str, f64); 6] = [
    ("reltol", 1e-4),
    ("trtol", 1.0),
    ("chgtol", 1e-17),
    ("abstol", 1e-15),
    ("vntol", 1e-7),
    ("gmin", 1e-15),
];

/// Those for constraints, which compare delays with each other and need many more simulations.
pub(super) const QUICK_OPTIONS: [(&str, f64); 6] = [
    ("reltol", 1e-3),
    ("trtol", 1.0),
    ("chgtol", 1e-16),
    ("abstol", 1e-13),
    ("vntol", 1e-6),
    ("gmin", 1e-15),
];

/// How much time events may take.
#[derive(Clone, Copy, Debug)]
pub(super) struct Patience {
    /// After so long without rest something is wrong.
    pub(super) longest: f64,
    /// A wait after each event, for currents that are tiny.
    pub(super) extra: f64,
}

/// A cell with its sources and loads, compiled.
#[derive(Clone)]
pub(super) struct Bench {
    pub(super) session: Session,
    pub(super) inputs: usize,
    pub(super) outputs: usize,
    /// The voltages of the supply pins.
    pub(super) supplies: Vec<f64>,
}

/// The statements that the netlist gets for a cell. `ports` are those of its subcircuit.
pub(super) fn statements(
    cell: &CellRequest,
    ports: &[String],
    supplies: &[Supply],
) -> Result<Vec<String>, String> {
    let model = &cell.model;
    let mut instance = String::from("xchar");
    let mut used = Vec::new();
    for port in ports {
        let is_port = |name: &str| name.eq_ignore_ascii_case(port);
        let supply = supplies.iter().position(|supply| is_port(&supply.name));
        let input = model.inputs.iter().position(|name| is_port(name));
        let output = model.outputs.iter().position(|output| is_port(&output.name));
        let node = match (supply, input, output) {
            (Some(at), None, None) => format!("char_rail{at}"),
            (None, Some(at), None) => format!("char_in{at}"),
            (None, None, Some(at)) => format!("char_out{at}"),
            (None, None, None) => {
                return Err(format!(
                    "its pin `{port}` is neither in `.supply` nor in the functions of the cell"
                ));
            }
            _ => return Err(format!("its pin `{port}` is a supply and in a function")),
        };
        instance += " ";
        instance += &node;
        used.push(port.to_ascii_lowercase());
    }
    let pins = model.inputs.iter().chain(model.outputs.iter().map(|output| &output.name));
    if let Some(pin) = pins.clone().find(|pin| !used.contains(&pin.to_ascii_lowercase())) {
        return Err(format!("it has no pin `{pin}`, which the functions have"));
    }
    instance += " ";
    instance += &cell.name;
    let mut lines = vec![instance];
    for (at, supply) in supplies.iter().enumerate() {
        lines.push(format!("vchar_rail{at} char_rail{at} 0 {:e}", supply.volts));
    }
    lines.extend((0..model.inputs.len()).map(|at| format!("vchar_in{at} char_in{at} 0 external")));
    lines.extend((0..model.outputs.len()).map(|at| format!("cchar_out{at} char_out{at} 0 1f")));
    Ok(lines)
}

/// The pins of a subcircuit as the texts of the netlist name them.
pub(super) fn ports(sources: &[SourceFile], name: &str) -> Option<Vec<String>> {
    sources.iter().find_map(|source| {
        let mut lines = source.text.lines();
        let mut ports = lines.find_map(|line| {
            let mut words = line.split_whitespace();
            let is_header = words.next()?.eq_ignore_ascii_case(".subckt")
                && words.next()?.eq_ignore_ascii_case(name);
            is_header.then(|| words.map(str::to_owned).collect::<Vec<_>>())
        })?;
        for line in lines {
            match line.trim_start().strip_prefix('+') {
                Some(more) => ports.extend(more.split_whitespace().map(str::to_owned)),
                None if line.trim().is_empty() || line.trim_start().starts_with('*') => {}
                None => break,
            }
        }
        // Parameters follow the pins.
        let is_parameter = |word: &String| {
            word.contains('=') || word.contains(':') || word.starts_with([';', '$'])
        };
        let mut end = ports.iter().position(is_parameter).unwrap_or(ports.len());
        if ports.get(end).is_some_and(|word| word.starts_with('=')) {
            end = end.saturating_sub(1);
        }
        ports.truncate(end);
        Some(ports)
    })
}

/// Keeps some columns of what a simulation writes.
struct Recorder {
    trace: Arc<Mutex<Trace>>,
    columns: Vec<usize>,
}

impl ResultSink for Recorder {
    fn begin(&mut self, _: &TableInfo) -> SimResult<()> {
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let mut trace = self.trace.lock().unwrap_or_else(PoisonError::into_inner);
        trace.times.push(row[0]);
        for (column, from) in trace.columns.iter_mut().zip(&self.columns) {
            column.push(row[*from]);
        }
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        Ok(())
    }
}

/// The warnings of a simulation, each once.
#[derive(Default)]
pub(super) struct Notes(pub(super) Vec<String>);

impl Notes {
    pub(super) fn add(&mut self, note: String) {
        if !self.0.contains(&note) {
            self.0.push(note);
        }
    }
}

impl Observer for Notes {
    fn warning(&mut self, warning: &SimWarning) {
        self.add(warning.to_string());
    }
}

impl Bench {
    /// The columns of a trace: the outputs, the currents that the supplies give, and those into the
    /// inputs.
    pub(super) const fn supply_column(&self, at: usize) -> usize {
        self.outputs + at
    }

    pub(super) const fn input_column(&self, at: usize) -> usize {
        self.outputs + self.supplies.len() + at
    }

    fn columns(&self) -> SimResult<Vec<usize>> {
        let table = self.session.transient_table();
        let outputs = (0..self.outputs).map(|at| format!("v(char_out{at})"));
        let supplies = (0..self.supplies.len()).map(|at| format!("i(vchar_rail{at})"));
        let inputs = (0..self.inputs).map(|at| format!("i(vchar_in{at})"));
        let find = |name: String| {
            let found = table.variables.iter().position(|variable| variable.name == name);
            found.ok_or_else(|| SimError::Request(format!("the simulation has no `{name}`")))
        };
        outputs.chain(supplies).chain(inputs).map(find).collect()
    }
}

/// A simulation that waits between events.
pub(super) struct Course<'a> {
    session: Session,
    setup: Setup<'a>,
    columns: Vec<usize>,
    trace: Arc<Mutex<Trace>>,
    paused: Option<PausedTransient>,
    spec: AnalysisSpec,
    notes: Notes,
}

/// Everything about a simulation but its events.
#[derive(Clone, Copy)]
pub(super) struct Setup<'a> {
    pub(super) bench: &'a Bench,
    pub(super) scale: Scale<'a>,
    pub(super) patience: Patience,
    pub(super) cancel: &'a CancelToken,
}

impl<'a> Course<'a> {
    /// Begins at the operating point with these inputs. `events` is how many there can be.
    pub(super) fn begin(
        setup: Setup<'a>,
        inputs: Situation,
        load: f64,
        events: usize,
    ) -> SimResult<Self> {
        let Setup { bench, scale, patience, .. } = setup;
        let mut session = bench.session.clone();
        for at in 0..bench.outputs {
            let instance = format!("cchar_out{at}");
            session.alter(&DeviceSetting { instance, parameter: "c".to_owned(), value: load })?;
        }
        for at in 0..bench.inputs {
            session.drive(&format!("vchar_in{at}"), &[(0.0, scale.volts(inputs.input(at)))])?;
        }
        let longest = patience.longest + patience.extra;
        let stop = longest * (events + 1) as f64;
        let step = (longest / 10.0).min(LONGEST_STEP);
        let mut course = Self {
            session,
            setup,
            columns: bench.columns()?,
            trace: Arc::new(Mutex::new(Trace::new(
                bench.outputs + bench.supplies.len() + bench.inputs,
            ))),
            paused: None,
            spec: AnalysisSpec::Tran { step, stop, start: 0.0, max_step: Some(step), uic: false },
            notes: Notes::default(),
        };
        course.go_on(0.0)?;
        Ok(course)
    }

    /// Simulates until `until`.
    pub(super) fn go_on(&mut self, until: f64) -> SimResult<()> {
        let mut recorder =
            Recorder { trace: Arc::clone(&self.trace), columns: self.columns.clone() };
        let mut run =
            Run { sink: &mut recorder, observer: &mut self.notes, cancel: self.setup.cancel };
        let mut pauses = Pauses { until: Some(until), ..Pauses::default() };
        let paused = match self.paused.take() {
            None => self.session.begin_transient(&self.spec, &mut pauses, &mut run)?,
            Some(paused) => {
                let waiting = (paused, false);
                self.session.resume_transient(&self.spec, waiting, &mut pauses, &mut run)?
            }
        };
        self.paused = paused;
        if self.paused.is_some() {
            return Ok(());
        }
        Err(SimError::Request("a device ended the simulation early".to_owned()))
    }

    /// Reads the trace.
    pub(super) fn read<T>(&self, read: impl FnOnce(&Trace) -> T) -> T {
        read(&self.trace.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Keeps where the simulation waits, to go on from there more than once.
    pub(super) fn keep(mut self) -> SimResult<Kept<'a>> {
        let Some(paused) = &mut self.paused else {
            return Err(SimError::Request("the simulation has ended".to_owned()));
        };
        let mut state = Vec::new();
        paused.write(&self.session.deck().circuit, &mut state)?;
        let mut trace = self.read(Trace::clone);
        trace.forget();
        let Self { session, setup, columns, spec, .. } = self;
        Ok(Kept { session, setup, columns, spec, trace, state })
    }

    /// Where the simulation waits.
    pub(super) fn now(&self) -> f64 {
        self.read(Trace::end)
    }

    pub(super) fn into_notes(self) -> Notes {
        self.notes
    }

    /// Lets an input follow an edge.
    pub(super) fn drive(&mut self, input: usize, ramp: Ramp) -> SimResult<()> {
        let points = self.setup.scale.points(ramp);
        let mut trace = self.trace.lock().unwrap_or_else(PoisonError::into_inner);
        trace.corners.extend(points.iter().map(|point| point.0));
        self.session.drive(&format!("vchar_in{input}"), &points)
    }

    /// Lets an input change now, and waits until the cell is at rest. The outputs must
    /// reach `levels`, as far as they are known. The trace begins with the event. False means that there was no rest in time.
    pub(super) fn event(
        &mut self,
        input: usize,
        ramp: Ramp,
        levels: &[Option<bool>],
    ) -> SimResult<bool> {
        self.trace.lock().unwrap_or_else(PoisonError::into_inner).forget();
        self.drive(input, ramp)?;
        self.rest(ramp.start, self.setup.scale.duration(ramp.slope), levels)
    }

    /// Waits for rest after inputs that began to change at `start` for so long. False means that
    /// there was none in time.
    pub(super) fn rest(
        &mut self,
        start: f64,
        duration: f64,
        levels: &[Option<bool>],
    ) -> SimResult<bool> {
        let (mut wait, mut before) = (2.0 * duration, f64::INFINITY);
        loop {
            self.go_on(start + wait)?;
            let share = self.unrest(start, wait, levels);
            let is_tail = share <= CHARGE_OF_TAIL && share > TAIL * before;
            if share <= CHARGE_AT_REST || is_tail {
                if self.setup.patience.extra > 0.0 {
                    self.go_on(start + wait + self.setup.patience.extra)?;
                }
                return Ok(true);
            }
            if wait >= self.setup.patience.longest {
                return Ok(false);
            }
            wait = (2.0 * wait).min(self.setup.patience.longest);
            before = share;
        }
    }

    /// The largest charge that still flows from a source in the second half of the time, as a share
    /// of that of the event. It is infinite while an output is not at its level.
    fn unrest(&self, start: f64, wait: f64, levels: &[Option<bool>]) -> f64 {
        let near = AT_REST * self.setup.scale.swing();
        self.read(|trace| {
            let from = trace.index_after(start + wait / 2.0);
            let outputs = levels.iter().enumerate().all(|(at, level)| {
                let rest =
                    level.map_or_else(|| trace.last(at), |level| self.setup.scale.volts(level));
                let (least, most) = trace.range(at, from);
                (least - rest).abs() < near && (most - rest).abs() < near
            });
            let begin = trace.index_after(start);
            let moved = |column: usize| trace.charge(column, begin, start).abs();
            // An input can drive a node inside, too.
            let first = self.setup.bench.supply_column(0);
            let sources = first..first + self.setup.bench.supplies.len() + self.setup.bench.inputs;
            let charge = sources.clone().map(moved).fold(LEAST_CHARGE, f64::max);
            if !outputs {
                return f64::INFINITY;
            }
            let change = |column: usize| {
                let (least, most) = trace.range(column, from);
                (most - least) * wait / 2.0 / charge
            };
            sources.map(change).fold(0.0, f64::max)
        })
    }

    /// Compares the outputs with the levels that they should have.
    pub(super) fn wrong_level(&self, levels: &[Option<bool>]) -> Option<(usize, f64)> {
        self.read(|trace| {
            let wrong = |(at, level): (usize, &Option<bool>)| {
                let found = trace.last(at);
                let expected = self.setup.scale.volts((*level)?);
                let is_wrong = (found - expected).abs() > LEVEL * self.setup.scale.swing();
                is_wrong.then_some((at, found))
            };
            levels.iter().enumerate().find_map(wrong)
        })
    }

    /// The power that the cell takes from all its sources at rest: the mean over the second half of
    /// the wait, as single currents have the errors of a step, which are as large as a leakage.
    pub(super) fn power(&self, inputs: Situation) -> f64 {
        self.read(|trace| {
            let from = trace.index_after(trace.end() - self.setup.patience.extra / 2.0);
            let supplies = self.setup.bench.supplies.iter().enumerate();
            let supplies = supplies
                .map(|(at, volts)| -volts * trace.mean(self.setup.bench.supply_column(at), from));
            let pins = (0..self.setup.bench.inputs).map(|at| {
                -self.setup.scale.volts(inputs.input(at))
                    * trace.mean(self.setup.bench.input_column(at), from)
            });
            supplies.sum::<f64>() + pins.sum::<f64>()
        })
    }
}

/// A simulation that waits, from which others can go on.
pub(super) struct Kept<'a> {
    session: Session,
    setup: Setup<'a>,
    columns: Vec<usize>,
    spec: AnalysisSpec,
    trace: Trace,
    state: Vec<u8>,
}

impl<'a> Kept<'a> {
    pub(super) fn course(&self) -> SimResult<Course<'a>> {
        let circuit = &self.session.deck().circuit;
        let paused = PausedTransient::read(circuit, &self.spec, &mut &self.state[..])?;
        Ok(Course {
            session: self.session.clone(),
            setup: self.setup,
            columns: self.columns.clone(),
            trace: Arc::new(Mutex::new(self.trace.clone())),
            paused: Some(paused),
            spec: self.spec.clone(),
            notes: Notes::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> Vec<SourceFile> {
        vec![SourceFile { path: "cells.cir".into(), text: text.to_owned() }]
    }

    #[test]
    fn pins_come_from_the_subcircuit() {
        let text = "Cells\n.subckt INVX a y\n.ends\n.SUBCKT Inv A\n* pins\n+ Y VDD\n\n+VSS w=1 l=2\n\
                    .ends\n.subckt nor a b params: w=1\n.ends\n.subckt buf a y w = 2\n.ends\n";
        let pins = |name| ports(&file(text), name).unwrap();
        assert_eq!(pins("inv"), ["A", "Y", "VDD", "VSS"]);
        assert_eq!(pins("nor"), ["a", "b"]);
        assert_eq!(pins("buf"), ["a", "y"]);
        assert!(ports(&file(text), "xor").is_none());
    }
}
