//! The gain of a feedback loop, measured at a voltage source in it: `.stb`.
//!
//! Cut at the source, the circuit is a two-port with the admittances `y`, seen from the two
//! ends of the source. Each end loads the other, so the gain of the loop is what goes through
//! the two-port over what stays at its ends:
//!
//! `T = (y12 + y21) / (y11 + y22)`.
//!
//! This is the loop gain of M. Tian, V. Visvanathan, J. Hantgan and K. Kundert, "Striving for
//! small-signal stability", IEEE Circuits and Devices Magazine 17(1), 2001. Where signals pass
//! in one direction only it is that of R. D. Middlebrook, "Measurement of loop gain in feedback
//! systems", International Journal of Electronics 38(4), 1975. `1 + T` is the sum of all four
//! admittances `D`, which is zero at a natural frequency of the closed loop, over `y11 + y22`.
//!
//! Nothing is cut: one volt in the source and one ampere into each of its ends, one after the
//! other, give all that is needed from the closed loop:
//!
//! | Excitation | Response |
//! | --- | --- |
//! | One volt | `(y12 + y22) / D` at the first end, `-(y11 + y21) / D` at the second |
//! | One ampere into the first end | the current `(y21 + y22) / D` through the source |
//! | One ampere into the second end | the current `-(y11 + y12) / D` |
//!
//! With `v1` and `v2` for the first two, `i1` and `i2` for the others without their sign, and
//! `d = (y11 y22 - y12 y21) / D^2`, each admittance follows without a loss of digits:
//! `y11 / D = v2 i2 + d`, `y22 / D = v1 i1 + d`, `y12 / D = v1 i2 - d` and `y21 / D = v2 i1 - d`.
//! The current with one volt times the voltage with one ampere is `-d`.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};
use ohmic_device::{Circuit, FrequencySweep, UnknownKind};
use ohmic_results::{Quantity, Run, STABILITY, TableInfo};

use crate::ac::Linearised;
use crate::frequency;
use crate::noise::input_pattern;
use crate::output::{self, RowWriter};
use crate::rest;

/// Stands for a frequency of zero, where a loop with a capacitor or an integrator in it may
/// have no gain or no end of it.
const LOWEST: f64 = 1e-9;
/// The phase is followed in steps of at most so many degrees.
const MOST_TURN: f64 = 45.0;
/// The largest ratio of two frequencies between which the phase is followed. Further apart, many
/// poles could turn it by a whole turn unseen.
const WIDEST: f64 = 1.6;
/// Frequencies closer than this, relative to each other, are not told apart.
const CLOSEST: f64 = 1e-12;
/// Between two frequencies as close, a zero or a resonance without losses turns the phase by
/// half a turn. More than this is such a jump.
const JUMP: f64 = 135.0;
/// Phases this close to half a turn, in degrees, are there but for rounding errors.
const ROUNDING: f64 = 1e-9;
/// The ratio of two frequencies that show how the gain begins.
const BESIDE: f64 = 1.01;
/// A gain below this is made of rounding errors and has no phase.
const NO_GAIN: f64 = 1e-12;
/// How far beside a frequency without a solution the gain is taken, relative to it.
const SHIFTS: [f64; 2] = [1e-9, 1e-6];
/// Most steps to find a crossing. Each one at least gains some digits.
const MOST_STEPS: usize = 100;
/// A source whose loop gain is nowhere larger than this is not in a loop.
const NO_LOOP: f64 = 1e-9;

