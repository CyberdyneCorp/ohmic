//! The digital part of a mixed circuit as the engine sees it.

use std::collections::{HashMap, HashSet};

use ohmic_base::{CancelToken, DriveSlot, Unknown};
use ohmic_device::{EventSide, LevelChange, Opening, Remark, RemarkKind, Restless};

use crate::bridge::{Adc, Dac, Ramp};
use crate::clock::Clock;
use crate::converter::Converter;
use crate::kernel::{Kernel, SIMULTANEOUS, later};
use crate::model::{Post, When};
use crate::params::SHORTEST;
use crate::reals::Reals;

/// How a digital node shows in the analog equations.
#[derive(Clone, Debug)]
pub(crate) struct Shown {
    pub(crate) unknown: Unknown,
    pub(crate) slot: DriveSlot,
}

/// All digital devices and bridges.
#[derive(Clone, Debug, Default)]
pub(crate) struct Digital {
    pub(crate) kernel: Kernel,
    /// The digital nodes, in the order of the kernel.
    pub(crate) nodes: Vec<Shown>,
    /// The kernel has more nodes after these, which no result shows. For each of
    /// them, the one that a message names in its place.
    pub(crate) hidden: Vec<usize>,
    pub(crate) adcs: Vec<Adc>,
    pub(crate) clocks: Vec<Clock>,
    pub(crate) dacs: Vec<Dac>,
    pub(crate) converters: Vec<Converter>,
    /// The nodes with real numbers.
    pub(crate) reals: Reals,
    /// Values by drive slot.
    pub(crate) drives: Vec<f64>,
    /// The last accepted time.
    pub(crate) time: f64,
    /// Times closer than this to the end of a step belong to it.
    pub(crate) spacing: f64,
    /// Ramps as they were at that time, if they have changed since.
    pub(crate) undo: Vec<(usize, Ramp)>,
    /// Changes of level since that time.
    pub(crate) changes: Vec<LevelChange>,
    /// Which nodes nothing drives, and what has changed about it since that time.
    pub(crate) open: Vec<bool>,
    /// Nodes that have been shown anew since that time.
    pub(crate) moved: Vec<usize>,
    pub(crate) openings: Vec<Opening>,
    /// Messages about limits that signals did not keep in the last step.
    pub(crate) violations: Vec<String>,
    /// How many of them there were in this analysis.
    pub(crate) reported: usize,
    /// Nodes that had no number since the last accepted time, and those with a message about it.
    pub(crate) missing: Vec<usize>,
    pub(crate) reported_missing: HashSet<usize>,
    /// The module that gives a node its number, and the name of the node.
    pub(crate) labels: HashMap<usize, (String, String)>,
}

impl Digital {
    /// Handles everything that happens at the next time with events, if that is
    /// not later than `limit`. Returns it, and whether a real node disturbs an
    /// analog output.
    fn step(&mut self, limit: f64) -> Option<(f64, bool)> {
        if self.reals.is_empty() {
            return self.kernel.step(limit).map(|time| (time, false));
        }
        let times = [self.kernel.next_time(), self.reals.next_time()];
        let time = times.into_iter().flatten().reduce(f64::min).filter(|time| *time <= limit)?;
        let last = time + SIMULTANEOUS * time;
        self.reals.apply(last);
        self.kernel.hear_numbers(time, &self.reals.changed, self.reals.values());
        if self.kernel.step(last).is_none() {
            self.kernel.clear_changed();
        }
        self.pass_numbers(time);
        Some((time, self.reals.run(time, &self.kernel)))
    }

    /// Lets what the modules gave at `time` arrive a shortest delay later.
    fn pass_numbers(&mut self, time: f64) {
        for (device, value) in self.kernel.take_given() {
            self.reals.give(device, later(time, SHORTEST), value);
        }
    }

