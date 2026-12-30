//! Slow signals beside carriers: which sources carry them, and how fast they change.
//!
//! With the time of the signals and that of the carriers apart (Brachtendorf and others, Electrical
//! Engineering 79, 1996), a source belongs to a carrier if it repeats with its period while the
//! signals stand still. All others are signals themselves.

use std::array::from_ref;

use ohmic_base::{PeriodicFailure, SimResult};
use ohmic_device::{Circuit, DeviceBatch};

use crate::sources::{Conduct, Parts, Single, Witness, is_other};

/// How many times over the analysis are looked at.
const PROBES: usize = 8;
/// Where they lie between even divisions.
const OFFSET: f64 = 0.381_966;
/// Shares of the period of a carrier at which its signal is looked at.
const PHASES: [f64; 2] = [0.137, 0.393];
/// Shares of a step at which a signal is looked at. A step may last many periods of a source that is
/// no signal at all, so these are no simple fractions: it would show the same value at each.
const PLACES: [f64; 4] = [0.070_710_678, 0.361_803_399, 0.641_592_654, 0.927_182_818];
/// How far the last of these may lie from the parabola through the others, as a share of the
/// largest value.
const SMOOTH: f64 = 0.02;

/// A source that changes with the slow time.
pub(crate) struct Signal {
    source: [Box<dyn DeviceBatch>; 1],
    kind: Kind,
    /// The largest value in each equation so far.
    sizes: Vec<f64>,
}

enum Kind {
    /// It follows the slow time alone.
    Slow,
    /// It changes a carrier with this period.
    Modulated(f64),
    /// A carrier that begins in the period between these times.
    Late([f64; 2]),
}

impl Signal {
    /// The first time after `time` where the signal has a corner.
    pub(crate) fn next_corner(&self, time: f64) -> Option<f64> {
        match self.kind {
            Kind::Late(ends) => ends.into_iter().find(|&end| end > time),
            _ => self.source[0].next_breakpoint(time).filter(|&corner| corner > time),
        }
    }

    /// The equation in which the signal is anything but smooth between two times.
    pub(crate) fn rough(
        &mut self,
        witness: &mut Witness<'_>,
        [from, to]: [f64; 2],
    ) -> Option<usize> {
        let period = match self.kind {
            Kind::Late(_) => return None,
            Kind::Slow => None,
            Kind::Modulated(period) => Some(period),
        };
        let phases = if period.is_some() { &PHASES[..] } else { &PHASES[..1] };
        for phase in phases {
            let values = PLACES.map(|place| {
                let time = from + place * (to - from);
                witness.slow = Some(time);
                let time = period.map_or(time, |period| phase * period);
                witness.values(from_ref(&self.source[0]), time).collect::<Vec<f64>>()
            });
            for (row, size) in self.sizes.iter_mut().enumerate() {
                let values = [0, 1, 2, 3].map(|place: usize| values[place][row]);
                *size = values.iter().fold(*size, |size, value| size.max(value.abs()));
                if distance(values) > SMOOTH * *size {
                    return Some(row);
                }
            }
        }
        None
    }
}

/// How far the last value lies from the parabola through the others.
fn distance([a, b, c, d]: [f64; 4]) -> f64 {
    let [ta, tb, tc, td] = PLACES;
    let first = (b - a) / (tb - ta);
    let second = ((c - b) / (tc - tb) - first) / (tc - ta);
    (d - a - (td - ta) * (first + (td - tb) * second)).abs()
}