/// Runs `.stb`.
pub(crate) fn run(
    circuit: &Circuit,
    source: &str,
    sweep: &FrequencySweep,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let frequencies = frequency::points(sweep, true)?;
    let linearised = Linearised::new(circuit, run.observer, run.cancel)?;
    let probe = Probe::new(circuit, source, &linearised)?;
    let grows = rest::grows(&linearised, run.cancel)?;
    let mut search = Search {
        linearised,
        probe,
        slope: 0.0,
        whole_turns: 0.0,
        unity: Vec::new(),
        reversed: Vec::new(),
    };

    let other = |name: &str| output::scale(name, Quantity::Other);
    let scale = output::scale("frequency", Quantity::Frequency);
    run.sink.begin(&TableInfo {
        analysis: STABILITY[0],
        title: circuit.title.clone(),
        complex: true,
        variables: vec![scale, other("loop_gain"), other("phase")],
    })?;
    let mut writer = RowWriter::default();
    let mut last: Option<Place> = None;
    let mut largest = 0.0_f64;
    for (index, &frequency) in frequencies.iter().enumerate() {
        run.cancel.check()?;
        let place = match last {
            None => search.start(frequency.max(LOWEST))?,
            Some(last) => search.follow(last, frequency, run.cancel)?,
        };
        largest = largest.max(place.gain.norm());
        writer.complex(run, frequency, &[place.gain, place.phase.into()])?;
        writer.progress(run, (index + 1) as f64 / frequencies.len() as f64);
        last = Some(place);
    }
    run.sink.end()?;
    if largest < NO_LOOP {
        run.observer.warning(&SimWarning::NoLoop { source: source.to_owned() });
    }
    if grows == Some(true) {
        run.observer.warning(&SimWarning::UnstableLoop);
    }
    summarise(&search, grows, run)
}

/// Writes the table with the margins.
fn summarise(search: &Search<'_>, grows: Option<bool>, run: &mut Run<'_>) -> SimResult<()> {
    let phase = nearest(&search.unity, |margin| margin);
    let gain = nearest(&search.reversed, f64::abs);
    let stable = match grows {
        Some(grows) => f64::from(u8::from(!grows)),
        None => 0.5,
    };
    let values = [
        ("phase_margin", Quantity::Other, phase[0]),
        ("phase_margin_frequency", Quantity::Frequency, phase[1]),
        ("phase_margin_count", Quantity::Other, search.unity.len() as f64),
        ("gain_margin", Quantity::Other, gain[0]),
        ("gain_margin_frequency", Quantity::Frequency, gain[1]),
        ("gain_margin_count", Quantity::Other, search.reversed.len() as f64),
        ("stable", Quantity::Other, stable),
    ];
    run.sink.begin(&TableInfo {
        analysis: STABILITY[1],
        title: search.linearised.circuit.title.clone(),
        complex: false,
        variables: values.iter().map(|(name, kind, _)| output::scale(name, *kind)).collect(),
    })?;
    run.sink.row(&values.map(|(.., value)| value))?;
    run.sink.end()
}

/// The margin with the smallest `size`, and its frequency. Without any they are no numbers.
fn nearest(margins: &[[f64; 2]], size: fn(f64) -> f64) -> [f64; 2] {
    let smallest = margins.iter().min_by(|a, b| size(a[0]).total_cmp(&size(b[0])));
    smallest.copied().unwrap_or([f64::NAN; 2])
}

/// The voltage source at which the loop is measured.
struct Probe {
    /// The unknown of its current, which flows from the first end to the second.
    branch: usize,
    ends: [usize; 2],
}

impl Probe {
    fn new(circuit: &Circuit, source: &str, linearised: &Linearised<'_>) -> SimResult<Self> {
        let reject = |what: &str| Err(SimError::Request(format!("`{source}` {what}")));
        let topology = &circuit.topology;
        let pattern = input_pattern(circuit, source)?;
        let is_current =
            |&&(row, _): &&(usize, f64)| topology.unknowns[row].kind == UnknownKind::Current;
        let Some(&(branch, _)) = pattern.first().filter(is_current) else {
            return reject(
                "cannot measure a loop gain: `.stb` needs a voltage source that the signal of \
                 the loop passes through",
            );
        };
        // The equation of the source says `v(first) - v(second)`.
        let entries = topology.entries.iter().zip(&linearised.evaluation().g);
        let own = entries.filter(|((row, column), value)| {
            row.index() == branch && !column.is_ground() && **value != 0.0
        });
        let (mut first, mut second, mut has_resistance) = (None, None, false);
        for ((_, column), &value) in own {
            match column.index() {
                column if column == branch => has_resistance = true,
                column if value > 0.0 => first = Some(column),
                column => second = Some(column),
            }
        }
        if has_resistance {
            return reject(
                "has a resistance of its own, so `.stb` cannot measure a loop gain with it: use \
                 a voltage source of 0 V without one",
            );
        }
        match (first, second) {
            (Some(first), Some(second)) => Ok(Self { branch, ends: [first, second] }),
            _ => reject(
                "has an end at ground, where no loop passes: put the source of `.stb` into the \
                 wire that carries the signal of the loop",
            ),
        }
    }
}