    /// Brings the levels and the numbers to rest together. Without modules that read numbers one
    /// round is enough.
    fn settle_all(&mut self) -> Result<(), Restless> {
        let mut restless = None;
        for _ in 0..MOST_ROUNDS {
            self.kernel.settle().map_err(|node| self.restless(node))?;
            for (device, value) in self.kernel.take_given() {
                self.reals.give_at_rest(device, value);
            }
            self.reals.rest(&self.kernel);
            restless = self.kernel.note_numbers(self.reals.values());
            if restless.is_none() {
                return Ok(());
            }
        }
        restless.map_or(Ok(()), |node| Err(Restless(self.reals.nodes[node].unknown)))
    }

    /// Notes nodes that have something else than a number.
    fn note_missing(&mut self, nodes: impl Iterator<Item = usize>) {
        self.missing.extend(nodes.filter(|node| self.reals.values()[*node].is_nan()));
    }

    fn note_missing_changes(&mut self) {
        let changed = std::mem::take(&mut self.reals.changed);
        self.note_missing(changed.iter().copied());
        self.reals.changed = changed;
    }

    /// Says where a number was missing.
    fn missing_remarks(&mut self) -> Vec<Remark> {
        let mut remarks = Vec::new();
        for node in std::mem::take(&mut self.missing) {
            if !self.reported_missing.insert(node) {
                continue;
            }
            let (instance, name) = self.labels.get(&node).cloned().unwrap_or_default();
            let what = "is `wrealZState`, `wrealXState` or no number";
            let kind = if self.reals.is_bridged(node) {
                RemarkKind::Error(format!("the value for `{name}` {what}, so it is no voltage"))
            } else {
                RemarkKind::Warning(format!(
                    "the value of `{name}` {what} at times, and results show 0 then"
                ))
            };
            remarks.push(Remark { instance, kind });
        }
        remarks
    }

    /// Follows the nodes that changed at `time`. Returns whether that disturbs
    /// an analog output or begins a sample. `end` limits the time shown in results.
    fn follow(&mut self, time: f64, end: f64) -> bool {
        let shown = self.nodes.len();
        for &node in self.kernel.changed().iter().filter(|node| **node < shown) {
            self.moved.push(node);
            let state = self.kernel.state(node);
            let is_open = state.strength.rank() == 0;
            if std::mem::replace(&mut self.open[node], is_open) != is_open {
                let node = self.nodes[node].unknown;
                self.openings.push(Opening { time: time.min(end), node, is_open });
            }
            let level = state.level.value();
            let drive = &mut self.drives[self.nodes[node].slot.index()];
            if *drive != level {
                *drive = level;
                let node = self.nodes[node].unknown;
                self.changes.push(LevelChange { time: time.min(end), node, level });
            }
        }
        for &index in &self.reals.changed {
            let (node, level) = (&self.reals.nodes[index], self.reals.shown(index));
            self.drives[node.slot.index()] = level;
            let time = time.min(end);
            self.changes.push(LevelChange { time, node: node.unknown, level });
        }
        self.note_missing_changes();
        let mut disturbed = false;
        for (index, dac) in self.dacs.iter_mut().enumerate() {
            // Drivers that change below its own one do not change the node.
            let is_affected = dac.own.is_some()
                || dac.inputs.iter().any(|(node, _)| self.kernel.changed().contains(node));
            let (old, own) = (dac.ramp, dac.own);
            if is_affected && dac.follow(time, |node| self.kernel.heard(node, own)) {
                self.undo.push((index, old));
                disturbed = true;
            }
        }
        for adc in &self.adcs {
            if adc.gate.is_some_and(|(node, _)| self.kernel.changed().contains(&node)) {
                let state = adc.gated(adc.state(adc.held.level), &self.kernel);
                let when = When::At(later(time, SHORTEST));
                self.kernel.post(adc.driver, time, &Post { output: 0, state, when });
            }
        }
        let is_start = time <= self.time + self.spacing;
        for converter in &mut self.converters {
            if self.kernel.changed().contains(&converter.convert)
                && converter.follow(time, &self.kernel, is_start)
            {
                disturbed = true;
                if is_start {
                    converter.finish(time, self.spacing, &mut self.kernel);
                }
            }
        }
        disturbed
    }

