//! What the devices of a batch remember during one analysis.
//!
//! The slots of a device stand still while a point is calculated. At a point that stands,
//! the same graph as for the equations is calculated again with the flags of the events
//! that happen there. The numbers for the next point follow from that.

use std::sync::Arc;

use ohmic_device::{EvalContext, Recall, Remark, RemarkKind};

use super::Variant;
use super::batch::{ModelBatch, remarks};
use super::edges::Edges;
use super::lanes::Purpose;
use super::memory::MemoryPlan;
use super::past::Past;
use super::watch::Watch;
use crate::trace::{MOST_TURN, TURN, WATCHED, WatchKind};

/// Events that may follow each other in no time. More are a mistake of the model.
const MOST_IN_A_RUSH: u32 = 100_000;
/// What counts as no time, in units of the time between corners that count as one. An
/// event that causes itself by way of the solution takes about 1.5e4 of them.
const RUSH: f64 = 1e5;
/// Most changes that may wait in the `transition` functions of all devices, and most
/// points in their `absdelay` functions.
const MOST_WAITING: usize = 1_000_000;
const MOST_POINTS: usize = 4_000_000;

/// See the [module](self).
#[derive(Clone, Debug)]
pub(super) struct Recorder {
    batch: ModelBatch,
    devices: Vec<Device>,
    /// The last point.
    time: f64,
    /// A value has jumped at the last point, which shows at the next one. The line between
    /// them is so steep that it has a corner at both ends.
    has_jumped: bool,
    remarks: Vec<Remark>,
}

/// The memory of one device.
#[derive(Clone, Debug)]
struct Device {
    variant: Arc<Variant>,
    /// Where its slots are among all drives.
    first: usize,
    /// So many of its first slots belong to the digital half, and are not in use here.
    outside: usize,
    slots: Vec<f64>,
    watches: Vec<Watch>,
    /// Which events have happened at the present point.
    fired: Vec<bool>,
    edges: Vec<Edges>,
    pasts: Vec<Past>,
    /// The delay of each of these at the last point.
    delays: Vec<f64>,
    /// How many events have come one right after the other.
    rush: u32,
    last_event: f64,
}

/// The results of a program for each device. Those of a device without a memory are empty.
type Results = Vec<Vec<f64>>;

impl Recorder {
    /// Begins an analysis, if there is anything to remember.
    pub(super) fn new(batch: &ModelBatch) -> Option<Self> {
        if batch.groups.iter().all(|group| group.variant.memory.is_none()) {
            return None;
        }
        let devices = batch.instances.iter().enumerate();
        let devices = devices.filter_map(|(index, instance)| {
            let group = batch.groups.iter().find(|group| group.find(index).is_some())?;
            let mut slots = Vec::new();
            let watches = group.variant.memory.as_ref().map_or(0, |plan| plan.watches.len());
            if let Some(plan) = &group.variant.memory {
                slots.resize(plan.slots, 0.0);
                for kept in &plan.kept {
                    slots[kept.slot] = group.number(index, kept.initial)?;
                }
                if let Some(first) = plan.first {
                    slots[first] = 1.0;
                }
            }
            Some(Device {
                variant: Arc::clone(&group.variant),
                first: instance.memory,
                outside: group.variant.memory.as_ref().map_or(0, |plan| plan.outside),
                slots,
                watches: vec![Watch::default(); watches],
                fired: vec![false; watches],
                edges: Vec::new(),
                pasts: Vec::new(),
                delays: Vec::new(),
                rush: 0,
                last_event: f64::NEG_INFINITY,
            })
        });
        let devices = devices.collect();
        let batch = batch.clone();
        Some(Self { batch, devices, time: 0.0, has_jumped: false, remarks: Vec::new() })
    }

    /// Everything that the simulator looks at, for these drives.
    fn look(&self, cx: &EvalContext<'_>) -> Results {
        let mut results = vec![Vec::new(); self.devices.len()];
        for group in &self.batch.groups {
            let Some(plan) = &group.variant.memory else { continue };
            let devices = (&self.batch.instances[..], &group.members[..]);
            group.run(&plan.program, devices, (cx, Purpose::default()), &mut |index, found| {
                results[index] = found.to_vec();
            });
        }
        results
    }

