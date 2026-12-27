//! `ADC` of `PSpice`: a converter that samples a voltage when a digital input
//! rises.
//!
//! The sample lasts from the start of that edge until the status output becomes
//! one. The extremes of both voltages in this time give the results that are
//! possible; bits that differ between them are unknown.

use ohmic_base::Unknown;

use crate::kernel::Kernel;
use crate::logic::{Level, State};
use crate::model::{Post, When};
use crate::params::SHORTEST;
use crate::primitive::{Drive, Shown, rising_edge};

/// The delays of a converter, with those of the loads of its outputs.
#[derive(Clone, Debug)]
pub(crate) struct Times {
    /// From the edge to the status, which is the end of the sample.
    pub(crate) status: f64,
    /// From there to the range and each bit, for a one and a zero.
    pub(crate) data: Vec<[f64; 2]>,
    /// Whether the data are unknown in between.
    pub(crate) has_gap: bool,
    /// From the status to its end.
    pub(crate) end: f64,
}

/// What the converter does at a time.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    /// Until `end`, which is infinite while the edge goes on.
    Sampling {
        end: f64,
        /// Whether the edge really happened.
        is_certain: bool,
        extremes: Extremes,
    },
    /// Until the status is zero again.
    Busy(f64),
}

/// The least and the greatest input and reference of a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Extremes([[f64; 2]; 2]);

impl Extremes {
    const NONE: Self = Self([[f64::INFINITY, f64::NEG_INFINITY]; 2]);

    fn add(&mut self, sample: [f64; 2]) {
        for ([least, greatest], value) in self.0.iter_mut().zip(sample) {
            (*least, *greatest) = (least.min(value), greatest.max(value));
        }
    }

    /// The least and the greatest result for so many bits, before the range
    /// limits them. Nothing if the reference may be zero.
    fn results(&self, bits: usize) -> Option<[f64; 2]> {
        let Self([inputs, references]) = *self;
        if references[0] * references[1] <= 0.0 {
            return None;
        }
        let steps = (bits as f64).exp2();
        let quotients =
            inputs.map(|input| references.map(|reference| input / reference * steps + 0.5));
        let results = quotients.as_flattened().iter().map(|quotient| quotient.floor());
        let ends = results.fold([f64::INFINITY, f64::NEG_INFINITY], |[least, greatest], result| {
            [least.min(result), greatest.max(result)]
        });
        (ends[0] <= ends[1]).then_some(ends)
    }
}

/// The number that the outputs show for a result, and whether it is out of range.
fn word(result: f64, bits: usize) -> (u64, bool) {
    let most = (1_u64 << bits) - 1;
    if result < 0.0 {
        (0, true)
    } else if result > most as f64 {
        (most, true)
    } else {
        (result as u64, false)
    }
}

/// What changes with time.
#[derive(Clone, Debug)]
struct Course {
    phase: Phase,
    /// The level of the input that starts a conversion.
    level: Level,
    /// How many messages there were.
    reported: usize,
    /// Those since the last accepted time.
    messages: Vec<String>,
}

/// One converter.
#[derive(Clone, Debug)]
pub(crate) struct Converter {
    pub(crate) name: String,
    /// The input, the reference and the ground of both.
    pub(crate) nodes: [Unknown; 3],
    /// The digital node that starts a conversion.
    pub(crate) convert: usize,
    /// The drivers of the status, the range and the bits, the highest one first.
    /// `None` is an output without a connection.
    pub(crate) outputs: Vec<Option<usize>>,
    pub(crate) drive: Drive,
    pub(crate) times: Times,
    /// How many messages there are at most.
    pub(crate) most: Option<usize>,
    /// The input and the reference at the last accepted time.
    sample: [f64; 2],
    /// What is on trial, and what was so at the last accepted time.
    course: Course,
    accepted: Course,
}