    /// The first end of a ramp or a sample after `time`.
    fn next_ramp_end(&self, time: f64) -> f64 {
        let samples = self.converters.iter().map(|converter| converter.next_end(time));
        let ends = self.dacs.iter().map(|dac| dac.ramp.end()).chain(samples);
        ends.filter(|&end| end > time).fold(self.reals.next_ramp_end(time), f64::min)
    }

    /// The error about a node that does not come to rest.
    fn restless(&self, node: usize) -> Restless {
        let node = node.checked_sub(self.nodes.len()).map_or(node, |hidden| self.hidden[hidden]);
        Restless(self.nodes[node].unknown)
    }

    fn show_levels(&mut self) {
        self.open = vec![false; self.nodes.len()];
        self.moved = (0..self.nodes.len()).collect();
        self.show_moved();
    }

    /// Shows the nodes again that a rejected step has changed.
    fn show_moved(&mut self) {
        for index in self.moved.drain(..) {
            let state = self.kernel.state(index);
            self.open[index] = state.strength.rank() == 0;
            self.drives[self.nodes[index].slot.index()] = state.level.value();
        }
        self.reals.show(&mut self.drives);
    }
}

/// Times with events that one step may pass. What they change is kept until the
/// step is accepted, and the engine can only be cancelled between steps.
const MOST_TIMES: usize = 10_000;
/// Numbers that modules pass on at an operating point, one after the other. A loop that
/// approaches its value needs some of them.
const MOST_ROUNDS: usize = 1000;
/// How often the analog part may have to be solved again at an operating point when modules read
/// its voltages.
const PATIENCE: usize = 300;
/// Messages about violated limits in one analysis. More would hide the others.
const MOST_VIOLATIONS: usize = 1000;

impl EventSide for Digital {
    fn settle(&mut self, x: &[f64]) -> Result<bool, Restless> {
        let before = self.drives.clone();
        for adc in &mut self.adcs {
            adc.value = adc.input.read(x);
            adc.held = adc.scale.classify(adc.value, adc.held);
            let state = adc.gated(adc.state(adc.held.level), &self.kernel);
            self.kernel.force(adc.driver, state);
        }
        for clock in &mut self.clocks {
            self.kernel.force(clock.driver, clock.rest(x));
        }
        for (device, voltage) in self.kernel.see_at_rest(x) {
            self.reals.give_at_rest(device, voltage);
        }
        self.reals.rest(&self.kernel);
        self.kernel.note_numbers(self.reals.values());
        self.settle_all()?;
        self.missing.clear();
        self.note_missing(0..self.reals.nodes.len());
        self.adcs.iter_mut().for_each(|adc| adc.watch(&self.kernel));
        self.kernel.tell(&mut self.drives);
        self.show_levels();
        self.reals.write(0.0, &mut self.drives);
        for dac in &mut self.dacs {
            let own = dac.own;
            dac.rest(|node| self.kernel.heard(node, own));
            self.drives[dac.slot.index()] = dac.ramp.value(0.0);
        }
        self.undo.clear();
        self.changes.clear();
        Ok(self.drives != before)
    }

    fn begin(&mut self, x: &[f64], _uic: bool) {
        self.time = 0.0;
        self.reported = 0;
        self.violations.clear();
        for adc in &mut self.adcs {
            adc.value = adc.input.read(x);
        }
        for clock in &mut self.clocks {
            clock.rest(x);
        }
        self.kernel.begin();
        for converter in &mut self.converters {
            converter.begin(x, &self.kernel);
        }
        self.reals.begin(&self.kernel);
        let is_open = |(index, _): &(usize, &Shown)| self.kernel.state(*index).strength.rank() == 0;
        let open = self.nodes.iter().enumerate().filter(is_open);
        self.openings = open
            .map(|(_, node)| Opening { time: 0.0, node: node.unknown, is_open: true })
            .collect();
    }

    fn patience(&self) -> usize {
        if self.kernel.has_probes() { PATIENCE } else { 0 }
    }

