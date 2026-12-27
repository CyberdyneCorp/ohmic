//! The memory of all signals, with an undo for steps that are taken back.

use crate::bits::{Bit, Bits, LIMB, Limb, limbs, low_mask};
use crate::design::{Design, Fill, Signal};

#[derive(Clone, Debug, Default)]
pub(super) struct Store {
    limbs: Vec<Limb>,
    /// In which period each limb was kept last.
    kept_in: Vec<u32>,
    /// The present period, from one [`Store::commit`] to the next.
    period: u32,
    /// The limbs that have changed in this period, with their old values.
    kept: Vec<(u32, Limb)>,
}

/// The limbs of a signal that an assignment has changed: their numbers and old values. Almost
/// always it is one.
#[derive(Clone, Debug, Default)]
pub(super) struct Changed {
    first: Option<(u32, Limb)>,
    rest: Vec<(u32, Limb)>,
}

impl Changed {
    pub(super) const fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    fn push(&mut self, limb: u32, old: Limb) {
        if self.first.is_none() {
            self.first = Some((limb, old));
        } else {
            self.rest.push((limb, old));
        }
    }

    /// The old value of a bit, if its limb has changed.
    pub(super) fn before(&self, bit: u32) -> Option<Bit> {
        let mut all = self.first.iter().chain(&self.rest);
        let (_, limb) = all.find(|(limb, _)| *limb == bit / LIMB)?;
        let limb = Limb {
            value: limb.value >> (bit % LIMB) & 1,
            unknown: limb.unknown >> (bit % LIMB) & 1,
        };
        Some(Bits::from_limbs(1, [limb]).bit(0))
    }
}

const fn filling(fill: Fill) -> Limb {
    match fill {
        Fill::Zero => Limb::ZERO,
        Fill::One => Limb { value: u64::MAX, unknown: 0 },
        Fill::Unknown => Limb::X,
        Fill::Open => Limb::Z,
    }
}

impl Store {
    pub(super) fn new(design: &Design) -> Self {
        let mut store = Self { period: 1, ..Self::default() };
        store.extend(design, 0);
        store
    }

    /// Makes room for the signals from number `first` on, which are new.
    pub(super) fn extend(&mut self, design: &Design, first: usize) {
        self.limbs.resize(design.limbs, Limb::ZERO);
        self.kept_in.resize(design.limbs, 0);
        for signal in &design.signals[first..] {
            let (start, count) = (signal.limb as usize, limbs(signal.width));
            self.limbs[start..start + count].fill(filling(signal.fill));
            self.limbs[start + count - 1] =
                filling(signal.fill).masked(low_mask((signal.width - 1) % LIMB + 1));
        }
    }

    fn set(&mut self, at: usize, limb: Limb) {
        if self.kept_in[at] != self.period {
            self.kept_in[at] = self.period;
            self.kept.push((at as u32, self.limbs[at]));
        }
        self.limbs[at] = limb;
    }

    pub(super) fn commit(&mut self) {
        self.kept.clear();
        self.next_period();
    }

    pub(super) fn rollback(&mut self) {
        for (at, limb) in self.kept.drain(..) {
            self.limbs[at as usize] = limb;
        }
        self.next_period();
    }

    fn next_period(&mut self) {
        self.period = self.period.wrapping_add(1);
        if self.period == 0 {
            self.kept_in.fill(0);
            self.period = 1;
        }
    }

    pub(super) fn whole(&self, signal: &Signal) -> Bits {
        let start = signal.limb as usize;
        if signal.width <= LIMB {
            return Bits::one_limb(signal.width, self.limbs[start]);
        }
        Bits::from_limbs(
            signal.width,
            self.limbs[start..start + limbs(signal.width)].iter().copied(),
        )
    }

    pub(super) fn bit(&self, signal: &Signal, bit: u32) -> Bit {
        self.read(signal, bit, 1).bit(0)
    }

    /// `width` bits from `start` on, which must lie inside.
    pub(super) fn read(&self, signal: &Signal, start: u32, width: u32) -> Bits {
        let base = signal.limb as usize;
        let last = base + limbs(signal.width) - 1;
        let shift = start % LIMB;
        let part = |index: u32| {
            let at = base + (start / LIMB + index) as usize;
            let low = self.limbs[at];
            if shift == 0 {
                return low;
            }
            let high = if at < last { self.limbs[at + 1] } else { Limb::ZERO };
            Limb {
                value: low.value >> shift | high.value << (LIMB - shift),
                unknown: low.unknown >> shift | high.unknown << (LIMB - shift),
            }
        };
        if width <= LIMB {
            return Bits::one_limb(width, part(0));
        }
        Bits::from_limbs(width, (0..limbs(width) as u32).map(part))
    }

    /// Writes bits from `start` on, which must lie inside, and returns what has changed.
    pub(super) fn write(&mut self, signal: &Signal, start: u32, bits: &Bits) -> Changed {
        let mut changed = Changed::default();
        let base = signal.limb as usize;
        let mut done = 0;
        while done < bits.width() {
            let at = start + done;
            let shift = at % LIMB;
            let count = (LIMB - shift).min(bits.width() - done);
            let limb = bits.extract_limb(done);
            let limb = Limb { value: limb.value << shift, unknown: limb.unknown << shift };
            let index = base + (at / LIMB) as usize;
            let old = self.limbs[index];
            let new = old.replaced(limb, low_mask(count) << shift);
            if new != old {
                self.set(index, new);
                changed.push(at / LIMB, old);
            }
            done += count;
        }
        changed
    }

    /// The change from `x` to the present value, unless nothing has set the signal.
    pub(super) fn first_change(&self, signal: &Signal) -> Changed {
        let mut changed = Changed::default();
        for (index, limb) in self.whole(signal).iter().enumerate() {
            let width = (signal.width - index as u32 * LIMB).min(LIMB);
            let mask = low_mask(width);
            let is_untouched =
                [Fill::Unknown, Fill::Open].iter().any(|fill| filling(*fill).masked(mask) == limb);
            if !is_untouched {
                changed.push(index as u32, Limb::X.masked(mask));
            }
        }
        changed
    }

    /// The change from zero to the present value.
    pub(super) fn change_from_zero(&self, signal: &Signal) -> Changed {
        let mut changed = Changed::default();
        for (index, limb) in self.whole(signal).iter().enumerate() {
            if limb != Limb::ZERO {
                changed.push(index as u32, Limb::ZERO);
            }
        }
        changed
    }

    /// Gives a signal the value that it has without any assignment.
    pub(super) fn clear(&mut self, signal: &Signal) {
        let fill = Bits::filled(signal.width, filling(signal.fill));
        self.write(signal, 0, &fill);
    }
}
