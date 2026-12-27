//! Continuous assignments, nets with their drivers, and pins.

use std::ops::Range;

use super::{Event, Input, Output, State};
use ohmic_veriloga::Place;

use crate::bits::{Bit, Bits, LIMB, Limb, low_mask};
use crate::design::{AssignId, Delays, Design, DriverId, Port, SignalId};
use crate::open;
use crate::strength::Joined;
use crate::tree::{NetKind, Strength};

impl State {
    pub(super) fn run_assign(&mut self, design: &Design, id: AssignId) {
        let assign = &design.assigns[id.index()];
        self.count(design, 1, assign.place);
        let value = self.eval(design, assign.value);
        let Some((delays, pending, count)) = &assign.delays else {
            return self.drive_all(design, id, &value);
        };
        // The value that is on its way, or has arrived.
        if self.store.whole(design.signal(*pending)) == value {
            return;
        }
        self.store.write(design.signal(*pending), 0, &value);
        let count = design.signal(*count);
        let number = self.store.whole(count).to_u64().unwrap_or(0).wrapping_add(1);
        self.store.write(count, 0, &Bits::number(64, number));
        let present = self.driven(design, id, value.width());
        if present != value {
            let ticks = self.delay_between(design, delays, &present, &value);
            self.schedule(ticks, Event::Drive(id, number), assign.place);
        }
    }

    /// Until the first value of a delayed assignment arrives, its net is `x`.
    pub(super) fn delayed_nets(&mut self, design: &Design) {
        for (index, assign) in design.assigns.iter().enumerate() {
            let first =
                assign.drivers.first().map(|(driver, _)| design.drivers[driver.index()].net);
            let is_number = first.is_some_and(|net| design.signal(net).net == Some(NetKind::Real));
            // A net with a real number stays 0.
            if assign.delays.is_some() && !is_number {
                let unknown = Bits::unknown(design.expr(assign.value).width);
                self.drive_all(design, AssignId(index as u32), &unknown);
            }
        }
    }

    /// The delay for a change: that of the edge for one bit. A vector rises unless all of it goes to
    /// 0 or stops to drive.
    fn delay_between(&mut self, design: &Design, delays: &Delays, from: &Bits, to: &Bits) -> u64 {
        let rise = self.ticks(design, delays.rise);
        let fall = self.ticks(design, delays.fall);
        let off = delays.off.map_or(rise.min(fall), |off| self.ticks(design, off));
        if to.iter().all(|limb| limb == Limb::ZERO) {
            return fall;
        }
        let open = Bits::filled(to.width(), Limb::Z);
        if *to == open {
            return off;
        }
        if from.width() == 1 && to.bit(0) == Bit::Unknown {
            return rise.min(fall).min(off);
        }
        rise
    }

    /// The value of a delayed assignment arrives.
    pub(super) fn arrive(&mut self, design: &Design, id: AssignId, number: u64) {
        if let Some((_, pending, count)) = &design.assigns[id.index()].delays
            && self.store.whole(design.signal(*count)).to_u64() == Some(number)
        {
            let value = self.store.whole(design.signal(*pending));
            self.drive_all(design, id, &value);
        }
    }

    /// What an assignment drives at present.
    fn driven(&self, design: &Design, id: AssignId, width: u32) -> Bits {
        let mut bits = Bits::zero(width);
        for (driver, low) in &design.assigns[id.index()].drivers {
            let driver = &design.drivers[driver.index()];
            let part = match driver.own {
                Some(own) => self.store.whole(design.signal(own)),
                None => self.store.read(design.signal(driver.net), driver.start, driver.width),
            };
            bits.insert(*low, &part);
        }
        bits
    }

    pub(super) fn drive_all(&mut self, design: &Design, id: AssignId, value: &Bits) {
        for (driver, low) in &design.assigns[id.index()].drivers {
            let width = design.drivers[driver.index()].width;
            if width == value.width() {
                self.drive(design, *driver, value);
            } else {
                self.drive(design, *driver, &value.extract(*low, width));
            }
        }
    }

    fn drive(&mut self, design: &Design, id: DriverId, bits: &Bits) {
        let driver = &design.drivers[id.index()];
        let Some(own) = driver.own else {
            return self.write(design, driver.net, driver.start, bits);
        };
        let net = design.signal(driver.net);
        if net.net == Some(NetKind::Real) {
            if !self.store.write(design.signal(own), 0, bits).is_empty() {
                let numbers = driver.start..driver.start + driver.width;
                self.work += net.rivals.len() as u64 * u64::from(driver.width / LIMB);
                let (bits, second) = self.taken_turns(design, driver.net, numbers);
                if second.is_some() {
                    self.disputed.push(driver.net);
                }
                self.write(design, driver.net, driver.start, &bits);
            }
            return;
        }
        if !self.store.write(design.signal(own), 0, bits).is_empty() {
            let joined = self.joined(design, driver.net, false);
            self.work += joined.len() as u64 * design.signal(driver.net).rivals.len() as u64;
            let width = design.signal(driver.net).width;
            let bits = Bits::from_limbs(width, joined.into_iter().map(|joined| joined.value));
            self.write(design, driver.net, 0, &bits);
        }
    }

