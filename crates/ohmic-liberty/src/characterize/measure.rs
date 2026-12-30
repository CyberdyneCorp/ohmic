//! Measures the events of a cell for every slope and load.

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_session::in_parallel;
use ohmic_session::verify::with_unit;

use super::bench::{Bench, Course, Notes, Patience, Setup};
use super::file::CellRequest;
use super::model::{Event, Situation, Walk};
use super::trace::{Ramp, Scale, Timing};

/// Events may take this many times the largest slope, or `LONGEST` if that is longer.
const SLOPES: f64 = 1000.0;
/// In seconds.
const LONGEST: f64 = 1e-6;
/// How long a cell with storage rests before its leakage is read, in seconds. Then no capacitance
/// matters any more.
const LEAKAGE_WAIT: f64 = 1e-4;

/// A cell and how to simulate it.
#[derive(Clone, Copy)]
pub(super) struct Job<'a> {
    pub(super) cell: &'a CellRequest,
    pub(super) bench: &'a Bench,
    /// The same circuit for the search for constraints.
    pub(super) quick: Option<&'a Bench>,
    pub(super) scale: Scale<'a>,
    pub(super) slopes: &'a [f64],
    /// Slopes for constraints.
    pub(super) constraints: &'a [f64],
    pub(super) degrade: f64,
    pub(super) splits_load: bool,
    pub(super) threads: usize,
    pub(super) cancel: &'a CancelToken,
}

/// What one event gave at one point of the table.
#[derive(Clone, Debug)]
pub(super) struct Reading {
    /// For each output that changes.
    pub(super) timings: Vec<Option<Timing>>,
    /// Internal energy of each output that changes, or of the input if none does.
    pub(super) energy: f64,
    /// Charge into the input per volt.
    pub(super) capacitance: f64,
}

/// An event with its readings: all loads for the first slope, then the next one.
#[derive(Clone, Debug)]
pub(super) struct Measured {
    pub(super) event: Event,
    pub(super) readings: Vec<Reading>,
}

/// A result with the warnings of its simulation.
type Noted<T> = (T, Vec<String>);

/// What a cell does, but for the constraints.
pub(super) struct Readings {
    /// The power at rest in each situation.
    pub(super) leakage: Vec<(Situation, f64)>,
    /// Events that change an output.
    pub(super) active: Vec<Measured>,
    /// The others, only with the smallest load.
    pub(super) quiet: Vec<Measured>,
}

impl<'a> Job<'a> {
    pub(super) fn patience(&self) -> Patience {
        let largest = self.slopes.iter().copied().fold(0.0, f64::max);
        Patience { longest: LONGEST.max(SLOPES * largest), extra: 0.0 }
    }

