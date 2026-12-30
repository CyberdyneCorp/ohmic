//! Which devices depend on time, and with which period.
//!
//! No device says so. Each batch is evaluated alone at fixed unknowns and many
//! times instead, which works for every source, `time` in expressions included.

use std::array::from_ref;
use std::collections::BTreeMap;

use ohmic_base::{PeriodicFailure, SimResult};
use ohmic_device::{Circuit, DeviceBatch};
use ohmic_engine::toolkit::{Evaluator, Surroundings};

use crate::circuit::LONGEST_WAIT;

/// Evenly spread times at which a period is examined.
const TIMES: usize = 64;
/// Where these lie between the marks of an even division, so that they miss the
/// symmetries of common waveforms.
const OFFSET: f64 = 0.381_966;
/// Most corners between which times are examined, too.
const MOST_CORNERS: usize = 512;
/// Most corners without a change that are followed to the first one with it.
const MOST_FLAT: usize = 1 << 14;
/// The largest difference between two periods as a share of the swing.
const SAME: f64 = 1e-6;
/// How far the unknowns are moved from the solution at which devices are watched.
const SHIFT: f64 = 1e-3;
/// Spreads these shifts evenly.
const GOLDEN: f64 = 0.618_034;
/// Rounding errors, as a share of the values.
const ROUNDING: f64 = 1e-12;

/// One batch, in the form that evaluation takes.
pub(crate) type Single<'a> = &'a [Box<dyn DeviceBatch>; 1];

/// The devices of a circuit by the time they follow.
#[derive(Clone)]
pub(crate) struct Parts {
    /// Devices that do not depend on time.
    pub(crate) steady: Vec<Box<dyn DeviceBatch>>,
    /// Those that repeat with the period of each tone.
    pub(crate) driven: Vec<Vec<Box<dyn DeviceBatch>>>,
    /// A source that has rested so far and changes later.
    pub(crate) waiting: Option<Change>,
    /// A source that was active before and changes again after these periods. One
    /// that is back at its first value is left out: this is a kick for an
    /// oscillator, and what comes later is the next one.
    pub(crate) later: Option<Change>,
}

/// A change of a source.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Change {
    /// The equation that it acts on.
    pub(crate) row: usize,
    /// The corner of the waveform where it begins.
    pub(crate) time: f64,
}

impl Parts {
    /// Sorts the devices, as they behave during two periods from `start` on.
    /// The unknowns `near` are some solution of the circuit, where no expression
    /// is without a value.
    pub(crate) fn sort(
        circuit: &Circuit,
        near: &[f64],
        periods: &[f64],
        start: f64,
    ) -> SimResult<Self> {
        let mut witness = Witness::new(circuit, near);
        let mut parts = Self {
            steady: Vec::new(),
            driven: vec![Vec::new(); periods.len()],
            waiting: None,
            later: None,
        };
        let far = start + LONGEST_WAIT * periods.iter().copied().fold(0.0, f64::max);
        for batch in &circuit.batches {
            let has_corners = batch.next_breakpoint(start).is_some();
            if !has_corners && witness.is_steady(from_ref(batch), periods, start)? {
                parts.steady.push(batch.clone());
                continue;
            }
            for single in batch.split() {
                if witness.is_steady(from_ref(&single), periods, start)? {
                    if let Some(change) = witness.first_change(from_ref(&single), start, None) {
                        let has_begun =
                            witness.first_change(from_ref(&single), 0.0, Some(start)).is_some();
                        if !has_begun {
                            parts.waiting.get_or_insert(change);
                        } else if change.time < far
                            && witness.differs(from_ref(&single), 0.0, start)
                        {
                            parts.later.get_or_insert(change);
                        }
                    }
                    parts.steady.push(single);
                } else {
                    let tone = witness.tone(from_ref(&single), periods, start)?;
                    // A list of points repeats only until it ends.
                    if single.next_breakpoint(start).is_some()
                        && single.next_breakpoint(far).is_none()
                    {
                        let change = witness.first_change(from_ref(&single), start, None);
                        parts.later = parts.later.or(change);
                    }
                    parts.driven[tone].push(single);
                }
            }
        }
        Ok(parts)
    }

    /// Whether nothing depends on time.
    pub(crate) fn is_autonomous(&self) -> bool {
        self.driven.iter().all(Vec::is_empty)
    }
}