    fn next_corner(&self, after: f64) -> f64 {
        let inputs = self.dacs.iter().flat_map(|dac| &dac.inputs);
        let changes = inputs.filter_map(|(node, _)| self.kernel.next_change(*node, after));
        let starts = self.converters.iter();
        let starts =
            starts.filter_map(|converter| self.kernel.next_change(converter.convert, after));
        let own = changes.chain(starts).fold(self.next_ramp_end(after), f64::min);
        own.min(self.reals.next_corner(after))
    }

    fn advance(&mut self, target: f64, spacing: f64) -> Option<f64> {
        self.kernel.rollback();
        self.reals.rollback();
        self.kernel.note_numbers(self.reals.values());
        self.missing.clear();
        for (index, ramp) in self.undo.drain(..).rev() {
            self.dacs[index].ramp = ramp;
        }
        self.converters.iter_mut().for_each(Converter::rollback);
        self.spacing = spacing;
        self.changes.clear();
        self.openings.clear();
        self.show_moved();
        let start = self.time + spacing;
        let mut corner = None;
        let mut times = 0;
        loop {
            let ramp_end = self.next_ramp_end(start);
            let ends_early = ramp_end < target - spacing;
            let end = if ends_early { ramp_end } else { target };
            // Events that miss the end only by rounding belong to it.
            let rounding = 4.0 * f64::EPSILON * end;
            let Some((time, is_bridged)) = self.step(end + rounding) else {
                let near_end = ramp_end <= target + spacing;
                return if ends_early { Some(end) } else { corner.or(near_end.then_some(target)) };
            };
            times += 1;
            let disturbed = self.follow(time, target) || is_bridged || self.kernel.has_to_stop();
            if times >= MOST_TIMES && time > start && time < target - spacing {
                return Some(time);
            }
            if disturbed {
                if time > start && time < target - spacing {
                    return Some(time);
                }
                if time > start {
                    corner = Some(target);
                } else if self.kernel.has_to_stop() {
                    // Too late for the last point, so it gets one of its own.
                    return Some((start + spacing).min(target));
                }
            }
        }
    }

    fn drives(&mut self, time: f64) -> &[f64] {
        for dac in &self.dacs {
            self.drives[dac.slot.index()] = dac.ramp.value(time);
        }
        self.reals.write(time, &mut self.drives);
        &self.drives
    }

    fn inspect(&self, time: f64, x: &[f64]) -> Option<f64> {
        let crossings =
            self.adcs.iter().flat_map(|adc| adc.crossings(self.time, time, adc.input.read(x)));
        let crossings = crossings.map(|crossing| (crossing.time, crossing.delay));
        let edges = self.clocks.iter().filter_map(|clock| clock.first_edge(self.time, time, x));
        // Ending half way to the effect leaves room for a crossing that turns
        // out to be a little later when the step is shorter.
        crossings
            .chain(edges.map(|edge| (edge.time, edge.delay)))
            .filter(|(cause, delay)| cause + delay < time)
            .map(|(cause, delay)| cause + delay / 2.0)
            .reduce(f64::min)
    }

    fn accept(&mut self, time: f64, x: &[f64], _corner: bool) -> bool {
        for adc in &mut self.adcs {
            let value = adc.input.read(x);
            for crossing in adc.crossings(self.time, time, value) {
                // A step that could not be cut any shorter may end too late.
                let at = (crossing.time + crossing.delay).max(time);
                let state = adc.gated(crossing.state, &self.kernel);
                let post = Post { output: 0, state, when: When::At(at) };
                self.kernel.post(adc.driver, time, &post);
            }
            adc.held = adc.scale.classify(value, adc.held);
            adc.value = value;
            adc.watch(&self.kernel);
        }
        for clock in &mut self.clocks {
            for edge in clock.accept(self.time, time, x) {
                let at = (edge.time + edge.delay).max(time);
                let post = Post { output: 0, state: edge.state, when: When::At(at) };
                self.kernel.post(clock.driver, time, &post);
            }
        }
        let mut messages = Vec::new();
        for converter in &mut self.converters {
            messages.extend(converter.accept((time, self.spacing), x, &mut self.kernel));
        }
        self.kernel.see(x);
        self.reals.commit();
        self.violations = self.kernel.commit();
        self.violations.append(&mut messages);
        let room = MOST_VIOLATIONS - self.reported;
        if self.violations.len() >= room {
            self.violations.truncate(room);
            if let Some(last) = self.violations.last_mut() {
                last.push_str(" (more violations than this are not reported)");
            }
        }
        self.reported += self.violations.len();
        self.undo.clear();
        self.moved.clear();
        self.time = time;
        false
    }