    /// The devices that remember, with their plans and results.
    fn each<'a>(
        &'a self,
        results: &'a Results,
    ) -> impl Iterator<Item = (&'a Device, &'a MemoryPlan, &'a [f64])> {
        let devices = self.devices.iter().zip(results);
        devices.filter_map(|(device, results)| {
            Some((device, device.variant.memory.as_deref()?, &results[..]))
        })
    }

    /// Calculates a point with the events that happen there, which may cause others. Each
    /// can happen once. `results` are those without any. `is_due` finds the events; it gets
    /// the index of a watch and its values.
    fn react(
        &self,
        cx: &EvalContext<'_>,
        drives: &mut [f64],
        mut results: Results,
        is_due: impl Fn(&Device, &MemoryPlan, usize, &[f64; WATCHED]) -> bool,
    ) -> (Results, bool) {
        let mut happens = false;
        loop {
            let mut has_more = false;
            for (device, plan, results) in self.each(&results) {
                for (index, watch) in plan.watches.iter().enumerate() {
                    let flag = &mut drives[device.first + watch.slot];
                    if *flag == 0.0 && is_due(device, plan, index, &watched(plan, index, results)) {
                        *flag = 1.0;
                        has_more = true;
                    }
                }
            }
            if !has_more {
                return (results, happens);
            }
            happens = true;
            results = self.look(&EvalContext { drives, ..*cx });
        }
    }

    /// Lets the devices do what they do at the events of a point.
    fn speak(&mut self, cx: &EvalContext<'_>) {
        let mut found = std::mem::take(&mut self.remarks);
        for group in &self.batch.groups {
            let Some(plan) = &group.variant.memory else { continue };
            let instances = &self.batch.instances;
            let context = (cx, Purpose::default());
            let devices = (&instances[..], &group.members[..]);
            group.run(&plan.reactions, devices, context, &mut |index, results| {
                remarks(&plan.occasions, &instances[index], results, &mut found);
            });
        }
        self.remarks = found;
    }

    /// Replaces what is kept, and ends the events. Returns whether a number has changed,
    /// and whether the equations jump with one.
    fn commit(&mut self, results: &Results, drives: &mut [f64], time: f64) -> [bool; 2] {
        self.time = time;
        let [mut has_changed, mut jumps] = [false; 2];
        for (device, results) in self.devices.iter_mut().zip(results) {
            let Some(plan) = device.variant.memory.as_deref() else { continue };
            for kept in &plan.kept {
                let is_new = device.slots[kept.slot] != results[kept.next];
                has_changed |= is_new;
                jumps |= is_new && kept.is_direct;
                device.slots[kept.slot] = results[kept.next];
            }
            let flags = plan.watches.iter().map(|watch| watch.slot);
            for slot in flags.chain(plan.first) {
                device.slots[slot] = 0.0;
            }
            if let Some(before) = plan.before {
                device.slots[before] = time;
            }
            device.publish(drives);
        }
        [has_changed, jumps]
    }

    fn complain(&mut self, index: usize, message: &str) {
        let instance = self.batch.instances[index].name.clone();
        let kind = RemarkKind::Error(message.to_owned());
        self.remarks.push(Remark { instance, kind });
    }

    /// Does what happens at a point in time, and replaces what is kept. What an event sets
    /// may cause others at the same point, but each happens once. Returns the results after
    /// all that, whether there were events, and whether the equations jump at one.
    fn act(
        &mut self,
        cx: &EvalContext<'_>,
        drives: &mut [f64],
        mut results: Results,
        spacing: f64,
    ) -> (Results, bool, bool) {
        let (mut happens, mut jumps) = (false, false);
        loop {
            let (found, more) = self.react(cx, drives, results, |device, plan, index, values| {
                let planned = &plan.watches[index];
                let side = device.slots[planned.slot + 1];
                let at = (cx.time, spacing);
                !device.fired[index] && device.watches[index].is_due(planned.kind, side, values, at)
            });
            if happens && !more {
                break (found, happens, jumps);
            }
            if more {
                self.speak(&EvalContext { drives, ..*cx });
                self.devices.iter_mut().for_each(|device| device.note_fired(drives));
            }
            let [has_changed, has_jumped] = self.commit(&found, drives, cx.time);
            self.write(cx.time, drives);
            happens |= more;
            jumps |= more && has_jumped;
            results =
                if more || has_changed { self.look(&EvalContext { drives, ..*cx }) } else { found };
            if !more {
                break (results, happens, jumps);
            }
        }
    }

    /// Lets events and edges follow a point. Returns the results after that, whether
    /// something began, and whether the equations jump.
    fn follow(
        &mut self,
        cx: &EvalContext<'_>,
        drives: &mut [f64],
        solved: Results,
        spacing: f64,
    ) -> (Results, bool, bool) {
        let (later, mut turns, mut jumps) = self.act(cx, drives, solved, spacing);
        for (device, results) in self.devices.iter_mut().zip(&later) {
            device.end_events(cx.time, spacing);
            let Some(plan) = device.variant.memory.as_deref() else { continue };
            for (planned, edges) in plan.edges.iter().zip(&mut device.edges) {
                let first = planned.values.start;
                let input = std::array::from_fn(|at| results[first + at]);
                if edges.accept(cx.time, input) {
                    turns = true;
                    jumps |= edges.is_jump(spacing);
                }
            }
        }
        (later, turns, jumps)
    }

    /// Reports devices that never come to an end, or remember too much.
    fn check_bounds(&mut self) {
        let rushing = self.devices.iter().position(|device| device.rush > MOST_IN_A_RUSH);
        if let Some(index) = rushing {
            let message = "its events follow each other with almost no time in between; if that \
                           is right, give `.tran` a shorter step";
            self.complain(index, message);
        }
        let waiting = |device: &Device| device.edges.iter().map(Edges::waiting).sum();
        if let Some(index) = self.fullest(waiting, MOST_WAITING) {
            let message = "too many changes wait in a `transition`, which is for signals that \
                           change in steps; `slew` and `absdelay` are for others";
            self.complain(index, message);
        }
        let points = |device: &Device| device.pasts.iter().map(Past::points).sum();
        if let Some(index) = self.fullest(points, MOST_POINTS) {
            self.complain(index, "an `absdelay` has too many time steps to remember");
        }
    }

    /// The device that holds most, if all devices together hold more than `limit`.
    fn fullest(&self, count: impl Fn(&Device) -> usize, limit: usize) -> Option<usize> {
        if self.devices.iter().map(&count).sum::<usize>() <= limit {
            return None;
        }
        (0..self.devices.len()).max_by_key(|index| count(&self.devices[*index]))
    }
}