/// The loop gain at a frequency.
#[derive(Clone, Copy, Debug)]
struct Place {
    frequency: f64,
    gain: Complex64,
    /// In degrees, followed from the start of the sweep. Not a number until there is a gain.
    phase: f64,
}

impl Place {
    /// The next place, with the phase of `gain` that is closest to this one.
    fn next(&self, frequency: f64, gain: Complex64) -> Self {
        let turn = (gain.arg().to_degrees() - self.phase + 180.0).rem_euclid(360.0) - 180.0;
        let turn = if gain.norm() < NO_GAIN { 0.0 } else { turn };
        Self { frequency, gain, phase: self.phase + turn }
    }

    /// By how many decibels the gain can grow until it is 1.
    fn gain_margin(&self) -> f64 {
        -20.0 * self.gain.norm().log10()
    }

    fn is_large(&self) -> bool {
        self.gain.norm() >= 1.0
    }

    /// Counts the half turns, at which the gain is real and negative, that lie below the phase.
    fn half_turns(&self) -> f64 {
        ((self.phase - 180.0) / 360.0).floor()
    }

    fn is_at_half_turn(&self) -> bool {
        (self.phase.rem_euclid(360.0) - 180.0).abs() < ROUNDING
    }
}

/// Follows the loop gain over the frequency and keeps where it has a margin.
struct Search<'a> {
    linearised: Linearised<'a>,
    probe: Probe,
    /// By how many degrees for each hertz the phase turned in the last step.
    slope: f64,
    /// The turns, in degrees, from before the gain last rose above 1. They do not count: the
    /// gain goes around -1 only while it is larger than 1.
    whole_turns: f64,
    /// The phase margins, where the size of the gain is 1, with their frequencies.
    unity: Vec<[f64; 2]>,
    /// The gain margins, where the gain is real and negative, with their frequencies.
    reversed: Vec<[f64; 2]>,
}