    fn exchange(&mut self, time: f64, drives: &mut [f64]) -> bool {
        let has_changed = self.kernel.exchange(time, [&mut self.drives, drives], &mut self.reals);
        self.pass_numbers(time);
        self.reals.commit();
        has_changed
    }

    fn exchange_at_rest(&mut self, drives: &[f64]) -> bool {
        self.kernel.exchange_at_rest(drives)
    }

    fn changes(&self) -> &[LevelChange] {
        &self.changes
    }

    fn openings(&self) -> &[Opening] {
        &self.openings
    }

    fn heed(&mut self, token: &CancelToken) {
        self.kernel.heed(token);
    }

    fn end(&mut self) {
        self.kernel.end();
    }

    fn take_remarks(&mut self) -> Vec<Remark> {
        let mut remarks = self.kernel.take_remarks();
        remarks.append(&mut self.missing_remarks());
        remarks
    }

    fn violations(&self) -> &[String] {
        &self.violations
    }

    fn clone_box(&self) -> Box<dyn EventSide> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{Curve, Force, Scale, Sense, Slope, Thresholds};
    use crate::kernel::Input;
    use crate::logic::{Level, State, Strength};
    use crate::model::{Function, Gate, Model};
    use crate::ranges::Held;
    use crate::timing::Timing;

    /// Input, delay of 1, inverter with a delay of 2, output of 0 to 10 at a
    /// slope of 5.
    fn chain() -> Digital {
        network(Function::Or, false)
    }

    /// The chain with another gate. With `feedback` its output is an input too.
    fn network(function: Function, feedback: bool) -> Digital {
        let mut side = Digital::default();
        let nodes = [1, 2].map(|unknown| {
            let slot = DriveSlot(unknown - 1);
            side.nodes.push(Shown { unknown: Unknown(unknown), slot });
            side.kernel.add_node(State::INITIAL)
        });
        side.drives = vec![0.0; 3];
        let driver = side.kernel.add_driver(nodes[0], false);
        side.adcs.push(Adc {
            input: Sense { plus: Unknown(3), minus: Unknown::GROUND }.into(),
            driver,
            scale: Scale::Thresholds(Thresholds { low: 0.5, high: 0.5 }),
            timing: Timing::same(1.0, false),
            force: Force::Even(Strength::Strong),
            gate: None,
            value: 0.0,
            held: Held::at(Level::Zero),
        });
        let timing = Timing::same(2.0, false);
        let gate = Model::Gate(Gate { function, inverted: true, timing });
        let output = side.kernel.add_driver(nodes[1], false);
        let count = if feedback { 2 } else { 1 };
        let inputs = nodes.iter().take(count).map(|&node| Some(Input { node, inverted: false }));
        side.kernel.add_instance(gate, inputs.collect(), vec![Some(output)]);
        side.dacs.push(Dac {
            inputs: vec![(nodes[1], false)],
            slot: DriveSlot(2),
            curve: Curve::Slope(Slope {
                low: 0.0,
                high: 10.0,
                undefined: 5.0,
                rise: 2.0,
                fall: 2.0,
            }),
            ramp: Ramp::constant(0.0),
            own: None,
        });
        side
    }

    /// The chain at 5.5, after its input has passed the threshold at 5.
    fn switched() -> Digital {
        let mut side = chain();
        assert_eq!(side.settle(&[0.0; 4]), Ok(true));
        assert_eq!(side.settle(&[0.0; 4]), Ok(false));
        side.begin(&[0.0; 4], false);
        assert_eq!(side.drives(0.0), [0.0, 1.0, 10.0]);
        // The input reaches the threshold at 5, with an effect at 6.
        assert_eq!(side.advance(10.0, 1e-3), None);
        let end = [0.0, 0.0, 0.0, 1.0];
        assert_eq!(side.inspect(10.0, &end), Some(5.5));
        assert_eq!(side.advance(5.5, 1e-3), None);
        let end = [0.0, 0.0, 0.0, 0.55];
        assert_eq!(side.inspect(5.5, &end), None);
        side.accept(5.5, &end, false);
        side
    }