/// What a batch did during two periods.
pub(crate) enum Conduct {
    Steady,
    Repeats,
    /// The equation that differed most from one period to the next.
    Differs(usize),
}

/// Watches single batches.
pub(crate) struct Witness<'a> {
    circuit: &'a Circuit,
    evaluator: Evaluator,
    /// Values near a solution, but all different, so that no product with one
    /// of them is hidden by a zero.
    x: Vec<f64>,
    state: Vec<f64>,
    /// The time of the signals on modulated carriers, if it stands still.
    pub(crate) slow: Option<f64>,
}

impl<'a> Witness<'a> {
    pub(crate) fn new(circuit: &'a Circuit, near: &[f64]) -> Self {
        let topology = &circuit.topology;
        let shift =
            |k: usize| if k == 0 { 0.0 } else { SHIFT * (0.5 + (k as f64 * GOLDEN).fract()) };
        Self {
            circuit,
            evaluator: Evaluator::new(topology),
            x: near.iter().enumerate().map(|(k, value)| value + shift(k)).collect(),
            state: vec![0.0; topology.states],
            slow: None,
        }
    }

    /// The contributions of a batch at `time`.
    pub(crate) fn values(&mut self, batch: Single<'_>, time: f64) -> impl Iterator<Item = f64> {
        let surroundings =
            Surroundings { slow_time: self.slow, ..Surroundings::new(self.circuit, time) };
        self.evaluator.begin(&self.state);
        self.evaluator.add(batch, &surroundings, (&self.x, &self.state), false);
        self.evaluator.currents().iter().chain(self.evaluator.charges()).copied()
    }

    /// What the currents of a batch do at `times`: all that change, and those of
    /// the equations in `rows`.
    pub(crate) fn waves(&mut self, batch: Single<'_>, times: &[f64], rows: &[usize]) -> Vec<Wave> {
        let count = self.x.len();
        // A source acts on a few equations, and the others get a zero.
        let mut series: BTreeMap<usize, Vec<f64>> =
            rows.iter().map(|&row| (row, vec![0.0; times.len()])).collect();
        for (at, &time) in times.iter().enumerate() {
            let values = self.values(batch, time).take(count).enumerate();
            for (row, value) in values.filter(|(_, value)| *value != 0.0) {
                series.entry(row).or_insert_with(|| vec![0.0; times.len()])[at] = value;
            }
        }
        let changes = |values: &[f64]| {
            let mut range = Range::new(values.first().copied().unwrap_or_default());
            values.iter().for_each(|&value| range.add(value, value));
            range.swing() > ROUNDING * range.size()
        };
        series.retain(|row, values| *row > 0 && (rows.contains(row) || changes(values)));
        series.into_iter().map(|(row, values)| Wave { row, values }).collect()
    }

    fn is_steady(&mut self, batch: Single<'_>, periods: &[f64], start: f64) -> SimResult<bool> {
        let longest = periods.iter().copied().fold(0.0, f64::max);
        Ok(matches!(self.watch(batch, longest, start)?, Conduct::Steady))
    }

    /// The tone that a batch follows. Of several that fit, the fastest.
    fn tone(&mut self, batch: Single<'_>, periods: &[f64], start: f64) -> SimResult<usize> {
        let mut order: Vec<usize> = (0..periods.len()).collect();
        order.sort_by(|&a, &b| periods[a].total_cmp(&periods[b]));
        let mut worst = 1;
        for tone in order {
            match self.watch(batch, periods[tone], start)? {
                Conduct::Steady | Conduct::Repeats => return Ok(tone),
                Conduct::Differs(row) => worst = row,
            }
        }
        let unknown = self.circuit.topology.unknowns[worst].name.clone();
        let frequencies = periods.iter().map(|period| 1.0 / period).collect();
        Err(PeriodicFailure::SourceNotPeriodic { unknown, frequencies, start }.into())
    }

    /// Whether a batch has other values at one time than at another.
    fn differs(&mut self, batch: Single<'_>, time: f64, other: f64) -> bool {
        let first: Vec<f64> = self.values(batch, other).collect();
        self.values(batch, time).zip(&first).any(|(now, first)| is_other(now, *first))
    }

