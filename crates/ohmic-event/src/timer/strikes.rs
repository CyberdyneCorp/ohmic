//! `seegen`: the current pulses of particles that strike a circuit.
//!
//! A pulse is the double exponential of G. C. Messenger, "Collection of charge on
//! junction nodes from ion tracks" (IEEE Trans. Nuclear Science 29, 1982),
//! `I (exp(-t / fall) - exp(-t / rise))`, whose charge is `I (fall - rise)`.

use ohmic_base::DriveSlot;

use super::pulse::crossing;
use super::set;
use crate::bridge::Sense;

/// After this many of the longer time constant a pulse is over.
const MOST_CONSTANTS: f64 = 60.0;
/// A step also ends after these many of the fall time, so that none passes a pulse.
const CORNERS: [f64; 3] = [1.0, 3.0, 6.0];

/// The form that all pulses share.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strike {
    /// `I` in amperes.
    pub(crate) current: f64,
    pub(crate) rise: f64,
    pub(crate) fall: f64,
}

impl Strike {
    /// The current at this time after the start.
    fn value(&self, time: f64) -> f64 {
        if time <= 0.0 {
            return 0.0;
        }
        self.current * ((-time / self.fall).exp() - (-time / self.rise).exp())
    }

    fn duration(&self) -> f64 {
        MOST_CONSTANTS * self.rise.max(self.fall)
    }

    /// The times after the start at which a step ends.
    fn corners(&self) -> impl Iterator<Item = f64> {
        let Self { rise, fall, .. } = *self;
        let peak = (fall / rise).ln() * fall * rise / (fall - rise);
        [0.0, peak / 2.0, peak].into_iter().chain(CORNERS.map(|count| peak + count * fall))
    }
}

/// When the pulses begin.
#[derive(Clone, Debug)]
pub(crate) struct Schedule {
    /// The start of the first pulse at each output, and its share of the current.
    pub(crate) first: Vec<(f64, f64)>,
    /// The time until the next pulse at the same output, if there is one.
    pub(crate) period: Option<f64>,
    /// What starts the schedule whenever it rises above a threshold. Otherwise
    /// that is the start of the analysis.
    pub(crate) control: Option<(Sense, f64)>,
}

/// One `seegen`.
#[derive(Clone, Debug)]
pub(crate) struct Strikes {
    strike: Strike,
    schedule: Schedule,
    /// One for each output, then that of the monitor if there is one.
    slots: Vec<DriveSlot>,
    /// Which outputs the monitor adds up.
    watched: std::ops::Range<usize>,
    /// The starts of pulses to come, with their outputs.
    planned: Vec<(f64, usize)>,
    /// The same for those that go on.
    begun: Vec<(f64, usize)>,
    /// The control at the last accepted time.
    last: f64,
}

impl Strikes {
    pub(crate) fn new(
        strike: Strike,
        schedule: Schedule,
        slots: Vec<DriveSlot>,
        watched: std::ops::Range<usize>,
    ) -> Self {
        Self { strike, schedule, slots, watched, planned: Vec::new(), begun: Vec::new(), last: 0.0 }
    }

    /// Plans the first pulse of each output, in place of all that are to come.
    fn start(&mut self, time: f64) {
        let first = self.schedule.first.iter().enumerate();
        self.planned = first.map(|(output, (start, _))| (time + start, output)).collect();
    }

    pub(super) fn begin(&mut self, x: &[f64]) {
        self.planned.clear();
        self.begun.clear();
        let threshold = self.schedule.control.map(|(control, threshold)| {
            self.last = control.read(x);
            threshold
        });
        if threshold.is_none_or(|threshold| self.last >= threshold) {
            self.start(0.0);
        }
    }

    fn pulses(&self) -> impl Iterator<Item = &(f64, usize)> {
        self.planned.iter().chain(&self.begun)
    }

    pub(super) fn next_corner(&self, after: f64) -> f64 {
        let corners =
            self.pulses().flat_map(|(start, _)| self.strike.corners().map(move |t| start + t));
        corners.filter(|&at| at > after).fold(f64::INFINITY, f64::min)
    }

    pub(super) fn write(&self, time: f64, drives: &mut [f64]) {
        let outputs = self.schedule.first.len();
        let mut currents = vec![0.0; outputs];
        for &(start, output) in self.pulses() {
            currents[output] += self.schedule.first[output].1 * self.strike.value(time - start);
        }
        for (slot, current) in self.slots.iter().zip(&currents) {
            set(drives, *slot, *current);
        }
        if let Some(monitor) = self.slots.get(outputs) {
            set(drives, *monitor, currents[self.watched.clone()].iter().sum());
        }
    }

