//! The digital part of a mixed circuit as the engine sees it.

use ohmic_base::{DriveSlot, Unknown};
use ohmic_device::{EventSide, LevelChange, Restless};

use crate::bridge::{Adc, Dac, Ramp};
use crate::kernel::Kernel;
use crate::model::{Post, When};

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
    pub(crate) adcs: Vec<Adc>,
    pub(crate) dacs: Vec<Dac>,
    /// Values by drive slot.
    pub(crate) drives: Vec<f64>,
    /// The last accepted time.
    pub(crate) time: f64,
    /// Ramps as they were at that time, if they have changed since.
    pub(crate) undo: Vec<(usize, Ramp)>,
    /// Changes of level since that time.
    pub(crate) changes: Vec<LevelChange>,
    /// Messages about limits that signals did not keep in the last step.
    pub(crate) violations: Vec<String>,
    /// How many of them there were in this analysis.
    pub(crate) reported: usize,
}

impl Digital {
    /// Follows the nodes that changed at `time`. Returns whether that disturbs
    /// an analog output. `end` limits the time shown in results.
    fn follow(&mut self, time: f64, end: f64) -> bool {
        for &node in self.kernel.changed() {
            let level = self.kernel.state(node).level.value();
            let drive = &mut self.drives[self.nodes[node].slot.index()];
            if *drive != level {
                *drive = level;
                let node = self.nodes[node].unknown;
                self.changes.push(LevelChange { time: time.min(end), node, level });
            }
        }
        let mut disturbed = false;
        for (index, dac) in self.dacs.iter_mut().enumerate() {
            let is_affected =
                dac.inputs.iter().any(|(node, _)| self.kernel.changed().contains(node));
            let old = dac.ramp;
            if is_affected && dac.follow(time, |node| self.kernel.state(node)) {
                self.undo.push((index, old));
                disturbed = true;
            }
        }
        disturbed
    }

    /// The first end of a ramp after `time`.
    fn next_ramp_end(&self, time: f64) -> f64 {
        let ends = self.dacs.iter().map(|dac| dac.ramp.end());
        ends.filter(|&end| end > time).fold(f64::INFINITY, f64::min)
    }

    fn show_levels(&mut self) {
        for (index, node) in self.nodes.iter().enumerate() {
            self.drives[node.slot.index()] = self.kernel.state(index).level.value();
        }
    }
}

/// Times with events that one step may pass. What they change is kept until the
/// step is accepted, and the engine can only be cancelled between steps.
const MOST_TIMES: usize = 10_000;
/// Messages about violated limits in one analysis. More would hide the others.
const MOST_VIOLATIONS: usize = 1000;

impl EventSide for Digital {
    fn settle(&mut self, x: &[f64]) -> Result<bool, Restless> {
        let before = self.drives.clone();
        for adc in &mut self.adcs {
            adc.value = adc.input.read(x);
            adc.held = adc.scale.classify(adc.value, adc.held);
            self.kernel.force(adc.driver, adc.state(adc.held.level));
        }
        self.kernel.settle().map_err(|node| Restless(self.nodes[node].unknown))?;
        self.adcs.iter_mut().for_each(|adc| adc.watch(&self.kernel));
        self.show_levels();
        for dac in &mut self.dacs {
            dac.rest(|node| self.kernel.state(node));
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
        self.kernel.begin();
    }

    fn next_corner(&self, after: f64) -> f64 {
        let inputs = self.dacs.iter().flat_map(|dac| &dac.inputs);
        let changes = inputs.filter_map(|(node, _)| self.kernel.next_change(*node, after));
        changes.fold(self.next_ramp_end(after), f64::min)
    }

    fn advance(&mut self, target: f64, spacing: f64) -> Option<f64> {
        self.kernel.rollback();
        for (index, ramp) in self.undo.drain(..).rev() {
            self.dacs[index].ramp = ramp;
        }
        self.changes.clear();
        self.show_levels();
        let start = self.time + spacing;
        let mut corner = None;
        let mut times = 0;
        loop {
            let ramp_end = self.next_ramp_end(start);
            let ends_early = ramp_end < target - spacing;
            let end = if ends_early { ramp_end } else { target };
            // Events that miss the end only by rounding belong to it.
            let rounding = 4.0 * f64::EPSILON * end;
            let Some(time) = self.kernel.step(end + rounding) else {
                let near_end = ramp_end <= target + spacing;
                return if ends_early { Some(end) } else { corner.or(near_end.then_some(target)) };
            };
            times += 1;
            let disturbed = self.follow(time, target);
            if times >= MOST_TIMES && time > start && time < target - spacing {
                return Some(time);
            }
            if disturbed {
                if time > start && time < target - spacing {
                    return Some(time);
                }
                if time > start {
                    corner = Some(target);
                }
            }
        }
    }

    fn drives(&mut self, time: f64) -> &[f64] {
        for dac in &self.dacs {
            self.drives[dac.slot.index()] = dac.ramp.value(time);
        }
        &self.drives
    }

    fn inspect(&self, time: f64, x: &[f64]) -> Option<f64> {
        let crossings =
            self.adcs.iter().flat_map(|adc| adc.crossings(self.time, time, adc.input.read(x)));
        // Ending half way to the effect leaves room for a crossing that turns
        // out to be a little later when the step is shorter.
        crossings
            .filter(|crossing| crossing.time + crossing.delay < time)
            .map(|crossing| crossing.time + crossing.delay / 2.0)
            .reduce(f64::min)
    }

    fn accept(&mut self, time: f64, x: &[f64], _corner: bool) -> bool {
        for adc in &mut self.adcs {
            let value = adc.input.read(x);
            for crossing in adc.crossings(self.time, time, value) {
                // A step that could not be cut any shorter may end too late.
                let at = (crossing.time + crossing.delay).max(time);
                let post = Post { output: 0, state: crossing.state, when: When::At(at) };
                self.kernel.post(adc.driver, time, &post);
            }
            adc.held = adc.scale.classify(value, adc.held);
            adc.value = value;
            adc.watch(&self.kernel);
        }
        self.violations = self.kernel.commit();
        let room = MOST_VIOLATIONS - self.reported;
        if self.violations.len() >= room {
            self.violations.truncate(room);
            if let Some(last) = self.violations.last_mut() {
                last.push_str(" (more violations than this are not reported)");
            }
        }
        self.reported += self.violations.len();
        self.undo.clear();
        self.time = time;
        false
    }

    fn changes(&self) -> &[LevelChange] {
        &self.changes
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
    use crate::bridge::{Curve, Scale, Sense, Slope, Thresholds};
    use crate::kernel::Input;
    use crate::logic::{Level, State};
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
            drive: None,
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
}