impl Converter {
    pub(crate) fn new(
        (name, nodes, convert): (String, [Unknown; 3], usize),
        outputs: Vec<Option<usize>>,
        (drive, times, most): (Drive, Times, Option<usize>),
    ) -> Self {
        let phase = Phase::Idle;
        let course = Course { phase, level: Level::Unknown, reported: 0, messages: Vec::new() };
        let (sample, accepted) = ([0.0; 2], course.clone());
        Self { name, nodes, convert, outputs, drive, times, most, sample, course, accepted }
    }

    fn read(&self, x: &[f64]) -> [f64; 2] {
        let [input, reference, ground] = self.nodes.map(|node| x[node.index()]);
        [input - ground, reference - ground]
    }

    /// Starts at time zero.
    pub(crate) fn begin(&mut self, x: &[f64], kernel: &Kernel) {
        self.sample = self.read(x);
        self.course = Course {
            phase: Phase::Idle,
            level: kernel.state(self.convert).level,
            reported: 0,
            messages: Vec::new(),
        };
        self.accepted = self.course.clone();
    }

    /// Returns to the last accepted time.
    pub(crate) fn rollback(&mut self) {
        self.course.clone_from(&self.accepted);
    }

    /// The end of the sample, if it is known and after `time`.
    pub(crate) fn next_end(&self, time: f64) -> f64 {
        match self.course.phase {
            Phase::Sampling { end, .. } if end > time => end,
            _ => f64::INFINITY,
        }
    }

    /// Notes the level of the input at `time`. `is_start` says that this is the
    /// last accepted time, whose solution is known. Returns whether a sample
    /// begins or its end becomes known, so that a step has to end here.
    pub(crate) fn follow(&mut self, time: f64, kernel: &Kernel, is_start: bool) -> bool {
        let now = kernel.state(self.convert).level;
        let before = std::mem::replace(&mut self.course.level, now);
        if before == now {
            return false;
        }
        if matches!(self.course.phase, Phase::Busy(end) if time >= end) {
            self.course.phase = Phase::Idle;
        }
        let edge = rising_edge(before, now);
        let end = if edge == Level::Rising { f64::INFINITY } else { time + self.times.status };
        let is_certain = edge != Level::Unknown;
        match (&mut self.course.phase, edge) {
            (Phase::Idle, Level::One | Level::Rising | Level::Unknown) => {
                let mut extremes = Extremes::NONE;
                if is_start {
                    extremes.add(self.sample);
                }
                self.course.phase = Phase::Sampling { end, is_certain, extremes };
                true
            }
            (Phase::Sampling { end: open, is_certain: was_certain, .. }, _)
                if *open == f64::INFINITY =>
            {
                if edge == Level::Zero {
                    self.course.phase = Phase::Idle;
                    return false;
                }
                (*open, *was_certain) = (end, *was_certain && is_certain);
                true
            }
            (Phase::Sampling { .. } | Phase::Busy(_), Level::One) => {
                self.report(time, "a conversion was still running, so this start has no effect");
                false
            }
            _ => false,
        }
    }

    fn report(&mut self, time: f64, text: &str) {
        let most = self.most.unwrap_or(usize::MAX);
        self.course.reported += 1;
        if self.course.reported <= most {
            let mut message = format!("`{}` at {}: {text}", self.name, Shown(time));
            if self.course.reported == most {
                message += " (no more messages of this device are reported)";
            }
            self.course.messages.push(message);
        }
    }

    /// Ends a sample that is complete at `time`, and schedules the outputs. What
    /// is less than `spacing` away counts as reached.
    pub(crate) fn finish(&mut self, time: f64, spacing: f64, kernel: &mut Kernel) {
        let Phase::Sampling { end, is_certain, extremes } = self.course.phase else { return };
        if end > time + spacing {
            return;
        }
        let levels = self.levels(end, &extremes, is_certain);
        // An event at the time that causes it would come too late.
        let status = if self.times.status > 0.0 { end.max(time) } else { time + SHORTEST };
        let states = levels.into_iter().zip(&self.outputs[1..]).zip(&self.times.data);
        let mut post = |driver: Option<usize>, at: f64, level: Level| {
            if let Some(driver) = driver {
                let state: State = self.drive.state(level);
                kernel.post(driver, time, &Post { output: 0, state, when: When::At(at) });
            }
        };
        for ((level, &driver), &[rise, fall]) in states {
            let delay = match level {
                Level::One => rise,
                Level::Zero => fall,
                _ => rise.max(fall),
            };
            if self.times.has_gap {
                post(driver, status, Level::Unknown);
            }
            post(driver, status + delay, level);
        }
        let end = status + self.times.end.max(SHORTEST);
        let start = if is_certain { Level::One } else { Level::Unknown };
        post(self.outputs[0], status, start);
        post(self.outputs[0], end, Level::Zero);
        self.course.phase = Phase::Busy(end);
    }