impl Search<'_> {
    /// See the table at the top.
    fn exact_gain(&mut self, frequency: f64) -> SimResult<Complex64> {
        let Probe { branch, ends: [first, second] } = self.probe;
        let unknowns = self.linearised.circuit.topology.unknowns.len();
        let mut solver = self.linearised.factor(frequency)?;
        let mut respond = |row: usize| {
            let mut response = vec![Complex64::ZERO; unknowns];
            response[row] = Complex64::ONE;
            solver.solve(&mut response[1..]);
            response
        };
        let volt = respond(branch);
        let forward = respond(first);
        let backward = respond(second);
        let (v1, v2) = (volt[first], -volt[second]);
        let (i1, i2) = (forward[branch], -backward[branch]);
        let excess = -2.0 * volt[branch] * forward[first];
        Ok((v1 * i2 + v2 * i1 - excess) / (v1 * i1 + v2 * i2 + excess))
    }

    /// The loop gain at a frequency. Where a part of the circuit without losses swings by itself,
    /// the equations have no solution, and the gain is that right beside.
    fn gain(&mut self, frequency: f64) -> SimResult<Complex64> {
        let mut found = self.exact_gain(frequency);
        for shift in SHIFTS {
            if !matches!(found, Err(SimError::Singular { .. })) {
                break;
            }
            found = self.exact_gain(frequency * (1.0 + shift));
        }
        found
    }

    /// The first place. Its gain alone does not say how often the phase has turned. A gain that
    /// falls with the power `n` of the frequency has lagged by `n` quarters of a turn, and with
    /// positive feedback by half a turn more.
    fn start(&mut self, frequency: f64) -> SimResult<Place> {
        let gain = self.gain(frequency)?;
        if gain.norm() < NO_GAIN {
            return Ok(Place { frequency, gain, phase: f64::NAN });
        }
        let beside = self.gain(frequency * BESIDE)?;
        let power = (beside.norm() / gain.norm()).ln() / BESIDE.ln();
        let begin = if power.is_finite() { 90.0 * power } else { 0.0 };
        let turned = gain.arg().to_degrees() - begin;
        let phase = begin + 90.0 - (90.0 - turned).rem_euclid(360.0);
        self.slope = (beside / gain).arg().to_degrees() / (frequency * (BESIDE - 1.0));
        Ok(Place { frequency, gain, phase })
    }

    /// Goes on to the next frequency, with places between where they are far apart or the phase
    /// turns fast. In a delay it turns in proportion to the frequency, as the last step tells.
    fn follow(&mut self, from: Place, to: f64, cancel: &CancelToken) -> SimResult<Place> {
        let mut here = from;
        let mut ahead = vec![(to, self.gain(to)?)];
        let outside = from.gain.norm().max(ahead[0].1.norm());
        while let Some(&(frequency, gain)) = ahead.last() {
            cancel.check()?;
            let mut next = here.next(frequency, gain);
            let turn = next.phase - here.phase;
            let step = frequency - here.frequency;
            let ratio = frequency / here.frequency;
            let is_fast =
                gain.norm() >= NO_GAIN && turn.abs().max((self.slope * step).abs()) > MOST_TURN;
            if ratio > WIDEST || is_fast && ratio > 1.0 + CLOSEST {
                let between = (frequency * here.frequency).sqrt();
                ahead.push((between, self.gain(between)?));
                continue;
            }
            ahead.pop();
            if here.phase.is_nan() {
                here = self.start(frequency)?;
                continue;
            }
            self.slope = if turn.abs() > JUMP || step == 0.0 { 0.0 } else { turn / step };
            if turn.abs() > JUMP {
                next.phase = here.phase + jump(turn, gain.norm() > outside);
            }
            self.record(here, next)?;
            here = next;
        }
        Ok(here)
    }

    /// Keeps the margins between two places.
    fn record(&mut self, from: Place, to: Place) -> SimResult<()> {
        if from.is_large() != to.is_large() {
            let place = self.cross(from, to, |place| place.gain.norm().ln())?;
            if to.is_large() {
                self.whole_turns = 360.0 * (place.phase / 360.0).round();
            }
            let margin = 180.0 - (place.phase - self.whole_turns).abs();
            self.unity.push([margin, place.frequency]);
        }
        let turns = [from, to].map(|place| place.half_turns());
        // A gain that stays real has only rounding errors on both sides.
        let rests = from.is_at_half_turn() && to.is_at_half_turn();
        if turns[0] != turns[1] && !rests && (to.phase - from.phase).abs() <= JUMP {
            let level = 360.0 * turns[0].max(turns[1]) + 180.0;
            let place = self.cross(from, to, |place| place.phase - level)?;
            self.reversed.push([place.gain_margin(), place.frequency]);
        }
        Ok(())
    }

    /// Finds where `height` is zero, by straight lines between places on both sides of it. An
    /// end that stays twice counts half the next time (the Illinois method).
    fn cross(
        &mut self,
        from: Place,
        to: Place,
        height: impl Fn(&Place) -> f64,
    ) -> SimResult<Place> {
        let (mut a, mut b) = ((from, height(&from)), (to, height(&to)));
        for _ in 0..MOST_STEPS {
            if b.1 == 0.0 || a.1 == b.1 {
                break;
            }
            let share = a.1 / (a.1 - b.1);
            let frequency = a.0.frequency * (b.0.frequency / a.0.frequency).powf(share);
            let gain = self.gain(frequency)?;
            let place = from.next(frequency, gain);
            let found = (place, height(&place));
            let is_close = (frequency / b.0.frequency - 1.0).abs() < CLOSEST;
            if (found.1 > 0.0) == (b.1 > 0.0) {
                a.1 *= 0.5;
            } else {
                a = b;
            }
            b = found;
            if is_close {
                break;
            }
        }
        Ok(b.0)
    }
}

/// A resonance without losses, where the gain has no end, takes the phase back. A zero takes it
/// forward.
fn jump(turn: f64, is_resonance: bool) -> f64 {
    match (is_resonance, turn > 0.0) {
        (true, true) => turn - 360.0,
        (false, false) => turn + 360.0,
        _ => turn,
    }
}
