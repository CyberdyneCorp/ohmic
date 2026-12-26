//! Which devices depend on time, and with which period.
//!
//! No device says so. Each batch is evaluated alone at fixed unknowns and many
//! times instead, which works for every source, `time` in expressions included.

use std::array::from_ref;

use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, DeviceBatch};
use ohmic_engine::toolkit::{Evaluator, Surroundings};

/// Evenly spread times at which a period is examined.
const TIMES: usize = 64;
/// Where these lie between the marks of an even division, so that they miss the
/// symmetries of common waveforms.
const OFFSET: f64 = 0.381_966;
/// Most corners between which times are examined, too.
const MOST_CORNERS: usize = 512;
/// The largest difference between two periods as a share of the swing.
const SAME: f64 = 1e-6;
/// How far the unknowns are moved from the solution at which devices are watched.
const SHIFT: f64 = 1e-3;
/// Spreads these shifts evenly.
const GOLDEN: f64 = 0.618_034;
/// Rounding errors, as a share of the values.
const ROUNDING: f64 = 1e-12;

/// One batch, in the form that evaluation takes.
type Single<'a> = &'a [Box<dyn DeviceBatch>; 1];

/// The devices of a circuit by the time they follow.
#[derive(Clone)]
pub(crate) struct Parts {
    /// Devices that do not depend on time.
    pub(crate) steady: Vec<Box<dyn DeviceBatch>>,
    /// Those that repeat with the period of each tone.
    pub(crate) driven: Vec<Vec<Box<dyn DeviceBatch>>>,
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
        let mut parts = Self { steady: Vec::new(), driven: vec![Vec::new(); periods.len()] };
        for batch in &circuit.batches {
            if witness.is_steady(from_ref(batch), periods, start)? {
                parts.steady.push(batch.clone());
                continue;
            }
            for single in batch.split() {
                if witness.is_steady(from_ref(&single), periods, start)? {
                    parts.steady.push(single);
                } else {
                    let tone = witness.tone(from_ref(&single), periods, start)?;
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
enum Conduct {
    Steady,
    Repeats,
    /// The equation that differed most from one period to the next.
    Differs(usize),
}

/// Watches single batches.
struct Witness<'a> {
    circuit: &'a Circuit,
    evaluator: Evaluator,
    /// Values near a solution, but all different, so that no product with one
    /// of them is hidden by a zero.
    x: Vec<f64>,
    state: Vec<f64>,
}

impl<'a> Witness<'a> {
    fn new(circuit: &'a Circuit, near: &[f64]) -> Self {
        let topology = &circuit.topology;
        let shift =
            |k: usize| if k == 0 { 0.0 } else { SHIFT * (0.5 + (k as f64 * GOLDEN).fract()) };
        Self {
            circuit,
            evaluator: Evaluator::new(topology),
            x: near.iter().enumerate().map(|(k, value)| value + shift(k)).collect(),
            state: vec![0.0; topology.states],
        }
    }

    /// The contributions of a batch at `time`.
    fn values(&mut self, batch: Single<'_>, time: f64) -> impl Iterator<Item = f64> {
        let surroundings = Surroundings::new(self.circuit, time);
        self.evaluator.begin(&self.state);
        self.evaluator.add(batch, &surroundings, (&self.x, &self.state), false);
        self.evaluator.currents().iter().chain(self.evaluator.charges()).copied()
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
        let frequencies: Vec<String> =
            periods.iter().map(|period| format!("{} Hz", (1.0 / period) as f32)).collect();
        Err(SimError::Request(format!(
            "the source that acts on `{}` does not repeat with {} from {start:e} s on; every \
             source must follow one of the frequencies asked for",
            self.circuit.topology.unknowns[worst].name,
            frequencies.join(" or ")
        )))
    }

    /// Compares the period from `start` with the next one.
    fn watch(&mut self, batch: Single<'_>, period: f64, start: f64) -> SimResult<Conduct> {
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