    #[test]
    fn a_shorter_step_undoes_events() {
        let mut side = switched();
        // The inverter changes at 8, which ends the step. Its event at 6 is no
        // reason for that.
        assert_eq!(side.advance(20.0, 1e-3), Some(8.0));
        assert_eq!(side.drives(8.0), [1.0, 0.0, 10.0]);
        let times = |side: &Digital| side.changes().iter().map(|c| c.time).collect::<Vec<_>>();
        assert_eq!(times(&side), [6.0, 8.0]);
        // The solver fails and wants a shorter step.
        assert_eq!(side.advance(7.0, 1e-3), None);
        assert_eq!(times(&side), [6.0]);
        assert_eq!(side.drives(7.0), [1.0, 1.0, 10.0]);
    }

    #[test]
    fn a_ramp_has_two_corners() {
        let mut side = switched();
        let end = [0.0, 0.0, 0.0, 0.55];
        // The corner at 8 is known once the event at 6 has happened.
        assert_eq!(side.next_corner(5.5), f64::INFINITY);
        assert_eq!(side.advance(7.0, 1e-3), None);
        side.accept(7.0, &end, false);
        assert_eq!(side.next_corner(7.0), 8.0);
        assert_eq!(side.advance(8.0, 1e-3), Some(8.0));
        side.accept(8.0, &end, false);
        assert_eq!(side.next_corner(8.0), 10.0);
        assert_eq!(side.advance(9.0, 1e-3), None);
        assert_eq!(side.drives(9.0), [1.0, 0.0, 5.0]);
        assert_eq!(side.advance(20.0, 1e-3), Some(10.0));
        assert_eq!(side.drives(10.0)[2], 0.0);
    }

    #[test]
    fn a_step_with_very_many_events_ends_early() {
        // Once the input is high, the output changes every 2 seconds.
        let mut side = network(Function::And, true);
        side.dacs.clear();
        side.settle(&[0.0; 4]).unwrap();
        side.begin(&[0.0; 4], false);
        let high = [0.0, 0.0, 0.0, 1.0];
        assert_eq!(side.advance(1.0, 1e-3), None);
        side.accept(1.0, &high, false);
        let end = side.advance(1e6, 1e-3).unwrap();
        assert!((end / 2.0 - MOST_TIMES as f64).abs() < 5.0, "{end}");
        assert_eq!(side.changes().len(), MOST_TIMES);
        side.accept(end, &high, false);
        // The next step goes on from there, and a shorter one is not cut.
        let next = side.advance(1e6, 1e-3).unwrap();
        assert!((next - 2.0 * end).abs() < 10.0, "{next}");
        assert_eq!(side.advance(end + 100.0, 1e-3), None);
    }