    /// Some numbers of a net whose drivers take turns, and the place of a driver that gives a
    /// number while another one does. Without a number the net is open, and with two unknown.
    fn taken_turns(
        &self,
        design: &Design,
        net: SignalId,
        range: Range<u32>,
    ) -> (Bits, Option<Place>) {
        let signal = design.signal(net);
        let mut bits = self.store.read(signal, range.start, range.end - range.start);
        let mut second = None;
        for start in range.clone().step_by(LIMB as usize) {
            let mut found = None;
            for id in &signal.rivals {
                let driver = &design.drivers[id.index()];
                let is_here = (driver.start..driver.start + driver.width).contains(&start);
                let Some(own) = driver.own.filter(|_| is_here) else { continue };
                // A driver that has given nothing yet has unknown bits.
                let value = self.store.read(design.signal(own), start - driver.start, LIMB);
                let value = value.to_u64().map_or(open::OPEN, f64::from_bits);
                if open::is_open(value) {
                    found = found.or(Some(open::OPEN));
                } else if found.is_none_or(open::is_open) {
                    found = Some(value);
                } else {
                    found = Some(open::UNKNOWN);
                    second = second.or(Some(driver.place));
                }
            }
            if let Some(value) = found {
                bits.insert(start - range.start, &Bits::real(value));
            }
        }
        (bits, second)
    }

    /// At the end of a point of time every net with a real number has one driver.
    pub(super) fn check_drivers(&mut self, design: &Design) {
        let mut disputed = std::mem::take(&mut self.disputed);
        disputed.sort_unstable();
        disputed.dedup();
        for net in disputed {
            let all = 0..design.signal(net).width;
            if let (_, Some(place)) = self.taken_turns(design, net, all) {
                let message =
                    "two drivers give a net with a real number its value at the same time";
                self.fail(message, place);
            }
        }
    }

    /// What the drivers of a net make together, perhaps without those outside of the module.
    fn joined(&self, design: &Design, net: SignalId, inside: bool) -> Vec<Joined> {
        let signal = design.signal(net);
        let mut joined = vec![Joined::new(signal.net); crate::bits::limbs(signal.width)];
        for id in &signal.rivals {
            let driver = &design.drivers[id.index()];
            let Some(own) = driver.own.filter(|_| !(inside && driver.is_outside)) else { continue };
            let mut bits = Bits::filled(signal.width, Limb::Z);
            bits.insert(driver.start, &self.store.whole(design.signal(own)));
            for (joined, limb) in joined.iter_mut().zip(bits.iter()) {
                joined.join(limb, driver.strengths, signal.net);
            }
        }
        joined
    }

    /// Sets what comes from outside.
    pub(super) fn set_inputs(&mut self, design: &Design, inputs: &[Input]) {
        let mut rest = inputs;
        for port in &design.ports {
            let (pins, others) = rest.split_at(rest.len().min(port.pins() as usize));
            rest = others;
            if port.is_real {
                let numbers = pins.iter().map(|input| match input {
                    Input::Number(value) => Limb { value: value.to_bits(), unknown: 0 },
                    Input::Level { .. } => Limb::ZERO,
                });
                for driver in &port.inputs {
                    self.drive(design, *driver, &Bits::from_limbs(port.width, numbers.clone()));
                }
                continue;
            }
            for (index, driver) in port.inputs.iter().enumerate() {
                let mut bits = Bits::filled(port.width, Limb::Z);
                for (bit, input) in pins.iter().rev().enumerate() {
                    let Input::Level { bit: level, is_weak } = *input else { continue };
                    // A port that only reads has one driver, which takes everything.
                    if port.inputs.len() == 1 || is_weak == (index == 1) {
                        bits.set_bit(bit as u32, level);
                    }
                }
                self.drive(design, *driver, &bits);
            }
        }
    }

    pub(super) fn outputs(&self, design: &Design, port: &Port, outputs: &mut Vec<Output>) {
        let signal = design.signal(port.signal);
        if port.is_real {
            let bits = self.store.read(signal, port.start, port.width);
            outputs.extend(bits.iter().map(|limb| {
                let value =
                    if limb.unknown == 0 { f64::from_bits(limb.value) } else { open::UNKNOWN };
                Output::Number(value)
            }));
            return;
        }
        if signal.rivals.is_empty() {
            let bits = self.store.read(signal, port.start, port.width);
            outputs.extend((0..port.width).rev().map(|index| {
                let bit = bits.bit(index);
                let strength = if bit == Bit::Open { Strength::Open } else { Strength::Strong };
                Output::Level { bit, strength }
            }));
            return;
        }
        let joined = self.joined(design, port.signal, true);
        outputs.extend((0..port.width).rev().map(|index| {
            let index = port.start + index;
            let limb = &joined[(index / crate::bits::LIMB) as usize];
            limb.bit(index % crate::bits::LIMB)
        }));
    }
}

impl Joined {
    fn bit(&self, index: u32) -> Output {
        let bit = Bits::from_limbs(
            1,
            [Limb { value: self.value.value >> index, unknown: self.value.unknown >> index }
                .masked(low_mask(1))],
        )
        .bit(0);
        let levels = Strength::ALL;
        let found =
            levels.into_iter().zip(self.strengths).rev().find(|(_, bits)| bits >> index & 1 == 1);
        Output::Level { bit, strength: found.map_or(Strength::Open, |(strength, _)| strength) }
    }
}
