//! Slow devices of large circuits: evaluated on several threads, and left out while they rest.
//!
//! A transistor of BSIM4 takes microseconds, a hundred times as long as adding what it says.
//! So every such device writes down its numbers, on whatever thread, and one thread adds them
//! in the order of the devices. The sums have the same bits for any number of threads.
//!
//! In a transient analysis most of the logic waits. A device whose voltages have hardly changed
//! since its last evaluation is not evaluated again. Its currents and charges are continued to
//! first order instead, so what is missing is of second order: for a current that grows by `e`
//! per thermal voltage, half the square of the change in thermal voltages. The limit keeps this
//! below a hundredth of `reltol`. SPICE knows this as bypass, with a limit of its own.

use std::cell::Cell;

use ohmic_base::{MatrixSlot, SimResult, StateSlot, Unknown};
use ohmic_device::{Circuit, DeviceBatch, EvalContext, Options, Place, Record, Stamps, Topology};
use rayon::prelude::*;

use crate::snapshot::{Tape, damaged};

/// With fewer slow devices than this in a batch, none rests and none has a record.
const FEWEST: usize = 64;

/// Several threads start if at least so many devices did not rest the last time. The threads take
/// some 50 microseconds to meet, and those that wait keep a core busy.
const FEWEST_FOR_THREADS: usize = 200;

/// The fewest devices that a thread takes at a time, about 20 microseconds of work. Larger parts
/// make fast cores wait for slow ones.
const AT_A_TIME: usize = 8;

/// More numbers than any device adds, to notice a damaged snapshot. A device with more never
/// rests, so that the positions in a [`Slope`] fit: each number is by two unknowns at most.
const MOST_TERMS: u64 = 1 << 15;

/// The part of `reltol` that a current of a resting device may be wrong by.
const SHARE: f64 = 0.01;

/// Boltzmann's constant over the charge of an electron, in volts per kelvin.
const THERMAL_VOLTAGE_PER_KELVIN: f64 = 8.617_333e-5;

thread_local! {
    static IS_ALONE: Cell<bool> = const { Cell::new(false) };
}

/// Does `work`, in which every analysis evaluates its devices on this thread only. That is best
/// while other analyses use the other threads.
pub fn on_one_thread<T>(work: impl FnOnce() -> T) -> T {
    let before = IS_ALONE.replace(true);
    let result = work();
    IS_ALONE.set(before);
    result
}

/// Whether an analysis of this circuit gives work to other threads, if it may.
#[must_use]
pub fn uses_threads(circuit: &Circuit) -> bool {
    circuit.batches.iter().any(|batch| batch.slow_devices() >= FEWEST_FOR_THREADS)
}

/// The last evaluation of each slow device.
#[derive(Debug)]
pub(crate) struct Records {
    /// One list for each batch, empty for those that need none.
    batches: Vec<Vec<Kept>>,
    /// How many devices of each batch did not rest the last time.
    busy: Vec<usize>,
}

impl Records {
    /// Nothing for a circuit that is too small.
    pub(crate) fn new(circuit: &Circuit) -> Option<Self> {
        let count = |batch: &dyn DeviceBatch| Some(batch.slow_devices()).filter(|n| *n >= FEWEST);
        let batches: Vec<_> = circuit
            .batches
            .iter()
            .map(|batch| {
                let kept = Kept { can_rest: batch.can_rest(), ..Kept::default() };
                vec![kept; count(&**batch).unwrap_or(0)]
            })
            .collect();
        let is_needed = batches.iter().any(|batch| !batch.is_empty());
        let busy = batches.iter().map(Vec::len).collect();
        is_needed.then_some(Self { batches, busy })
    }

    /// Evaluates every device again the next time.
    pub(crate) fn forget(&mut self) {
        self.batches.iter_mut().flatten().for_each(|kept| kept.gmin = None);
    }

    /// Exchanges what devices may go on from, so that the rest of an analysis stays the same.
    pub(crate) fn exchange(
        &mut self,
        (topology, links): (&Topology, &Links),
        tape: &mut Tape<'_>,
    ) -> SimResult<()> {
        let mut devices = self.batches.iter_mut().flatten().filter(|kept| kept.can_rest);
        devices.try_for_each(|kept| kept.exchange((topology, links), tape))
    }