    const NUMBERS: &str = "`timescale 1ns/1ps
module clock(output reg c); initial c = 0; always #5 c = ~c; endmodule
module sum(input c, input wreal a, input wreal x, output wreal y);
    real s; initial s = 0; assign y = s;
    always @(posedge c) s = s + a - x / 4;
    always @(x) $display(\"%0t %g\", $realtime, x);
endmodule
module twice(input wreal y, output wreal x); assign #0.5 x = 2 * y; endmodule
module gap(input c, output wreal z); assign z = c ? 1.0 : `wrealZState; endmodule
";

    /// A clock, a module that adds the voltage of unknown 7 up, one that feeds that back, and one
    /// that has a number at times only. A voltage follows the sum.
    fn numbers() -> Digital {
        use crate::kernel::{Pin, Probe};
        use crate::reals::{Bridge, End};
        use ohmic_verilog::{Library, Limits, Options};

        let library =
            Library::parse("t.v", NUMBERS, &ohmic_veriloga::NoFiles, &Options::default()).unwrap();
        let sources = std::sync::Arc::new(library.sources.clone());
        let mut side = Digital::default();
        let shown = |at: u32| Shown { unknown: Unknown(1 + at), slot: DriveSlot(at) };
        side.drives = vec![0.0; 6];
        side.nodes.push(shown(0));
        let clock = side.kernel.add_node(State::FLOATING);
        // The nodes `a`, `x`, `y` and `z`.
        side.reals.nodes = (1..5).map(shown).collect();
        let [a, x, y, z] = [0, 1, 2, 3];
        let level = |reads, driver| Pin { reads, driver, hears_itself: false, is_real: false };
        let number = |reads, driver| Pin { is_real: true, ..level(reads, driver) };
        let giver = side.reals.add_giver(a);
        let input = Sense { plus: Unknown(7), minus: Unknown::GROUND };
        let probe = Probe::new(input, (a, giver), f64::INFINITY);
        let out = side.kernel.add_open_driver(clock);
        let [to_x, to_y, to_z] = [x, y, z].map(|node| side.reals.add_giver(node));
        let hears = level(Some(clock), None);
        let modules = [
            ("clock", vec![level(None, Some(out))], vec![]),
            (
                "sum",
                vec![hears, number(Some(a), None), number(Some(x), None), number(None, Some(to_y))],
                vec![probe],
            ),
            ("twice", vec![number(Some(y), None), number(None, Some(to_x))], vec![]),
            ("gap", vec![hears, number(None, Some(to_z))], vec![]),
        ];
        for (name, pins, probes) in modules {
            let cancel = CancelToken::default();
            let limits = Limits::default();
            let (design, _) =
                library.build(name, &[], &ohmic_veriloga::NoFiles, limits, &cancel).unwrap();
            let source = (std::sync::Arc::new(design), std::sync::Arc::clone(&sources));
            side.kernel.add_module(name.into(), source, pins, (Default::default(), probes));
        }
        let input = End { node: y, sign: 1.0 };
        side.reals.bridges.push(Bridge { input, gain: 1.0, duration: 1e-10, slot: DriveSlot(5) });
        side
    }

    /// Takes these steps, each after a longer one that is rejected. Returns all changes in
    /// picoseconds, the voltage at some points, and what was said.
    fn march(steps: impl Iterator<Item = (u32, u32)>) -> (Vec<String>, Vec<String>) {
        let at = |time: f64| [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, (time * 3e7).sin()];
        let mut side = numbers();
        side.settle(&at(0.0)).unwrap();
        side.begin(&at(0.0), false);
        let (mut changes, mut said) = (Vec::new(), Vec::new());
        let (mut time, end, spacing) = (0.0, 60e-9, 1e-15);
        for (step, beyond) in steps {
            let target = f64::min(time + f64::from(step) * 1e-12, end);
            side.advance(f64::min(target + f64::from(beyond) * 1e-12, 2.0 * end), spacing);
            let next = side.advance(target, spacing).unwrap_or(target);
            changes.extend(side.changes().iter().map(|change| {
                format!("{:.0} {} {:.4}", change.time * 1e12, change.node.index(), change.level)
            }));
            let voltage = side.drives(next)[5];
            assert!(voltage.is_finite());
            side.accept(next, &at(next), false);
            while side.exchange(next, &mut [0.0; 6]) {}
            said.extend(side.take_remarks().iter().map(|remark| format!("{remark:?}")));
            time = next;
            if time >= end {
                changes.push(format!("{voltage:.9}"));
                return (changes, said);
            }
        }
        panic!("the steps are too few");
    }

    proptest::proptest! {
        #[test]
        fn rejected_steps_leave_no_trace_in_numbers(
            steps in proptest::collection::vec((1..9_000_u32, 0..20_000_u32), 1..40),
        ) {
            let expected = march(std::iter::repeat((60_000, 0)));
            assert!(expected.0.len() == 35 && expected.1.len() > 5, "{expected:?}");
            let rest = std::iter::repeat((2_500, 700));
            proptest::prop_assert_eq!(march(steps.into_iter().chain(rest)), expected);
        }
    }
}
