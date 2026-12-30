//! Finds setup, hold, recovery and removal times and the shortest pulses by bisection.

use ohmic_base::SimResult;
use ohmic_session::in_parallel;
use ohmic_session::verify::with_unit;

use super::bench::{Course, Kept, Notes};
use super::emit::{NANO, table};
use super::measure::Job;
use super::model::{Event, Situation, Storage};
use super::trace::Ramp;
use crate::format::{Group, Value};

/// Bisection ends when it knows a time so well, in seconds.
const WIDTH: f64 = 0.5e-12;
/// An output that has to keep its level may leave it by this share of the supply.
const GLITCH: f64 = 0.1;

/// What a time counts from and to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// The input changes before the gate does.
    Before,
    /// The input changes after the gate did.
    After,
    /// The input changes, and back.
    Pulse,
}

/// What must not get worse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Watch {
    /// The delay from the gate to the outputs.
    Gate,
    /// That from the first edge of the input.
    First,
    /// That from the second edge of the input.
    Second,
    /// The outputs must keep their level.
    Level,
}

/// One way to measure a constraint: the situation where it begins, and what follows.
#[derive(Clone, Debug)]
struct Case {
    rule: Rule,
    watch: Watch,
    timing_type: String,
    input: usize,
    /// The first edge of the input.
    rises: bool,
    start: Situation,
    /// The situation at the end of a good try.
    end: Situation,
    /// The events of an endless time, the last of which gives the delay to compare with. There
    /// are none if the outputs keep their level.
    slow: Vec<Event>,
}

/// The slopes of one entry of a table: that of the gate, and that of the input.
#[derive(Clone, Copy)]
struct Slopes {
    gate: f64,
    input: f64,
}