    pub(super) fn setup(&self, patience: Patience) -> Setup<'a> {
        Setup { bench: self.bench, scale: self.scale, patience, cancel: self.cancel }
    }

    /// An error with the name of the cell.
    pub(super) fn fail(&self, message: &str) -> SimError {
        SimError::Request(format!("cell `{}`: {message}", self.cell.name))
    }

    /// Adds the name of the cell, and what happened, to an error of the simulation.
    pub(super) fn explain(&self, error: SimError, place: &str) -> SimError {
        match error {
            SimError::Cancelled => SimError::Cancelled,
            other => self.fail(&format!("{place}: {other}")),
        }
    }

    /// Says which event it is, for messages.
    pub(super) fn describe(&self, event: Event, slope: f64, load: f64) -> String {
        let model = &self.cell.model;
        let edge = if event.rises() { "rises" } else { "falls" };
        // The only input of a gate has no others beside it.
        let state = match model.state(event.before, Some(event.input), true).to_string() {
            state if state == "1" => String::new(),
            state => format!(" while `{state}`"),
        };
        format!(
            "input `{}` {edge}{state}, slope {}, load {}",
            model.inputs[event.input],
            with_unit(slope, "s"),
            with_unit(load, "F")
        )
    }

    /// Everything that comes from tables of slopes and loads.
    pub(super) fn readings(&self, notes: &mut Notes) -> SimResult<Readings> {
        let model = &self.cell.model;
        let leakage = self.check(notes)?;
        let (active, quiet): (Vec<Event>, Vec<Event>) =
            model.events().into_iter().partition(|event| model.changes(*event).contains(&true));
        let active = self.measure(&active, &self.cell.loads, notes)?;
        let quiet = self.measure(&quiet, &self.cell.loads[..1], notes)?;
        Ok(Readings { leakage, active, quiet })
    }

    /// Compares the levels of the outputs with the functions in each situation, and reads the
    /// leakage there.
    fn check(&self, notes: &mut Notes) -> SimResult<Vec<(Situation, f64)>> {
        let situations = self.cell.model.situations();
        if self.cell.model.storage.is_some() {
            return self.check_storage(&situations, notes);
        }
        let results = in_parallel(&situations, self.threads, self.cancel, |situation| {
            let place = format!("with `{}`", self.cell.model.state(*situation, None, false));
            let course =
                Course::begin(self.setup(self.patience()), *situation, self.cell.loads[0], 1)
                    .map_err(|error| self.explain(error, &place))?;
            self.compare(&course, *situation)?;
            Ok(((*situation, course.power(*situation)), course.into_notes().0))
        })?;
        Ok(collect(results, notes))
    }

    fn check_storage(
        &self,
        situations: &[Situation],
        notes: &mut Notes,
    ) -> SimResult<Vec<(Situation, f64)>> {
        let model = &self.cell.model;
        let Some(walk) = model.walk(&[], situations) else {
            return Err(self.fail("not every state can be reached by changes of single inputs"));
        };
        let (slope, load) = (self.slopes[0], self.cell.loads[0]);
        let patience = Patience { extra: LEAKAGE_WAIT, ..self.patience() };
        let begin = Course::begin(self.setup(patience), walk.start, load, walk.events.len());
        let mut course = begin.map_err(|error| self.explain(error, "at the operating point"))?;
        let mut found: Vec<(Situation, f64)> = Vec::new();
        // The first operating point is a place, too.
        self.compare(&course, walk.start)?;
        let mut note = |course: &Course<'_>, here: Situation| {
            let place = situations.iter().find(|place| model.is_same(**place, here));
            if let Some(place) = place
                && !found.iter().any(|(known, _)| known == place)
            {
                found.push((*place, course.power(here)));
            }
        };
        note(&course, walk.start);
        for (event, _) in &walk.events {
            self.step(&mut course, *event, slope, load, false)?;
            self.compare(&course, event.after)?;
            note(&course, event.after);
        }
        found.sort_by_key(|(situation, _)| (situation.inputs, situation.stored));
        course.into_notes().0.into_iter().for_each(|text| notes.add(text));
        Ok(found)
    }

    fn compare(&self, course: &Course<'_>, situation: Situation) -> SimResult<()> {
        let model = &self.cell.model;
        let levels = model.levels(situation);
        let Some((output, volts)) = course.wrong_level(&levels) else { return Ok(()) };
        let level = if levels[output] == Some(true) { "high" } else { "low" };
        Err(self.fail(&format!(
            "with `{}` the output `{}` is at {}, but its function says that it is {level}",
            model.state(situation, None, false),
            model.outputs[output].name,
            with_unit(volts, "V"),
        )))
    }

    /// Lets one event happen. With `knows`, the outputs must reach their levels.
    pub(super) fn step(
        &self,
        course: &mut Course<'_>,
        event: Event,
        slope: f64,
        load: f64,
        knows: bool,
    ) -> SimResult<Ramp> {
        let ramp = Ramp { start: course.now(), slope, rises: event.rises() };
        let levels = self.cell.model.levels(event.after);
        let levels = if knows { levels } else { vec![None; levels.len()] };
        let settled = course
            .event(event.input, ramp, &levels)
            .map_err(|error| self.explain(error, &self.describe(event, slope, load)))?;
        if settled {
            return Ok(ramp);
        }
        let limit = with_unit(self.patience().longest, "s");
        let what = self.describe(event, slope, load);
        Err(self.fail(&format!("{what}: the cell does not come to rest at its levels in {limit}")))
    }

    fn measure(
        &self,
        events: &[Event],
        loads: &[f64],
        notes: &mut Notes,
    ) -> SimResult<Vec<Measured>> {
        let walks = self.cell.model.walks(events);
        let mut tasks: Vec<(&Walk, f64, f64)> = Vec::new();
        for slope in self.slopes {
            for load in loads {
                tasks.extend(walks.iter().map(|walk| (walk, *slope, *load)));
            }
        }
        let results = in_parallel(&tasks, self.threads, self.cancel, |(walk, slope, load)| {
            self.follow(walk, *slope, *load)
        })?;
        let mut measured: Vec<Measured> =
            events.iter().map(|event| Measured { event: *event, readings: Vec::new() }).collect();
        for (event, reading) in collect(results, notes).into_iter().flatten() {
            if let Some(place) = measured.iter_mut().find(|own| own.event == event) {
                place.readings.push(reading);
            }
        }
        if measured.iter().any(|own| own.readings.len() != self.slopes.len() * loads.len()) {
            return Err(self.fail("not every state can be reached by changes of single inputs"));
        }
        Ok(measured)
    }

    /// Measures the events of a walk at one point of the table.
    fn follow(
        &self,
        walk: &Walk,
        slope: f64,
        load: f64,
    ) -> SimResult<Noted<Vec<(Event, Reading)>>> {
        let begin = Course::begin(self.setup(self.patience()), walk.start, load, walk.events.len());
        let mut course = begin.map_err(|error| self.explain(error, "at the operating point"))?;
        let mut found = Vec::new();
        for (event, is_wanted) in &walk.events {
            // Others only lead to those that are measured.
            let slope = if *is_wanted { slope } else { self.slopes[0] };
            let ramp = self.step(&mut course, *event, slope, load, true)?;
            if *is_wanted {
                found.push((*event, self.read(&course, *event, ramp, load)?));
            }
        }
        Ok((found, course.into_notes().0))
    }

    /// Reads the event that has just happened.
    fn read(&self, course: &Course<'_>, event: Event, ramp: Ramp, load: f64) -> SimResult<Reading> {
        let model = &self.cell.model;
        let changes = model.changes(event);
        let levels = model.levels(event.after);
        let middle = self.scale.middle(ramp);
        let mut timings = Vec::new();
        for (output, changes) in changes.iter().enumerate() {
            let rises = levels[output] == Some(true);
            let read = || course.read(|trace| self.scale.timing(trace, output, rises, 0, middle));
            let timing = changes.then(read);
            if timing == Some(None) {
                let what = self.describe(event, ramp.slope, load);
                let name = &model.outputs[output].name;
                return Err(self.fail(&format!("{what}: the output `{name}` never switches")));
            }
            timings.push(timing.flatten());
        }
        let swing = self.scale.swing();
        let supplies = self.bench.supplies.iter().enumerate();
        let taken: f64 = course.read(|trace| {
            let charge = |at| -trace.charge(self.bench.supply_column(at), 0, middle);
            supplies.map(|(at, volts)| (volts - self.scale.low) * charge(at)).sum()
        });
        let count = changes.iter().filter(|changes| **changes).count();
        let rising = changes
            .iter()
            .zip(&levels)
            .filter(|(changes, level)| **changes && (self.splits_load || **level == Some(true)));
        let share = if self.splits_load { 0.5 } else { 1.0 };
        let of_loads = rising.count() as f64 * share * load * swing * swing;
        let into =
            course.read(|trace| -trace.charge(self.bench.input_column(event.input), 0, middle));
        let sign = if ramp.rises { 1.0 } else { -1.0 };
        Ok(Reading {
            timings,
            energy: (taken - of_loads) / count.max(1) as f64,
            capacitance: sign * into / swing,
        })
    }
}

/// Takes the notes out of the results of jobs.
fn collect<T>(results: Vec<Noted<T>>, notes: &mut Notes) -> Vec<T> {
    let take = |(result, texts): Noted<T>| {
        texts.into_iter().for_each(|text| notes.add(text));
        result
    };
    results.into_iter().map(take).collect()
}