    /// Evaluates one batch and adds its contributions. Devices rest while their voltages are
    /// within `reach`, if there is one. Returns whether this was worth it; if not, nothing has
    /// been added.
    pub(crate) fn run(
        &mut self,
        (number, batch): (usize, &dyn DeviceBatch),
        (cx, reach): (&EvalContext<'_>, Option<f64>),
        links: &Links,
        out: &mut Stamps<'_>,
    ) -> bool {
        let Some(kept) = self.batches.get_mut(number).filter(|kept| !kept.is_empty()) else {
            return false;
        };
        let busy = &mut self.busy[number];
        let is_alone =
            *busy < FEWEST_FOR_THREADS || IS_ALONE.get() || rayon::current_num_threads() == 1;
        let reach = reach.filter(|_| kept[0].can_rest);
        if is_alone && reach.is_none() || batch.slow_devices() != kept.len() {
            return false;
        }
        if batch.at_once() > 1 {
            *busy = run_together(kept, batch, (cx, reach, links), !is_alone);
            for kept in kept.iter() {
                kept.replay(out);
            }
            return true;
        }
        let evaluate = |(index, kept): (usize, &mut Kept)| {
            kept.update((index, batch), cx, reach, links);
        };
        if !is_alone {
            kept.par_iter_mut().enumerate().with_min_len(AT_A_TIME).for_each(evaluate);
        }
        *busy = 0;
        for (index, kept) in kept.iter_mut().enumerate() {
            if is_alone {
                // The records together are larger than a cache, so each is added at once.
                evaluate((index, kept));
            }
            kept.replay(out);
            *busy += usize::from(matches!(kept.rest, Rest::No));
        }
        true
    }
}

/// Evaluates those of the devices that do not rest, several side by side. Returns how many.
fn run_together(
    kept: &mut [Kept],
    batch: &dyn DeviceBatch,
    (cx, reach, links): (&EvalContext<'_>, Option<f64>, &Links),
    has_threads: bool,
) -> usize {
    if has_threads {
        kept.par_iter_mut().with_min_len(FEWEST).for_each(|kept| kept.try_rest(cx, reach));
    } else {
        kept.iter_mut().for_each(|kept| kept.try_rest(cx, reach));
    }
    let awake = kept.iter_mut().enumerate();
    let mut awake: Vec<_> = awake.filter(|(_, kept)| matches!(kept.rest, Rest::No)).collect();
    let evaluate = |some: &mut [(usize, &mut Kept)]| {
        some.iter_mut().for_each(|(_, kept)| kept.record.begin());
        let records = some.iter_mut().map(|(index, kept)| (*index, &mut kept.record));
        batch.record_some(&mut records.collect::<Vec<_>>(), cx);
        for (_, kept) in some {
            let has_changed = kept.record.end();
            kept.finish(has_changed, cx, links);
        }
    };
    if has_threads {
        awake.par_chunks_mut(batch.at_once()).for_each(evaluate);
    } else {
        evaluate(&mut awake);
    }
    awake.len()
}

/// The most by which the voltages of a resting device may differ; see the head of this module.
pub(crate) fn reach(options: &Options) -> Option<f64> {
    let thermal_voltage = THERMAL_VOLTAGE_PER_KELVIN * options.temperature;
    options.bypass.then(|| thermal_voltage * (2.0 * SHARE * options.reltol).sqrt())
}

/// What belongs to each matrix slot and to each derivative of a charge.
#[derive(Debug)]
pub(crate) struct Links {
    entries: Vec<(Unknown, Unknown)>,
    charge_slopes: Vec<(usize, [Unknown; 2])>,
}

impl Links {
    pub(crate) fn new(topology: &Topology) -> Self {
        let Topology { entries, charge_slopes, .. } = topology;
        Self { entries: entries.clone(), charge_slopes: charge_slopes.clone() }
    }

    /// What a number in this place is the derivative of, if it is one, and of which unknown
    /// less which.
    fn slope(&self, place: Place) -> Option<(Place, [Unknown; 2])> {
        match place {
            Place::G(slot) => {
                let (row, column) = self.entries[slot.index()];
                Some((Place::F(row), [column, Unknown::GROUND]))
            }
            Place::C(slot) => {
                let (row, column) = self.entries[slot.index()];
                Some((Place::Q(row), [column, Unknown::GROUND]))
            }
            Place::Slope(slope) => {
                let (charge, by) = self.charge_slopes[slope as usize];
                Some((Place::Charge(charge as u32), by))
            }
            _ => None,
        }
    }
}

/// The last evaluation of a device.
#[derive(Clone, Debug, Default)]
struct Kept {
    record: Record,
    /// The unknowns that the device has derivatives by, with their values then.
    seen: Vec<(Unknown, f64)>,
    /// What each derivative in the record is of and by.
    slopes: Vec<Slope>,
    /// What the change of these unknowns since then adds, by row or charge.
    step: Vec<(Place, f64)>,
    rest: Rest,
    /// The conductance across junctions then, if the evaluation can be used again.
    gmin: Option<f64>,
    can_rest: bool,
}

/// Whether a device was left out.
#[derive(Clone, Copy, Debug, Default)]
enum Rest {
    #[default]
    No,
    /// Nothing has changed since its last evaluation.
    Still,
    /// [`Kept::step`] says what has.
    Moved,
}

/// A derivative among the terms of a [`Record`]. Large circuits hold a hundred for each
/// transistor.
#[derive(Clone, Copy, Debug)]
struct Slope {
    /// Position in the record.
    term: u16,
    /// Position of its function in [`Kept::step`].
    of: u16,
    /// It is by the first of these unknowns less the second, positions in [`Kept::seen`]. A
    /// derivative by one alone has ground as the second.
    by: [u16; 2],
}

impl Kept {
    /// Continues the last evaluation if the device is within `reach` of it, or makes a new one.
    fn update(
        &mut self,
        (index, batch): (usize, &dyn DeviceBatch),
        cx: &EvalContext<'_>,
        reach: Option<f64>,
        links: &Links,
    ) {
        self.try_rest(cx, reach);
        if matches!(self.rest, Rest::No) {
            let has_changed = self.record.take(|record| batch.record(index, cx, record));
            self.finish(has_changed, cx, links);
        }
    }

    /// Decides whether the device rests, and if so continues its last evaluation.
    fn try_rest(&mut self, cx: &EvalContext<'_>, reach: Option<f64>) {
        self.rest = Rest::No;
        if self.gmin == Some(cx.gmin)
            && let Some(reach) = reach
            && let Some(has_moved) = self.is_near(cx, reach)
        {
            self.rest = if has_moved { Rest::Moved } else { Rest::Still };
            if has_moved {
                self.go_on(cx);
            }
        }
    }

    /// Adds what the device says.
    fn replay(&self, out: &mut Stamps<'_>) {
        self.record.replay(out);
        if matches!(self.rest, Rest::Moved) {
            add(&self.step, out);
        }
    }

    /// Notes what a new evaluation belongs to. `has_changed` tells whether it has terms in other
    /// places than the one before.
    fn finish(&mut self, has_changed: bool, cx: &EvalContext<'_>, links: &Links) {
        if !self.can_rest {
            return;
        }
        if self.record.terms().len() as u64 > MOST_TERMS {
            self.gmin = None;
            return;
        }
        if has_changed {
            self.find_slopes(links);
        }
        for (unknown, value) in &mut self.seen {
            *value = cx.at(*unknown);
        }
        let is_usual = !(cx.first_iteration
            || cx.from_initial_conditions
            || cx.small_signal
            || cx.at_rest
            || self.record.limited());
        self.gmin = is_usual.then_some(cx.gmin);
    }

    /// Whether no difference between two of the unknowns has changed by more than `reach`.
    /// Ground is among them. If so, says whether any has changed at all.
    fn is_near(&self, cx: &EvalContext<'_>, reach: f64) -> Option<bool> {
        let changes = self.seen.iter().map(|&(unknown, before)| cx.at(unknown) - before);
        let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
        for change in changes {
            (least, most) = (least.min(change), most.max(change));
        }
        (most - least <= reach).then_some(least != 0.0 || most != 0.0)
    }

    fn exchange(
        &mut self,
        (topology, links): (&Topology, &Links),
        tape: &mut Tape<'_>,
    ) -> SimResult<()> {
        let mut is_there = self.gmin.is_some();
        tape.flag(&mut is_there)?;
        if !is_there {
            self.gmin = None;
            return Ok(());
        }
        let mut gmin = self.gmin.unwrap_or_default();
        tape.number(&mut gmin)?;
        self.gmin = Some(gmin);
        let mut terms = self.record.terms().to_vec();
        let mut count = terms.len() as u64;
        tape.count(&mut count, MOST_TERMS)?;
        terms.resize(count as usize, (Place::F(Unknown::GROUND), 0.0));
        for (place, value) in &mut terms {
            exchange_place(place, topology, tape)?;
            tape.number(value)?;
        }
        if tape.reads() {
            self.record = Record::from_terms(terms);
            self.find_slopes(links);
        }
        self.seen.iter_mut().try_for_each(|(_, value)| tape.number(value))
    }

    /// Finds the derivatives in a record whose places are new.
    fn find_slopes(&mut self, links: &Links) {
        let slopes = |terms: &[(Place, f64)]| -> Vec<(u16, Place, [Unknown; 2])> {
            let slope = |(term, &(place, _)): (usize, &(Place, f64))| {
                let (of, by) = links.slope(place)?;
                Some((term as u16, of, by))
            };
            terms.iter().enumerate().filter_map(slope).collect()
        };
        let slopes = slopes(self.record.terms());
        let mut unknowns: Vec<Unknown> = slopes.iter().flat_map(|(.., by)| *by).collect();
        unknowns.sort_unstable();
        unknowns.dedup();
        let position =
            |unknown: Unknown| unknowns.binary_search(&unknown).unwrap_or_default() as u16;
        self.step.clear();
        self.slopes = Vec::with_capacity(slopes.len());
        for (term, of, by) in slopes {
            let known = self.step.iter().position(|(place, _)| *place == of);
            let at = known.unwrap_or(self.step.len());
            if known.is_none() {
                self.step.push((of, 0.0));
            }
            self.slopes.push(Slope { term, of: at as u16, by: by.map(position) });
        }
        self.step.shrink_to_fit();
        self.seen = unknowns.into_iter().map(|unknown| (unknown, 0.0)).collect();
    }

    /// Finds what the derivatives make of the change of the unknowns.
    fn go_on(&mut self, cx: &EvalContext<'_>) {
        let Self { record, seen, step, slopes, .. } = self;
        step.iter_mut().for_each(|(_, sum)| *sum = 0.0);
        let change = |position: u16| {
            let (unknown, before) = seen[position as usize];
            cx.at(unknown) - before
        };
        for slope in slopes {
            let by = change(slope.by[0]) - change(slope.by[1]);
            step[slope.of as usize].1 += record.terms()[slope.term as usize].1 * by;
        }
    }
}

/// Exchanges a place as its kind and its position in the array.
fn exchange_place(place: &mut Place, topology: &Topology, tape: &mut Tape<'_>) -> SimResult<()> {
    let (kind, position) = match *place {
        Place::F(row) => (0, row.0),
        Place::Q(row) => (1, row.0),
        Place::G(slot) => (2, slot.0),
        Place::C(slot) => (3, slot.0),
        Place::Charge(charge) => (4, charge),
        Place::Slope(slope) => (5, slope),
        Place::State(slot) => (6, slot.0),
    };
    let mut word = kind << 32 | u64::from(position);
    tape.count(&mut word, u64::MAX)?;
    let position = word as u32;
    let (length, found) = match word >> 32 {
        0 => (topology.unknowns.len(), Place::F(Unknown(position))),
        1 => (topology.unknowns.len(), Place::Q(Unknown(position))),
        2 => (topology.entries.len(), Place::G(MatrixSlot(position))),
        3 => (topology.entries.len(), Place::C(MatrixSlot(position))),
        4 => (topology.charges, Place::Charge(position)),
        5 => (topology.charge_slopes.len(), Place::Slope(position)),
        6 => (topology.states, Place::State(StateSlot(position))),
        _ => (0, *place),
    };
    if position as usize >= length {
        return Err(damaged("a device has no such place"));
    }
    *place = found;
    Ok(())
}

/// Adds the steps that [`Kept::go_on`] has found.
fn add(step: &[(Place, f64)], out: &mut Stamps<'_>) {
    for &(place, value) in step {
        match place {
            Place::F(row) => out.f[row.index()] += value,
            Place::Q(row) => out.q[row.index()] += value,
            Place::Charge(charge) => out.charges[charge as usize] += value,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The current of a junction, continued along its slope, is off by a hundredth of `reltol`.
    #[test]
    fn the_reach_keeps_its_promise_at_any_temperature() {
        for (celsius, reltol) in [(-55.0, 1e-3), (27.0, 1e-3), (150.0, 1e-3), (-55.0, 1e-5)] {
            let options = Options { temperature: celsius + 273.15, reltol, ..Options::default() };
            let change = reach(&options).unwrap() / (8.617_333e-5 * options.temperature);
            let share = (change.exp() - 1.0 - change) / reltol;
            assert!((share - 0.01).abs() < 1e-4, "{celsius} {reltol}: {share}");
        }
        assert_eq!(reach(&Options { bypass: false, ..Options::default() }), None);
    }
}