/// The values of a watch among the results.
fn watched(plan: &MemoryPlan, index: usize, results: &[f64]) -> [f64; WATCHED] {
    let first = plan.watches[index].values.start;
    std::array::from_fn(|at| results[first + at])
}

/// An earlier end for a step in which something may have gone round and come back. `rates` are in
/// turns per second at its end.
fn turn_end(rates: &[f64], [last, time]: [f64; 2]) -> Option<f64> {
    let fastest = rates.iter().copied().fold(0.0, f64::max);
    (fastest * (time - last) > MOST_TURN).then_some(last + TURN / fastest)
}

impl Device {
    /// Notes the values of the watches at a point that stands.
    fn note_sides(&mut self, results: &[f64], at: (f64, f64), turns: bool) {
        let Some(plan) = self.variant.memory.as_deref() else { return };
        for (index, planned) in plan.watches.iter().enumerate() {
            let values = watched(plan, index, results);
            let side = &mut self.slots[planned.slot + 1];
            *side = self.watches[index].accept(planned.kind, *side, &values, at, turns);
        }
    }

    /// Fixes the delays that stay as they are at the first point.
    fn hold_delays(&mut self, results: &[f64]) {
        let Some(plan) = self.variant.memory.as_deref() else { return };
        for past in plan.pasts.iter().filter(|past| past.is_held) {
            self.slots[past.slot + 3] = results[past.delay];
        }
    }

    /// Notes the values of the watches after an operating point, which was solved with
    /// the drives in `cx`. Returns whether it has to be solved again: because an event
    /// happened in it, or because another one happens now.
    fn rest(&mut self, results: &[f64], cx: &EvalContext<'_>) -> bool {
        let Some(plan) = self.variant.memory.as_deref() else { return false };
        let mut goes_on = false;
        for (index, planned) in plan.watches.iter().enumerate() {
            let watch = &mut self.watches[index];
            let values = watched(plan, index, results);
            let side = &mut self.slots[planned.slot + 1];
            let has_happened = cx.drives[self.first + planned.slot] != 0.0;
            watch.is_awaited = !has_happened;
            let is_next = !has_happened
                && matches!(planned.kind, WatchKind::Above | WatchKind::Change | WatchKind::Moved)
                && watch.is_due_at_rest(planned.kind, *side, &values, cx.transient);
            goes_on |= has_happened || is_next;
            // No timer is due at an operating point again.
            let new = watch.accept(planned.kind, *side, &values, (0.0, 0.0), true);
            *side = if is_next { *side } else { new };
        }
        goes_on
    }