impl Job<'_> {
    /// The groups with constraints for each input.
    pub(super) fn limits(&self, notes: &mut Notes) -> SimResult<Vec<Vec<Group>>> {
        Self { bench: self.quick.unwrap_or(self.bench), ..*self }.find_limits(notes)
    }

    fn find_limits(&self, notes: &mut Notes) -> SimResult<Vec<Vec<Group>>> {
        let inputs = self.cell.model.inputs.len();
        let mut groups = vec![Vec::new(); inputs];
        let Some(gate) = self.gate() else { return Ok(groups) };
        let mut tables: Vec<Vec<Case>> = Vec::new();
        for case in self.cases(gate) {
            let is_same = |own: &&mut Vec<Case>| {
                (own[0].input, own[0].rises) == (case.input, case.rises)
                    && own[0].timing_type == case.timing_type
            };
            match tables.iter_mut().find(is_same) {
                // A delay says more than a level.
                Some(own) if own[0].watch == Watch::Level && case.watch != Watch::Level => {
                    *own = vec![case];
                }
                Some(own) if own[0].watch != Watch::Level && case.watch == Watch::Level => {}
                Some(own) => own.push(case),
                None => tables.push(vec![case]),
            }
        }
        let all: Vec<&Case> = tables.iter().flatten().collect();
        let starts = in_parallel(&all, self.threads, self.cancel, |case| self.prepare(case))?;
        let mut starts = all.into_iter().zip(&starts);
        let tasks: Vec<(&Case, &Kept<'_>, Slopes)> = tables
            .iter()
            .flat_map(|cases| {
                let cases: Vec<_> = starts.by_ref().take(cases.len()).collect();
                let gates = if cases[0].0.rule == Rule::Pulse {
                    &self.constraints[..1]
                } else {
                    self.constraints
                };
                let pairs = gates.iter().flat_map(|gate| {
                    self.constraints.iter().map(|input| Slopes { gate: *gate, input: *input })
                });
                let of = move |slopes| {
                    cases.clone().into_iter().map(move |(case, kept)| (case, kept, slopes))
                };
                pairs.flat_map(of)
            })
            .collect();
        let found = in_parallel(&tasks, self.threads, self.cancel, |(case, kept, slopes)| {
            self.bisect(case, kept, gate, *slopes)
        })?;
        let mut results = tasks.iter().zip(found);
        for cases in &tables {
            let case = &cases[0];
            let size = self.constraints.len();
            let points = if case.rule == Rule::Pulse { size } else { size * size };
            let mut values = Vec::new();
            for _ in 0..points {
                let own = results.by_ref().take(cases.len());
                let worst = own.fold(f64::NEG_INFINITY, |worst, (_, (time, texts))| {
                    texts.into_iter().for_each(|text| notes.add(text));
                    worst.max(time)
                });
                values.push(worst * NANO);
            }
            self.add_table(&mut groups[case.input], case, gate, &values);
        }
        Ok(groups)
    }

    /// The input that is the clock or the enable.
    fn gate(&self) -> Option<usize> {
        let model = &self.cell.model;
        let name = model.storage.as_ref()?.gate().names().first()?;
        model.inputs.iter().position(|input| input == name)
    }

    fn add_table(&self, groups: &mut Vec<Group>, case: &Case, gate: usize, values: &[f64]) {
        let size = self.constraints.len();
        let is_pulse = case.rule == Rule::Pulse;
        let related = if is_pulse { case.input } else { gate };
        let name = if case.rises { "rise_constraint" } else { "fall_constraint" };
        let table = if is_pulse {
            table(name, &format!("width_{size}"), self.constraints, None, values)
        } else {
            let second = Some((self.constraints, NANO));
            table(name, &format!("constraint_{size}x{size}"), self.constraints, second, values)
        };
        let is_same = |group: &&mut Group| group.text("timing_type") == Some(&case.timing_type);
        if let Some(group) = groups.iter_mut().find(is_same) {
            group.push(table);
            return;
        }
        let mut group = Group::new("timing", "");
        group.set("related_pin", Value::quoted(self.cell.model.inputs[related].as_str()));
        group.set("timing_type", Value::word(case.timing_type.as_str()));
        group.push(table);
        groups.push(group);
    }

    /// Everything that can go wrong at the edge of the gate that takes the bit over.
    fn cases(&self, gate: usize) -> Vec<Case> {
        let model = &self.cell.model;
        let is_latch = matches!(model.storage, Some(Storage::Latch { .. }));
        let mut cases = Vec::new();
        for start in model.situations() {
            for input in 0..model.inputs.len() {
                if model.is_open(start.inputs) == is_latch && input != gate {
                    cases.extend(self.before(start, input, gate, is_latch));
                    cases.extend(self.after(start, input, gate, is_latch));
                }
                cases.extend(self.pulse(start, input, gate, is_latch));
            }
        }
        cases
    }

    /// `setup` or `recovery`, or for the time after the edge, `hold` or `removal`.
    fn name(&self, names: [&str; 2], start: Situation, input: usize, gate: usize) -> String {
        let model = &self.cell.model;
        let after = model.event(start, input).after;
        let is_forced = model.forced(start.inputs) != model.forced(after.inputs);
        let edge = if start.input(gate) { "falling" } else { "rising" };
        format!("{}_{edge}", names[usize::from(is_forced)])
    }

    fn before(&self, start: Situation, input: usize, gate: usize, is_latch: bool) -> Option<Case> {
        let model = &self.cell.model;
        let first = model.event(start, input);
        let second = model.event(first.after, gate);
        let missed = model.event(start, gate).after;
        let matters = second.after.stored? != missed.stored?;
        if !matters || model.forced(first.after.inputs) != [false; 2] {
            return None;
        }
        let watched = if is_latch { first } else { second };
        let switches = model.changes(watched).contains(&true);
        let watch = match (switches, is_latch) {
            (false, _) => Watch::Level,
            (true, true) => Watch::First,
            (true, false) => Watch::Gate,
        };
        let mut slow = if is_latch { vec![first] } else { vec![first, second] };
        if watch == Watch::Level {
            slow.clear();
        }
        Some(Case {
            rule: Rule::Before,
            watch,
            timing_type: self.name(["setup", "recovery"], start, input, gate),
            input,
            rises: first.rises(),
            start,
            end: second.after,
            slow,
        })
    }

    fn after(&self, start: Situation, input: usize, gate: usize, is_latch: bool) -> Option<Case> {
        let model = &self.cell.model;
        let first = model.event(start, gate);
        let second = model.event(first.after, input);
        let missed = model.event(model.event(start, input).after, gate).after;
        let matters = first.after.stored? != missed.stored?;
        if !matters || model.forced(second.after.inputs) != [false; 2] {
            return None;
        }
        let switches = !is_latch && model.changes(first).contains(&true);
        Some(Case {
            rule: Rule::After,
            watch: if switches { Watch::Gate } else { Watch::Level },
            timing_type: self.name(["hold", "removal"], start, input, gate),
            input,
            rises: second.rises(),
            start,
            end: second.after,
            slow: if switches { vec![first] } else { Vec::new() },
        })
    }

    /// Pulses that open the gate, that close the clock of a flip-flop, and those of clear and
    /// preset.
    fn pulse(&self, start: Situation, input: usize, gate: usize, is_latch: bool) -> Option<Case> {
        let model = &self.cell.model;
        let first = model.event(start, input);
        let second = model.event(first.after, input);
        let is_open = model.is_open(start.inputs);
        let is_forced = model.forced(start.inputs) != [false; 2];
        let forces = model.forced(first.after.inputs) != [false; 2];
        let closes = input == gate && is_open;
        if is_forced || (input != gate && (!forces || is_open)) || (closes && is_latch) {
            return None;
        }
        let watched = if closes { second } else { first };
        if !model.changes(watched).contains(&true) || second.after.stored != watched.after.stored {
            return None;
        }
        Some(Case {
            rule: Rule::Pulse,
            watch: if closes { Watch::Second } else { Watch::First },
            timing_type: "min_pulse_width".to_owned(),
            input,
            rises: first.rises(),
            start,
            end: second.after,
            slow: if closes { vec![first, second] } else { vec![first] },
        })
    }

    /// The shortest time of a case that still works.
    fn bisect(
        &self,
        case: &Case,
        kept: &Kept<'_>,
        gate: usize,
        slopes: Slopes,
    ) -> SimResult<(f64, Vec<String>)> {
        let model = &self.cell.model;
        let place = format!(
            "`{}` of input `{}` at {} from `{}`, slopes {} and {}",
            case.timing_type,
            model.inputs[case.input],
            if case.rises { "its rise" } else { "its fall" },
            model.state(case.start, None, true),
            with_unit(slopes.gate, "s"),
            with_unit(slopes.input, "s"),
        );
        let explain = |error| self.explain(error, &place);
        let mut notes = Notes::default();
        let delays = self.slow_delays(kept, case, gate, slopes)?;
        let tries = Tries { job: self, case, gate, slopes, kept, delays };
        // The second edge of a pulse begins where the first one ends.
        let edge = |rises| Ramp { start: 0.0, slope: slopes.input, rises };
        let full = self.scale.duration(slopes.input) + self.scale.middle(edge(!case.rises))
            - self.scale.middle(edge(case.rises));
        let step = self.scale.duration(slopes.input.max(slopes.gate));
        let limit = self.patience().longest;
        let mut attempt = |time: f64| tries.works(time, &mut notes).map_err(explain);
        // A pulse has to reach the full supply.
        let mut bad = if case.rule == Rule::Pulse { full } else { -step };
        let mut good = 2.0 * step;
        while !attempt(good)? {
            bad = good;
            good *= 2.0;
            if good > limit {
                let limit = with_unit(limit, "s");
                return Err(self.fail(&format!("{place}: not even {limit} are enough")));
            }
        }
        if case.rule == Rule::Pulse && bad == full && attempt(full)? {
            return Ok((full, notes.0));
        }
        while case.rule != Rule::Pulse && bad < 0.0 && attempt(bad)? {
            good = bad;
            bad *= 2.0;
            if -bad > limit {
                return Err(self.fail(&format!("{place}: every time is enough")));
            }
        }
        while good - bad > WIDTH {
            let middle = f64::midpoint(bad, good);
            if attempt(middle)? {
                good = middle;
            } else {
                bad = middle;
            }
        }
        Ok((good, notes.0))
    }

    /// Brings the cell into the situation where a case starts.
    fn prepare(&self, case: &Case) -> SimResult<Kept<'_>> {
        let model = &self.cell.model;
        let Some(walk) = model.walk(&[], &[case.start]) else {
            return Err(self.fail("not every state can be reached by changes of single inputs"));
        };
        let events = walk.events.len() + case.slow.len() + 2;
        let load = self.cell.loads[0];
        let mut course = Course::begin(self.setup(self.patience()), walk.start, load, events)?;
        for (event, _) in &walk.events {
            self.step(&mut course, *event, self.slopes[0], load, true)?;
        }
        course.keep()
    }

    /// The delays to compare with, for each output that has one.
    fn slow_delays(
        &self,
        kept: &Kept<'_>,
        case: &Case,
        gate: usize,
        slopes: Slopes,
    ) -> SimResult<Vec<Option<f64>>> {
        let model = &self.cell.model;
        let Some(last) = case.slow.last() else { return Ok(vec![None; model.outputs.len()]) };
        let mut course = kept.course()?;
        let load = self.cell.loads[0];
        let mut ramp = Ramp { start: 0.0, slope: slopes.input, rises: true };
        for event in &case.slow {
            let slope = if event.input == gate && case.rule != Rule::Pulse {
                slopes.gate
            } else {
                slopes.input
            };
            ramp = self.step(&mut course, *event, slope, load, true)?;
        }
        let levels = model.levels(last.after);
        let delay = |(output, changes): (usize, bool)| {
            changes.then(|| self.delay(&course, output, levels[output], ramp)).flatten()
        };
        Ok(model.changes(*last).into_iter().enumerate().map(delay).collect())
    }

    fn delay(
        &self,
        course: &Course<'_>,
        output: usize,
        level: Option<bool>,
        ramp: Ramp,
    ) -> Option<f64> {
        let middle = self.scale.middle(ramp);
        let rises = level == Some(true);
        let timing = course.read(|trace| self.scale.timing(trace, output, rises, 0, middle));
        timing.map(|timing| timing.delay)
    }
}

