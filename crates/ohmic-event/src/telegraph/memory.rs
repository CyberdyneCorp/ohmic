//! What a line knows about its past, and the numbers this gives for a step.

use ohmic_base::{DriveSlot, Unknown};
use ohmic_device::Options;

use super::kernel::Kernel;
use super::law::Telegraph;
use super::tail::{Arrivals, Signals, Tail};
use super::track::{Tap, Track};
use super::{DRIVES, LineInstance};
use crate::bridge::Sense;

/// The numbers for a step. With the currents in volts, the line obeys
///
/// `v1 = start1 + own i1 + wave v2 + drop i2`
///
/// and the same with its ends exchanged. The slots have the order `start1`,
/// `start2`, `own`, `wave`, `drop`, where the last three are per ampere for
/// currents.
#[derive(Clone, Debug)]
pub(crate) struct Memory {
    law: Telegraph,
    kernel: Kernel,
    voltages: [Sense; 2],
    branches: [Unknown; 2],
    /// Voltage and current at each end, from `ic`.
    given: Option<[f64; 4]>,
    slots: [DriveSlot; DRIVES],
    tolerances: [f64; 2],
    /// The signals at the start. What follows counts from there.
    rest: Signals,
    /// The voltage that would arrive at each end if nothing changed.
    steady: [f64; 2],
    track: Track,
    tail: Option<Tail>,
}

impl Memory {
    pub(super) fn new(
        law: Telegraph,
        instance: &LineInstance,
        branches: [Unknown; 2],
        slots: [DriveSlot; DRIVES],
        options: &Options,
    ) -> Self {
        let kernel = Kernel::new(&law);
        let [a, b, c, d] = instance.nodes;
        let tolerances = [options.reltol, options.vntol];
        Self {
            law,
            voltages: [Sense { plus: a, minus: b }, Sense { plus: c, minus: d }],
            branches,
            given: instance.start,
            slots,
            tolerances,
            rest: [0.0; 4],
            steady: [0.0; 2],
            track: Track::new(kernel.delay, kernel.front, tolerances[0], tolerances[1]),
            tail: None,
            kernel,
        }
    }

    pub(super) const fn slots(&self) -> [DriveSlot; DRIVES] {
        self.slots
    }

    fn signals(&self, x: &[f64]) -> Signals {
        let [v1, v2] = self.voltages.map(|voltage| voltage.read(x));
        let [i1, i2] = self.branches.map(|branch| self.kernel.unit * x[branch.index()]);
        [v1, v2, i1, i2]
    }

    fn deviation(&self, x: &[f64]) -> Signals {
        let signals = self.signals(x);
        std::array::from_fn(|k| signals[k] - self.rest[k])
    }

    /// Starts with a past in which both ends were always as they are now.
    pub(crate) fn begin(&mut self, x: &[f64], uic: bool) {
        let unit = self.kernel.unit;
        self.rest = match self.given.filter(|_| uic) {
            Some([v1, i1, v2, i2]) => [v1, v2, unit * i1, unit * i2],
            None => self.signals(x),
        };
        let [v1, v2, i1, i2] = self.rest;
        self.steady = self.law.steady([v1, v2], [i1 / unit, i2 / unit]);
        let [reltol, vntol] = self.tolerances;
        self.track = Track::new(self.kernel.delay, self.kernel.front, reltol, vntol);
        self.tail = (!self.kernel.is_sharp()).then(|| Tail::new(self.kernel));
    }

    pub(crate) fn next_corner(&self, after: f64) -> f64 {
        self.track.next_corner(after)
    }

    /// Sets the numbers for a step that ends at `time`.
    pub(crate) fn write(&self, time: f64, drives: &mut [f64]) {
        if time <= 0.0 {
            return;
        }
        let Tap { known, share } = self.track.tap(time);
        let tail = self.tail.as_ref().map_or_else(Arrivals::default, |tail| tail.arrivals(time));
        let own = self.kernel.direct + tail.own;
        let [wave, drop] = tail.far.map(|far| far + share);
        let start = |end: usize| {
            let rest =
                own * self.rest[2 + end] + wave * self.rest[1 - end] + drop * self.rest[3 - end];
            self.steady[end] + known[end] + tail.known[end] - rest
        };
        let unit = self.kernel.unit;
        let numbers = [start(0), start(1), own * unit, wave, drop * unit];
        for (slot, number) in self.slots.iter().zip(numbers) {
            drives[slot.index()] = number;
        }
    }

    pub(crate) fn inspect(&self, time: f64, x: &[f64]) -> Option<f64> {
        self.track.inspect(time, self.deviation(x))
    }

    pub(crate) const fn longest_step(&self) -> f64 {
        self.track.longest_step()
    }

    pub(crate) fn accept(&mut self, time: f64, x: &[f64], corner: bool) {
        let signals = self.deviation(x);
        self.track.accept(time, signals, corner);
        if let Some(tail) = &mut self.tail {
            tail.accept(time, signals);
        }
    }
}