    /// Notes delays and the values that they delay. `now` has the values as the devices
    /// solved them, and `later` those after the events.
    fn note_pasts(&mut self, [now, later]: [&[f64]; 2], time: f64, turns: bool) {
        let Some(plan) = self.variant.memory.as_deref() else { return };
        for (index, planned) in plan.pasts.iter().enumerate() {
            let held = self.slots[planned.slot + 3];
            let delay = if planned.is_held { held } else { later[planned.delay] };
            let oldest = time - planned.reach(delay, later);
            self.pasts[index].accept(time, now[planned.input], turns, oldest);
            self.slots[planned.slot + 2] = now[planned.input];
            self.delays[index] = delay;
        }
    }

    /// Notes the events whose flags are set.
    fn note_fired(&mut self, drives: &[f64]) {
        let Some(plan) = self.variant.memory.as_deref() else { return };
        for (fired, planned) in self.fired.iter_mut().zip(&plan.watches) {
            *fired |= drives[self.first + planned.slot] != 0.0;
        }
    }

    /// Counts events that follow each other in no time, and gets ready for the next ones.
    fn end_events(&mut self, time: f64, spacing: f64) {
        if !self.fired.contains(&true) {
            return;
        }
        self.fired.fill(false);
        self.rush = if time - self.last_event <= RUSH * spacing { self.rush + 1 } else { 0 };
        self.last_event = time;
    }

    /// Shows what the device keeps, but for the slots that the digital half sets.
    fn publish(&self, drives: &mut [f64]) {
        let drives = &mut drives[self.first..self.first + self.slots.len()];
        drives[self.outside..].copy_from_slice(&self.slots[self.outside..]);
    }

    /// The numbers that depend on time, as slots.
    fn write(&self, time: f64, drives: &mut [f64]) {
        self.publish(drives);
        let drives = &mut drives[self.first..self.first + self.slots.len()];
        let Some(plan) = self.variant.memory.as_deref() else { return };
        for (planned, edges) in plan.edges.iter().zip(&self.edges) {
            drives[planned.slot] = edges.level(time);
        }
        for (index, (planned, past)) in plan.pasts.iter().zip(&self.pasts).enumerate() {
            let delay = self.delays[index];
            let [value, slope] = past.value(time - delay);
            let slope = if planned.is_held || planned.is_fixed { 0.0 } else { slope };
            drives[planned.slot] = value + slope * delay;
            drives[planned.slot + 1] = -slope;
        }
    }

    /// Whether the numbers of a delay are wrong because the delay has changed too much.
    fn delay_end(&self, plan: &MemoryPlan, results: &[f64], time: f64) -> Option<f64> {
        let last = self.pasts.first()?.last_time();
        let mut end: Option<f64> = None;
        for (index, (planned, past)) in plan.pasts.iter().zip(&self.pasts).enumerate() {
            let delay = self.delays[index];
            let is_short = delay < time - last;
            let mut wish = past.inspect(time, results[planned.input], is_short);
            if !(planned.is_held || planned.is_fixed) && !is_short {
                let present = results[planned.delay];
                let [value, slope] = past.value(time - delay);
                let guess = value - slope * (present - delay);
                if past.is_far(guess, past.value(time - present)[0]) {
                    wish = Some(f64::midpoint(last, time));
                }
            }
            end = match (end, wish) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        end
    }
}

impl Recall for Recorder {
    fn name(&self) -> &str {
        let mut names = self.batch.instances.iter().zip(&self.devices);
        let remembers = |device: &Device| device.variant.memory.is_some();
        names.find(|(_, device)| remembers(device)).map_or("", |(instance, _)| &instance.name)
    }

    fn is_delay(&self) -> bool {
        let mut plans = self.devices.iter().filter_map(|device| device.variant.memory.as_ref());
        plans.all(|plan| plan.is_delay())
    }

    fn keeps_values(&self) -> bool {
        let mut plans = self.devices.iter().filter_map(|device| device.variant.memory.as_ref());
        plans.any(|plan| plan.keeps_variables)
    }

    fn settle(&mut self, cx: &EvalContext<'_>) -> bool {
        let mut drives = cx.drives.to_vec();
        self.write(cx.time, &mut drives);
        let results = self.look(&EvalContext { drives: &drives, ..*cx });
        let (_, happens) = self.react(cx, &mut drives, results, |device, plan, index, values| {
            let planned = &plan.watches[index];
            let side = device.slots[planned.slot + 1];
            device.watches[index].is_due_at_rest(planned.kind, side, values, cx.transient)
        });
        for device in &mut self.devices {
            let end = device.first + device.slots.len();
            device.slots.copy_from_slice(&drives[device.first..end]);
        }
        happens
    }