/// The attempts for one entry of a table.
struct Tries<'a> {
    job: &'a Job<'a>,
    case: &'a Case,
    gate: usize,
    slopes: Slopes,
    kept: &'a Kept<'a>,
    delays: Vec<Option<f64>>,
}

impl Tries<'_> {
    /// Whether the cell does what it should with this time.
    fn works(&self, time: f64, notes: &mut Notes) -> SimResult<bool> {
        let Self { job, case, .. } = self;
        let model = &job.cell.model;
        let mut course = self.kept.course()?;
        let start = course.now();
        let (first, second) = self.ramps(time, start);
        let gate = if case.rule == Rule::Pulse { case.input } else { self.gate };
        // The later one of a pulse has to follow the first one.
        course.drive(case.input, first)?;
        course.drive(gate, second)?;
        let end = |ramp: Ramp| ramp.start + job.scale.duration(ramp.slope);
        let duration = end(first).max(end(second)) - start;
        let unknown = vec![None; model.outputs.len()];
        let is_at_rest = course.rest(start, duration, &unknown)?;
        let levels = model.levels(case.end);
        let works = is_at_rest
            && course.wrong_level(&levels).is_none()
            && match case.watch {
                Watch::Level => self.keeps(&course, &levels),
                Watch::Gate | Watch::Second => self.is_fast(&course, &levels, second),
                Watch::First => self.is_fast(&course, &levels, first),
            };
        course.into_notes().0.into_iter().for_each(|text| notes.add(text));
        Ok(works)
    }

    /// The edge of the input, and that of the gate or the second one of the input.
    fn ramps(&self, time: f64, now: f64) -> (Ramp, Ramp) {
        let Self { job, case, slopes, .. } = self;
        let is_pulse = case.rule == Rule::Pulse;
        let gate_rises = if is_pulse { !case.rises } else { !case.start.input(self.gate) };
        let gate_slope = if is_pulse { slopes.input } else { slopes.gate };
        let input = Ramp { start: 0.0, slope: slopes.input, rises: case.rises };
        let gate = Ramp { start: 0.0, slope: gate_slope, rises: gate_rises };
        // From the middle of the gate to that of the input.
        let distance = if case.rule == Rule::After { time } else { -time };
        let offset = job.scale.middle(gate) + distance - job.scale.middle(input);
        let begin = now + (-offset).max(0.0);
        (Ramp { start: begin + offset, ..input }, Ramp { start: begin, ..gate })
    }

    fn keeps(&self, course: &Course<'_>, levels: &[Option<bool>]) -> bool {
        let scale = self.job.scale;
        let near = GLITCH * scale.swing();
        levels.iter().enumerate().all(|(output, level)| {
            let (least, most) = course.read(|trace| trace.range(output, 0));
            let own = level.map(|level| scale.volts(level));
            own.is_none_or(|own| own - least < near && most - own < near)
        })
    }

    fn is_fast(&self, course: &Course<'_>, levels: &[Option<bool>], ramp: Ramp) -> bool {
        let mut slow = self.delays.iter().enumerate();
        slow.all(|(output, slow)| {
            let Some(slow) = slow else { return true };
            let delay = self.job.delay(course, output, levels[output], ramp);
            delay.is_some_and(|delay| delay <= slow + self.job.degrade * slow.abs())
        })
    }
}
