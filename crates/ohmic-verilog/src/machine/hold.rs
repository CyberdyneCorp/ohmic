//! `force` and the procedural `assign`, by 9.3 of the standard.
//!
//! A signal that a module holds somewhere has two values behind the visible one: what drivers and
//! procedures give it, and what `assign` gives it. Masks say which bits are held.

use super::{Event, State};
use crate::bits::Bits;
use crate::design::{Design, Holding, SignalId, Target};

/// Takes the bits of `new` where the mask has ones, and those of `old` elsewhere.
fn mixed(old: &Bits, new: &Bits, mask: &Bits) -> Bits {
    let limbs = old.iter().zip(new.iter()).zip(mask.iter());
    Bits::from_limbs(old.width(), limbs.map(|((old, new), mask)| old.replaced(new, mask.value)))
}

fn ones(width: u32) -> Bits {
    Bits::zero(width).not()
}

impl State {
    /// An ordinary assignment to a signal that can be held.
    pub(super) fn write_beneath(
        &mut self,
        design: &Design,
        (signal, holding): (SignalId, &Holding),
        start: u32,
        bits: &Bits,
    ) {
        self.store.write(design.signal(holding.beneath), start, bits);
        let [forced, assigned] = [holding.forced, holding.assigned]
            .map(|mask| self.store.read(design.signal(mask), start, bits.width()));
        if forced.is_true() == Some(false) && assigned.is_true() == Some(false) {
            return self.change(design, signal, start, bits);
        }
        let present = self.store.read(design.signal(signal), start, bits.width());
        let bits = mixed(&mixed(bits, &present, &assigned), &present, &forced);
        self.change(design, signal, start, &bits);
    }

    /// Begins to hold signals. Whoever held them in the same way before stops.
    pub(super) fn begin_hold(&mut self, design: &Design, index: u32) {
        let hold = &design.holds[index as usize];
        for part in &hold.parts {
            let Some(holding) = &design.signal(part.signal).holding else { continue };
            self.end_holds(design, holding, hold.is_force, (part.start, part.width));
            let mask = if hold.is_force { holding.forced } else { holding.assigned };
            let all = ones(part.width);
            self.store.write(design.signal(mask), part.start, &all);
            self.store.write(design.signal(hold.mine), part.low, &all);
        }
        self.renew_hold(design, index);
    }

    /// Takes some bits from everybody who holds them.
    fn end_holds(
        &mut self,
        design: &Design,
        holding: &Holding,
        is_force: bool,
        (start, width): (u32, u32),
    ) {
        for (other, at) in &holding.holds {
            let hold = &design.holds[*other as usize];
            let part = &hold.parts[*at as usize];
            self.work += 1;
            let (first, last) =
                (start.max(part.start), (start + width).min(part.start + part.width));
            if hold.is_force == is_force && first < last {
                let low = part.low + first - part.start;
                self.store.write(design.signal(hold.mine), low, &Bits::zero(last - first));
            }
        }
    }

    /// Something in the value of a hold has changed.
    pub(super) fn queue_hold(&mut self, design: &Design, index: u32) {
        let mine = self.store.whole(design.signal(design.holds[index as usize].mine));
        let place = design.assigns.len() + index as usize;
        if mine.is_true() == Some(true) && !std::mem::replace(&mut self.queued[place], true) {
            self.active.push_back(Event::Hold(index));
        }
    }

    /// Calculates the value of a hold, and gives it to the bits that it still has.
    pub(super) fn renew_hold(&mut self, design: &Design, index: u32) {
        self.queued[design.assigns.len() + index as usize] = false;
        let hold = &design.holds[index as usize];
        self.count(design, 1, hold.place);
        let value = self.eval(design, hold.value);
        for part in &hold.parts {
            let Some(holding) = &design.signal(part.signal).holding else { continue };
            let (start, width) = (part.start, part.width);
            let mut mask = self.store.read(design.signal(hold.mine), part.low, width);
            let new = value.extract(part.low, width);
            if !hold.is_force {
                let assigned = design.signal(holding.given);
                let old = self.store.read(assigned, start, width);
                self.store.write(assigned, start, &mixed(&old, &new, &mask));
                let forced = self.store.read(design.signal(holding.forced), start, width);
                mask = mixed(&mask, &Bits::zero(width), &forced);
            }
            let old = self.store.read(design.signal(part.signal), start, width);
            self.change(design, part.signal, start, &mixed(&old, &new, &mask));
        }
    }

    /// `release` and `deassign`. A net goes back to what drives it, and a variable keeps its value
    /// unless an `assign` still holds it.
    pub(super) fn release_hold(&mut self, design: &Design, target: &Target, is_force: bool) {
        for part in &target.parts {
            let (Some(start), signal) = (part.fixed(), design.signal(part.signal)) else {
                continue;
            };
            let Some(holding) = &signal.holding else { continue };
            let width = part.width;
            self.end_holds(design, holding, is_force, (start, width));
            let mask = design.signal(if is_force { holding.forced } else { holding.assigned });
            let held = self.store.read(mask, start, width);
            self.store.write(mask, start, &Bits::zero(width));
            let beneath = design.signal(holding.beneath);
            let given = self.store.read(design.signal(holding.given), start, width);
            let old = self.store.read(beneath, start, width);
            if !is_force {
                self.store.write(beneath, start, &mixed(&old, &given, &held));
                continue;
            }
            let present = self.store.read(signal, start, width);
            if signal.net.is_none() {
                self.store.write(beneath, start, &mixed(&old, &present, &held));
            }
            let free = self.store.read(beneath, start, width);
            let assigned = self.store.read(design.signal(holding.assigned), start, width);
            let next = mixed(&present, &mixed(&free, &given, &assigned), &held);
            self.change(design, part.signal, start, &next);
        }
    }

    /// What drives a net or is assigned to a variable, whether somebody holds it or not.
    pub(super) fn beneath(
        &self,
        design: &Design,
        signal: SignalId,
        start: u32,
        width: u32,
    ) -> Bits {
        let known = design.signal(signal);
        let from = known.holding.as_ref().map_or(known, |holding| design.signal(holding.beneath));
        self.store.read(from, start, width)
    }

    /// The bits of a net that `force` holds, if there are any.
    pub(super) fn forced(&self, design: &Design, signal: SignalId) -> Option<Bits> {
        let holding = design.signal(signal).holding.as_ref()?;
        let forced = self.store.whole(design.signal(holding.forced));
        let is_held = forced.is_true() == Some(true);
        is_held.then_some(forced)
    }
}