    /// Where a batch first differs from its values at the time `from`, as its
    /// corners tell: up to the time `until`, or whenever it is.
    pub(crate) fn first_change(
        &mut self,
        batch: Single<'_>,
        from: f64,
        until: Option<f64>,
    ) -> Option<Change> {
        let first: Vec<f64> = self.values(batch, from).collect();
        let count = self.x.len();
        let mut differs = |time: f64| {
            let mut rows = self.values(batch, time).zip(&first).enumerate();
            // The current into ground says nothing about the place.
            let found = rows.find(|(row, (now, first))| row % count > 0 && is_other(*now, **first));
            found.map(|(row, _)| row % count)
        };
        let end = until.unwrap_or(f64::INFINITY);
        let mut corner = from;
        for _ in 0..MOST_FLAT {
            let next = batch[0].next_breakpoint(corner).filter(|&next| next > corner && next < end);
            // Beyond the last corner any time will do, but one may be a zero.
            let last = until.unwrap_or(corner + corner.abs().max(f64::MIN_POSITIVE));
            let stretch = next.unwrap_or(last) - corner;
            if let Some(row) = [0.0, OFFSET, 1.0]
                .into_iter()
                // Before the first corner nothing happens that it could tell.
                .filter(|_| corner > from || until.is_some())
                .find_map(|share| differs(corner + share * stretch))
            {
                return Some(Change { row, time: corner });
            }
            corner = next?;
        }
        None
    }

    /// Compares the period from `start` with the next one.
    pub(crate) fn watch(
        &mut self,
        batch: Single<'_>,
        period: f64,
        start: f64,
    ) -> SimResult<Conduct> {
        let first: Vec<f64> = self.values(batch, start).collect();
        let mut rows: Vec<Range> = first.iter().map(|&value| Range::new(value)).collect();
        for time in times(batch, period, start) {
            let now: Vec<f64> = self.values(batch, time).collect();
            let later = self.values(batch, time + period);
            for ((range, now), later) in rows.iter_mut().zip(now).zip(later) {
                range.add(now, later);
            }
        }
        let count = self.x.len();
        let differs = |range: &Range| {
            range.difference > SAME * range.swing() + ROUNDING * range.size() || range.is_broken
        };
        if let Some(row) = rows.iter().position(differs) {
            return Ok(Conduct::Differs(row % count));
        }
        let steady = rows.iter().all(|range| range.swing() <= ROUNDING * range.size());
        Ok(if steady { Conduct::Steady } else { Conduct::Repeats })
    }
}

/// The current of a source in one equation at some times.
pub(crate) struct Wave {
    pub(crate) row: usize,
    pub(crate) values: Vec<f64>,
}

/// Whether two values differ by more than rounding.
pub(crate) fn is_other(a: f64, b: f64) -> bool {
    (a - b).abs() > ROUNDING * a.abs().max(b.abs())
}

/// The values of one equation over time.
struct Range {
    least: f64,
    most: f64,
    /// The largest difference between two periods.
    difference: f64,
    /// Whether it was not a number at some time.
    is_broken: bool,
}

impl Range {
    fn new(value: f64) -> Self {
        Self { least: value, most: value, difference: 0.0, is_broken: false }
    }

    fn add(&mut self, now: f64, later: f64) {
        self.is_broken |= !(now.is_finite() && later.is_finite());
        self.least = self.least.min(now).min(later);
        self.most = self.most.max(now).max(later);
        self.difference = self.difference.max((later - now).abs());
    }

    fn swing(&self) -> f64 {
        self.most - self.least
    }

    fn size(&self) -> f64 {
        self.least.abs().max(self.most.abs())
    }
}

/// Times in the period from `start` at which a waveform shows itself: evenly
/// spread ones, and one between any two corners of either period, so that no
/// narrow pulse is missed.
fn times(batch: Single<'_>, period: f64, start: f64) -> Vec<f64> {
    let mut times: Vec<f64> =
        (0..TIMES).map(|k| start + (k as f64 + OFFSET) / TIMES as f64 * period).collect();
    let end = start + 2.0 * period;
    let mut from = start;
    for _ in 0..MOST_CORNERS {
        let next = batch[0].next_breakpoint(from).filter(|&corner| corner > from && corner < end);
        let middle = from + 0.5 * (next.unwrap_or(end) - from);
        times.push(if middle >= start + period { middle - period } else { middle });
        let Some(corner) = next else { break };
        from = corner;
    }
    times
}