    /// The range and the bits that follow from a sample.
    fn levels(&mut self, end: f64, extremes: &Extremes, is_certain: bool) -> Vec<Level> {
        let bits = self.outputs.len() - 2;
        let unknown = vec![Level::Unknown; bits + 1];
        if !is_certain {
            return unknown;
        }
        let Some([least, greatest]) = extremes.results(bits) else {
            self.report(end, "the reference was zero, so the result is unknown");
            return unknown;
        };
        let ((low, below), (high, above)) = (word(least, bits), word(greatest, bits));
        // Between two numbers every bit from the highest different one can change.
        let changing = u64::BITS - (low ^ high).leading_zeros();
        if (low, below) != (high, above) {
            let text = format!(
                "the input or the reference moved during the sample, so the result is between {low} \
                 and {high}, and bits are unknown"
            );
            self.report(end, &text);
        }
        let bit = |place: u32| {
            if place < changing { Level::Unknown } else { Level::from(low >> place & 1 == 1) }
        };
        let range = if below == above { Level::from(below) } else { Level::Unknown };
        std::iter::once(range).chain((0..bits as u32).rev().map(bit)).collect()
    }

    /// Makes everything up to `time` permanent, where the solution is `x`.
    /// Returns the messages about it.
    pub(crate) fn accept(
        &mut self,
        (time, spacing): (f64, f64),
        x: &[f64],
        kernel: &mut Kernel,
    ) -> Vec<String> {
        self.sample = self.read(x);
        if let Phase::Sampling { extremes, .. } = &mut self.course.phase {
            extremes.add(self.sample);
        }
        self.finish(time, spacing, kernel);
        let messages = std::mem::take(&mut self.course.messages);
        self.accepted.clone_from(&self.course);
        messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(input: [f64; 2], reference: [f64; 2]) -> Option<[f64; 2]> {
        Extremes([input, reference]).results(4)
    }

    #[test]
    fn a_result_is_the_nearest_number() {
        for (input, result, shown) in [
            (0.0, 0.0, (0, false)),
            (0.49 / 16.0, 0.0, (0, false)),
            (0.51 / 16.0, 1.0, (1, false)),
            (0.5, 8.0, (8, false)),
            (15.49 / 16.0, 15.0, (15, false)),
            (15.51 / 16.0, 16.0, (15, true)),
            (9.0, 144.0, (15, true)),
            (-0.49 / 16.0, 0.0, (0, false)),
            (-0.51 / 16.0, -1.0, (0, true)),
        ] {
            let found = results([input * 5.0; 2], [5.0; 2]);
            assert_eq!(found, Some([result; 2]), "{input}");
            assert_eq!(word(result, 4), shown, "{input}");
        }
        assert_eq!(results([-2.5; 2], [-5.0; 2]), Some([8.0; 2]));
        assert_eq!(word(f64::from(u32::MAX), 32), (u64::from(u32::MAX), false));
    }

    #[test]
    fn a_moving_input_has_several_results() {
        assert_eq!(results([1.0, 2.0], [4.0, 5.0]), Some([3.0, 8.0]));
        assert_eq!(results([-1.0, 1.0], [4.0, 8.0]), Some([-4.0, 4.0]));
        assert_eq!(results([1.0, 1.0], [-1.0, 1.0]), None);
        assert_eq!(results([1.0, 1.0], [0.0, 0.0]), None);
        assert_eq!(results([f64::NAN; 2], [1.0; 2]), None);
    }
}