/// Sorts the devices, as they behave from time zero until `stop`.
pub(crate) fn sort(
    circuit: &Circuit,
    near: &[f64],
    periods: &[f64],
    stop: f64,
) -> SimResult<(Parts, Vec<Signal>)> {
    let mut sorter = Sorter {
        witness: Witness::new(circuit, near),
        periods,
        probes: (0..PROBES).map(|k| (k as f64 + OFFSET) / PROBES as f64 * stop).collect(),
    };
    let mut parts = Parts {
        steady: Vec::new(),
        driven: vec![Vec::new(); periods.len()],
        waiting: None,
        later: None,
    };
    let mut signals = Vec::new();
    for batch in &circuit.batches {
        if sorter.is_constant(from_ref(batch))? {
            parts.steady.push(batch.clone());
            continue;
        }
        for single in batch.split() {
            if sorter.is_constant(from_ref(&single))? {
                parts.steady.push(single);
                continue;
            }
            let tone = sorter.tone(from_ref(&single))?;
            if let Some(kind) = sorter.kind(from_ref(&single), tone)? {
                let sizes = vec![0.0; 2 * near.len()];
                signals.push(Signal { source: [single.clone()], kind, sizes });
            }
            match tone {
                Some(tone) => parts.driven[tone].push(single),
                None => parts.steady.push(single),
            }
        }
    }
    Ok((parts, signals))
}

struct Sorter<'a> {
    witness: Witness<'a>,
    periods: &'a [f64],
    probes: Vec<f64>,
}

impl Sorter<'_> {
    /// What a source does in the period around a time where its signal stands still.
    fn conduct(&mut self, source: Single<'_>, period: f64, time: f64) -> SimResult<Conduct> {
        self.witness.slow = Some(time);
        self.witness.watch(source, period, (time / period).floor() * period)
    }

    fn is_constant(&mut self, source: Single<'_>) -> SimResult<bool> {
        let longest = self.periods.iter().copied().fold(0.0, f64::max);
        if source[0].next_breakpoint(0.0).is_some()
            || !matches!(self.conduct(source, longest, 0.0)?, Conduct::Steady)
        {
            return Ok(false);
        }
        let probes = self.probes.clone();
        self.witness.slow = None;
        let first: Vec<f64> = self.witness.values(source, 0.0).collect();
        Ok(probes.into_iter().all(|time| {
            self.witness.values(source, time).zip(&first).all(|(now, first)| !is_other(now, *first))
        }))
    }

    /// The carrier that a source follows, if there is one. Of several that fit, the fastest.
    fn tone(&mut self, source: Single<'_>) -> SimResult<Option<usize>> {
        let mut order: Vec<usize> = (0..self.periods.len()).collect();
        order.sort_by(|&a, &b| self.periods[a].total_cmp(&self.periods[b]));
        for tone in order {
            let (mut repeats, mut differs) = (0, 0);
            for time in self.probes.clone() {
                match self.conduct(source, self.periods[tone], time)? {
                    Conduct::Steady => {}
                    Conduct::Repeats => repeats += 1,
                    // The period in which it begins may be among these.
                    Conduct::Differs(_) => differs += 1,
                }
            }
            if repeats > differs {
                return Ok(Some(tone));
            }
        }
        Ok(None)
    }

    /// How a source depends on the slow time, or nothing if it does not.
    fn kind(&mut self, source: Single<'_>, tone: Option<usize>) -> SimResult<Option<Kind>> {
        let Some(tone) = tone else { return Ok(Some(Kind::Slow)) };
        let period = self.periods[tone];
        for phase in PHASES {
            let mut at = |slow: f64| -> Vec<f64> {
                self.witness.slow = Some(slow);
                self.witness.values(source, phase * period).collect()
            };
            let first = at(0.0);
            for &time in &self.probes {
                if at(time).iter().zip(&first).any(|(now, first)| is_other(*now, *first)) {
                    return Ok(Some(Kind::Modulated(period)));
                }
            }
        }
        if !matches!(self.conduct(source, period, 0.0)?, Conduct::Repeats) {
            self.witness.slow = None;
            if let Some(change) = self.witness.first_change(source, 0.0, None) {
                let start = (change.time / period).floor() * period;
                return Ok(Some(Kind::Late([start, start + period])));
            }
        }
        Ok(None)
    }
}

/// The error about a signal that changes within the period of a carrier.
pub(crate) fn too_fast(circuit: &Circuit, row: usize, time: f64) -> PeriodicFailure {
    let unknowns = &circuit.topology.unknowns;
    let unknown = unknowns[row % unknowns.len()].name.clone();
    PeriodicFailure::SignalTooFast { unknown, time }
}
