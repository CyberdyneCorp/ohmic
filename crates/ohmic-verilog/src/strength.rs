//! Nets with several drivers.

use crate::bits::Limb;
use crate::tree::{NetKind, Strength, Strengths};

/// The value and strength of the bits in one limb of a net, while drivers are joined to it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Joined {
    pub(crate) value: Limb,
    /// For each strength, the bits that somebody drives so strongly.
    pub(crate) strengths: [u64; Strength::ALL.len()],
}

impl Joined {
    /// What a net is without drivers.
    pub(crate) const fn new(kind: Option<NetKind>) -> Self {
        let (level, strength) = match kind {
            Some(NetKind::Pulled(level)) => (level, Strength::Pull),
            Some(NetKind::Supply(level)) => (level, Strength::Supply),
            _ => return Self { value: Limb::Z, strengths: [0; Strength::ALL.len()] },
        };
        let mut strengths = [0; Strength::ALL.len()];
        strengths[strength as usize] = u64::MAX;
        let value = Limb { value: if level { u64::MAX } else { 0 }, unknown: 0 };
        Self { value, strengths }
    }

    /// Adds a driver with its value in this limb; bits that it does not reach are `z`.
    pub(crate) fn join(&mut self, value: Limb, strengths: Strengths, kind: Option<NetKind>) {
        // An unknown level may have either strength. The greater one leaves more unknown.
        let open = value.unknown & !value.value;
        let x = value.unknown & value.value;
        let ones = value.value & !value.unknown;
        let zeros = !(open | x | ones);
        for (bits, strength) in
            [(ones, strengths.one), (zeros, strengths.zero), (x, strengths.one.max(strengths.zero))]
        {
            if strength != Strength::Open {
                self.join_bits(value, bits, strength, kind);
            }
        }
    }

    fn join_bits(&mut self, value: Limb, bits: u64, strength: Strength, kind: Option<NetKind>) {
        let at = strength as usize;
        let stronger = self.strengths[at + 1..].iter().fold(0, |all, more| all | more);
        let equal = self.strengths[at] & !stronger;
        let resolved = match kind {
            Some(NetKind::And) => self.value.and(value),
            Some(NetKind::Or) => self.value.or(value),
            _ => self.value.resolved(value),
        };
        self.value = self.value.replaced(resolved, bits & equal);
        self.value = self.value.replaced(value, bits & !equal & !stronger);
        self.strengths[at] |= bits & !stronger;
        for weaker in &mut self.strengths[..at] {
            *weaker &= !(bits & !stronger);
        }
    }
}
