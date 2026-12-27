//! What a line knows about its past, and the numbers this gives for a step.

use ohmic_base::DriveSlot;
use ohmic_device::Options;

use super::DRIVES;
use super::kernel::Kernel;
use super::law::Telegraph;
use super::lumps::Lumps;
use super::tail::{Arrivals, Signals, Tail};
use super::track::{Tap, Track};
use super::wiring::Probe;

/// The past of a line or of a part of it.
#[derive(Clone, Debug)]
pub(crate) enum Memory {
    Waves(Box<Waves>),
    Lumps(Lumps),
}

impl Memory {
    /// Starts with a past in which nothing has changed.
    pub(crate) fn begin(&mut self, x: &[f64], uic: bool) {
        match self {
            Self::Waves(waves) => waves.begin(x, uic),
            Self::Lumps(lumps) => lumps.begin(x),
        }
    }

    pub(crate) fn next_corner(&self, after: f64) -> f64 {
        match self {
            Self::Waves(waves) => waves.next_corner(after),
            Self::Lumps(_) => f64::INFINITY,
        }
    }

    /// Sets the numbers for a step that ends at `time`.
    pub(crate) fn write(&self, time: f64, drives: &mut [f64]) {
        match self {
            Self::Waves(waves) => waves.write(time, drives),
            Self::Lumps(lumps) => lumps.write(time, drives),
        }
    }

    /// An earlier end for a step that is too long. What the lumps read are
    /// signals of the waves, which look after them.
    pub(crate) fn inspect(&self, time: f64, x: &[f64]) -> Option<f64> {
        match self {
            Self::Waves(waves) => waves.inspect(time, x),
            Self::Lumps(_) => None,
        }
    }

    pub(crate) fn longest_step(&self) -> f64 {
        match self {
            Self::Waves(waves) => waves.longest_step(),
            Self::Lumps(_) => f64::INFINITY,
        }
    }

    pub(crate) fn accept(&mut self, time: f64, x: &[f64], corner: bool) {
        match self {
            Self::Waves(waves) => waves.accept(time, x, corner),
            Self::Lumps(lumps) => lumps.accept(time, x),
        }
    }
}

/// The numbers for a step. With the currents in volts, the line obeys
///
/// `v1 = start1 + own i1 + wave v2 + drop i2`
///
/// and the same with its ends exchanged. The slots of a section have the order
/// `start1`, `start2`, `own`, `wave`, `drop`, where the last three are per ampere
/// for currents.
#[derive(Clone, Debug)]
pub(crate) struct Waves {
    law: Telegraph,
    kernel: Kernel,
    tolerances: [f64; 2],
    /// Equal pieces of a line in a row, or the whole line.
    sections: Vec<Section>,
    tail: Option<Tail>,
}

#[derive(Clone, Debug)]
struct Section {
    /// Where to read both voltages, then both currents.
    probes: [Probe; 4],
    /// Voltage and current at each end, from `ic`.
    given: Option<[f64; 4]>,
    slots: [DriveSlot; DRIVES],
    /// The signals at the start. What follows counts from there.
    rest: Signals,
    /// The voltage that would arrive at each end if nothing changed.
    steady: [f64; 2],
    track: Track,
}

impl Section {
    fn signals(&self, unit: f64, x: &[f64]) -> Signals {
        let [v1, v2, i1, i2] = &self.probes;
        [v1.read(x), v2.read(x), unit * i1.read(x), unit * i2.read(x)]
    }

    fn deviation(&self, unit: f64, x: &[f64]) -> Signals {
        let signals = self.signals(unit, x);
        std::array::from_fn(|k| signals[k] - self.rest[k])
    }
}

impl Waves {
    /// The past of pieces that are made of `law`, without any yet.
    pub(super) fn new(law: Telegraph, options: &Options) -> Self {
        let tolerances = [options.reltol, options.vntol];
        Self { kernel: Kernel::new(&law), law, tolerances, sections: Vec::new(), tail: None }
    }

    pub(super) fn add(
        &mut self,
        probes: [Probe; 4],
        given: Option<[f64; 4]>,
        slots: [DriveSlot; DRIVES],
    ) {
        let track = self.new_track();
        let section = Section { probes, given, slots, rest: [0.0; 4], steady: [0.0; 2], track };
        self.sections.push(section);
    }

    fn new_track(&self) -> Track {
        let [reltol, vntol] = self.tolerances;
        Track::new(&self.kernel, reltol, vntol)
    }

    /// Starts with a past in which both ends were always as they are now.
    fn begin(&mut self, x: &[f64], uic: bool) {
        let unit = self.kernel.unit;
        let track = self.new_track();
        for section in &mut self.sections {
            section.rest = match section.given.filter(|_| uic) {
                Some([v1, i1, v2, i2]) => [v1, v2, unit * i1, unit * i2],
                None => section.signals(unit, x),
            };
            let [v1, v2, i1, i2] = section.rest;
            section.steady = self.law.steady([v1, v2], [i1 / unit, i2 / unit]);
            section.track = track.clone();
        }
        let tail = || Tail::new(self.kernel.clone(), self.sections.len());
        self.tail = (!self.kernel.is_sharp()).then(tail);
    }

    fn next_corner(&self, after: f64) -> f64 {
        let corners = self.sections.iter().map(|section| section.track.next_corner(after));
        corners.fold(f64::INFINITY, f64::min)
    }

    /// Sets the numbers for a step that ends at `time`.
    fn write(&self, time: f64, drives: &mut [f64]) {
        if time <= 0.0 {
            return;
        }
        let arrivals =
            self.tail.as_ref().map_or_else(Arrivals::default, |tail| tail.arrivals(time));
        let (own, unit) = (self.kernel.direct + arrivals.own, self.kernel.unit);
        for (index, section) in self.sections.iter().enumerate() {
            let (tail, far) = arrivals.of_section(index, &section.track.next_arch(time));
            let Tap { known, share } = section.track.tap(time);
            let [wave, drop] = far.map(|far| far + share);
            let rest = &section.rest;
            let start = |end: usize| {
                let rest = own * rest[2 + end] + wave * rest[1 - end] + drop * rest[3 - end];
                section.steady[end] + known[end] + tail[end] - rest
            };
            let numbers = [start(0), start(1), own * unit, wave, drop * unit];
            for (slot, number) in section.slots.iter().zip(numbers) {
                drives[slot.index()] = number;
            }
        }
    }

    fn inspect(&self, time: f64, x: &[f64]) -> Option<f64> {
        let unit = self.kernel.unit;
        let ends = self
            .sections
            .iter()
            .filter_map(|section| section.track.inspect(time, section.deviation(unit, x)));
        ends.reduce(f64::min)
    }

    fn longest_step(&self) -> f64 {
        let steps = self.sections.iter().map(|section| section.track.longest_step());
        steps.fold(f64::INFINITY, f64::min)
    }

    fn accept(&mut self, time: f64, x: &[f64], corner: bool) {
        let unit = self.kernel.unit;
        let signals = self.sections.iter_mut().map(|section| {
            let signals = section.deviation(unit, x);
            section.track.accept(time, signals, corner);
            signals
        });
        let signals = signals.collect();
        if let Some(tail) = &mut self.tail {
            let arches: Vec<_> =
                self.sections.iter().map(|section| section.track.arches()).collect();
            tail.accept(time, signals, &arches);
        }
    }
}