    /// The share of the step after which the control rises above its threshold.
    fn edge(&self, x: &[f64]) -> Option<f64> {
        let (control, threshold) = self.schedule.control?;
        crossing(self.last, control.read(x), threshold, false)
    }

    pub(super) fn inspect(&self, start: f64, time: f64, x: &[f64]) -> Option<f64> {
        let at = start + self.edge(x)? * (time - start);
        let first =
            self.schedule.first.iter().map(|(delay, _)| *delay).fold(f64::INFINITY, f64::min);
        let delay = first.max(super::pulse::SHORTEST);
        (at + delay < time).then_some(at + delay / 2.0)
    }

    pub(super) fn accept(&mut self, start: f64, time: f64, x: &[f64]) {
        if let Some(share) = self.edge(x) {
            self.start(start + share * (time - start));
        }
        self.last = self.schedule.control.map_or(0.0, |(control, _)| control.read(x));
        let (begun, mut planned): (Vec<_>, Vec<_>) =
            self.planned.iter().partition(|(start, _)| *start <= time);
        if let Some(period) = self.schedule.period {
            planned.extend(begun.iter().map(|&(start, output)| (start + period, output)));
        }
        self.planned = planned;
        self.begun.extend(begun);
        self.begun.retain(|(start, _)| time - start < self.strike.duration());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ohmic_base::Unknown;

    const STRIKE: Strike = Strike { current: 1e-3, rise: 20e-12, fall: 500e-12 };

    /// The peak and the charge that ngspice 47 gives for `inull=1m`.
    #[test]
    fn a_pulse_is_that_of_ngspice() {
        let peak = STRIKE.corners().map(|time| STRIKE.value(time)).fold(0.0, f64::max);
        assert!((peak - 0.839_505_861e-3).abs() < 1e-10, "{peak}");
        let charge: f64 = (0..10_000).map(|k| STRIKE.value(f64::from(k) * 1e-12) * 1e-12).sum();
        assert!((charge - 4.797_7e-13).abs() < 3e-16, "{charge}");
    }

    fn values(strikes: &Strikes, time: f64) -> Vec<f64> {
        let mut drives = [0.0; 3];
        strikes.write(time, &mut drives);
        drives.iter().map(|value| (value * 1e6).round()).collect()
    }

    #[test]
    fn pulses_go_round_and_start_again() {
        let control = Sense { plus: Unknown(1), minus: Unknown::GROUND };
        let schedule = Schedule {
            first: vec![(1e-9, 1.0), (6e-9, 0.5)],
            period: Some(10e-9),
            control: Some((control, 0.5)),
        };
        let slots = [0, 1, 2].map(DriveSlot).to_vec();
        let mut strikes = Strikes::new(STRIKE, schedule, slots, 1..2);
        strikes.begin(&[0.0, 0.0]);
        assert_eq!(strikes.next_corner(0.0), f64::INFINITY);
        // The control passes the threshold at 2 ns.
        assert_eq!(strikes.inspect(0.0, 4e-9, &[0.0, 1.0]), Some(2.5e-9));
        strikes.accept(0.0, 4e-9, &[0.0, 1.0]);
        assert!((strikes.next_corner(0.0) - 3e-9).abs() < 1e-20);
        assert_eq!(values(&strikes, 3.5e-9), [368.0, 0.0, 0.0]);
        assert_eq!(values(&strikes, 8.5e-9), [0.0, 184.0, 184.0]);
        strikes.accept(4e-9, 8.5e-9, &[0.0, 1.0]);
        assert_eq!(values(&strikes, 13.5e-9), [368.0, 0.0, 0.0]);
        // When it starts again, only pulses that have begun go on.
        strikes.accept(8.5e-9, 9e-9, &[0.0, 0.0]);
        strikes.accept(9e-9, 10e-9, &[0.0, 1.0]);
        assert_eq!(values(&strikes, 11e-9), [368.0, 1.0, 1.0]);
        assert_eq!(values(&strikes, 13.5e-9), [2.0, 0.0, 0.0]);
        assert_eq!(values(&strikes, 16e-9), [0.0, 184.0, 184.0]);
    }
}