    fn conclude(&mut self, cx: &EvalContext<'_>) -> bool {
        let results = self.look(cx);
        self.speak(cx);
        for (device, results) in self.devices.iter_mut().zip(&results) {
            device.hold_delays(results);
        }
        let mut drives = cx.drives.to_vec();
        self.commit(&results, &mut drives, 0.0);
        let results = self.look(&EvalContext { drives: &drives, ..*cx });
        let mut goes_on = false;
        for (device, results) in self.devices.iter_mut().zip(&results) {
            goes_on |= device.rest(results, cx);
        }
        goes_on
    }

    fn begin(&mut self, cx: &EvalContext<'_>) {
        let results = self.look(cx);
        let options = &self.batch.options;
        let tolerances = [options.reltol, options.vntol];
        for (device, results) in self.devices.iter_mut().zip(&results) {
            device.note_sides(results, (0.0, 0.0), true);
            let Some(plan) = device.variant.memory.as_deref() else { continue };
            let level = |edge: &super::memory::EdgePlan| Edges::new(results[edge.values.start]);
            device.edges = plan.edges.iter().map(level).collect();
            for planned in &plan.pasts {
                let value = results[planned.input];
                device.pasts.push(Past::new(value, tolerances));
                let held = device.slots[planned.slot + 3];
                device.delays.push(if planned.is_held { held } else { results[planned.delay] });
                device.slots[planned.slot + 2] = value;
            }
        }
    }

    fn next_corner(&self, after: f64) -> f64 {
        let mut next = f64::INFINITY;
        for device in &self.devices {
            let Some(plan) = device.variant.memory.as_deref() else { continue };
            for (planned, watch) in plan.watches.iter().zip(&device.watches) {
                next = next.min(watch.next_corner(planned.kind, after));
            }
            next = device.edges.iter().fold(next, |next, edges| next.min(edges.next_corner(after)));
            for (past, delay) in device.pasts.iter().zip(&device.delays) {
                next = next.min(past.next_corner(after, *delay));
            }
        }
        next
    }

    fn write(&self, time: f64, drives: &mut [f64]) {
        self.devices.iter().for_each(|device| device.write(time, drives));
    }

    fn inspect(&self, cx: &EvalContext<'_>, spacing: f64) -> Option<f64> {
        let results = self.look(cx);
        let mut ends = Vec::new();
        for (device, plan, results) in self.each(&results) {
            for (index, watch) in device.watches.iter().enumerate() {
                let planned = &plan.watches[index];
                let values = watched(plan, index, results);
                let side = device.slots[planned.slot + 1];
                ends.extend(watch.inspect(planned.kind, side, &values, (cx.time, spacing)));
            }
            ends.extend(device.delay_end(plan, results, cx.time));
            ends.extend(turn_end(&results[plan.turning.clone()], [self.time, cx.time]));
        }
        ends.into_iter().reduce(f64::min)
    }

    fn accept(&mut self, cx: &EvalContext<'_>, corner: bool, spacing: f64) -> bool {
        let mut drives = cx.drives.to_vec();
        let solved = self.look(cx);
        let (later, mut turns, jumps) = self.follow(cx, &mut drives, solved.clone(), spacing);
        turns |= std::mem::replace(&mut self.has_jumped, jumps);
        let is_corner = corner || turns;
        for ((device, solved), later) in self.devices.iter_mut().zip(&solved).zip(&later) {
            device.note_sides(later, (cx.time, spacing), is_corner);
            device.note_pasts([solved, later], cx.time, is_corner);
        }
        self.check_bounds();
        turns
    }

    fn hear(&mut self, cx: &EvalContext<'_>, spacing: f64) {
        let mut drives = cx.drives.to_vec();
        let results = self.look(cx);
        let (later, ..) = self.follow(cx, &mut drives, results, spacing);
        for (device, later) in self.devices.iter_mut().zip(&later) {
            device.note_sides(later, (cx.time, spacing), true);
        }
        // Equations may read the new numbers directly.
        self.has_jumped = true;
        self.check_bounds();
    }

    fn resume(&mut self, drives: &[f64]) {
        for device in &mut self.devices {
            let end = device.first + device.slots.len();
            device.slots.copy_from_slice(&drives[device.first..end]);
            // The digital half begins anew, and has to hear what is so at this point.
            let counting = device.variant.memory.iter().flat_map(|plan| &plan.counting);
            counting.for_each(|slot| device.slots[*slot] = 0.0);
        }
    }

    fn take_remarks(&mut self) -> Vec<Remark> {
        std::mem::take(&mut self.remarks)
    }
}
