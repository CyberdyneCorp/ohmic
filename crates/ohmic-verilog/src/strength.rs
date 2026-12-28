//! Nets with several drivers, and the strengths of their levels.
//!
//! Chapter 7 of the standard puts all strengths on one scale, from the strongest 0 over `z` in the
//! middle to the strongest 1. A level with an ambiguous strength is a part of that scale: a
//! [`Span`]. [`Joined`] calculates 64 bits at once, and is exact if every unknown level is as
//! strong as a 0 as it is as a 1. Everything else goes bit by bit with spans.

use crate::bits::{Bit, Limb};
use crate::tree::{NetKind, Strength, Strengths};

/// The value and strength of the bits in one limb of a net, while drivers are joined to it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Joined {
    pub(crate) value: Limb,
    /// For each strength, the bits that somebody drives so strongly.
    pub(crate) strengths: [u64; Strength::ALL.len()],
    /// The bits that need spans.
    pub(crate) vague: u64,
}

impl Joined {
    /// What a net is without drivers.
    pub(crate) const fn new(kind: Option<NetKind>) -> Self {
        let mut strengths = [0; Strength::ALL.len()];
        let (level, strength) = match kind {
            Some(NetKind::Pulled(level)) => (level, Strength::Pull),
            Some(NetKind::Supply(level)) => (level, Strength::Supply),
            Some(NetKind::Stored(_)) => return Self { value: Limb::Z, strengths, vague: u64::MAX },
            _ => return Self { value: Limb::Z, strengths, vague: 0 },
        };
        strengths[strength as usize] = u64::MAX;
        let value = Limb { value: if level { u64::MAX } else { 0 }, unknown: 0 };
        Self { value, strengths, vague: 0 }
    }

    /// Adds a driver with its value in this limb; bits that it does not reach are `z`.
    pub(crate) fn join(&mut self, value: Limb, strengths: Strengths, kind: Option<NetKind>) {
        let open = value.unknown & !value.value;
        let x = value.unknown & value.value;
        let ones = value.value & !value.unknown;
        let zeros = !(open | x | ones);
        if strengths.one != strengths.zero {
            self.vague |= x;
        }
        for (bits, strength) in [(ones, strengths.one), (zeros, strengths.zero), (x, strengths.one)]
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

    /// Sets a bit to what a span says.
    pub(crate) fn set(&mut self, index: u32, span: Span) {
        let bit = 1 << index;
        let (value, unknown) = match span.bit() {
            Bit::Zero => (0, 0),
            Bit::One => (bit, 0),
            Bit::Open => (0, bit),
            Bit::Unknown => (bit, bit),
        };
        self.value = self.value.replaced(Limb { value, unknown }, bit);
        for (at, bits) in self.strengths.iter_mut().enumerate().skip(1) {
            *bits = if at == span.most() as usize { *bits | bit } else { *bits & !bit };
        }
    }
}

/// The weakest and the strongest level that a bit can have. Levels of 0 are negative, those of 1
/// positive, and their size is the place of the strength in [`Strength::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    low: i8,
    high: i8,
}

impl Span {
    pub(crate) const OPEN: Self = Self { low: 0, high: 0 };

    pub(crate) const fn new(bit: Bit, strengths: Strengths) -> Self {
        let (zero, one) = (strengths.zero as i8, strengths.one as i8);
        match bit {
            Bit::Zero => Self { low: -zero, high: -zero },
            Bit::One => Self { low: one, high: one },
            Bit::Unknown => Self { low: -zero, high: one },
            Bit::Open => Self::OPEN,
        }
    }

    /// What a net is without drivers. One that stores its value is open here.
    pub(crate) const fn of_net(kind: Option<NetKind>) -> Self {
        match kind {
            Some(NetKind::Pulled(level)) => Self::new(Bit::of(level), Strengths::PULL),
            Some(NetKind::Supply(level)) => Self::new(Bit::of(level), Strengths::SUPPLY),
            _ => Self::OPEN,
        }
    }

    /// Two drivers together: everything between the lowest and the highest result that a level of
    /// one and a level of the other can have.
    pub(crate) fn join(self, other: Self, kind: Option<NetKind>) -> Self {
        // The greater end counts, unless all of the other is a stronger 0.
        let highest = |a: i8, b: i8, zero_wins: bool| {
            let (most, least) = (a.max(b), a.min(b));
            let is_beaten = if zero_wins { least <= -most } else { least < -most };
            if most >= 0 && !(is_beaten && least < 0) { most } else { least }
        };
        Self {
            low: -highest(-self.low, -other.low, kind == Some(NetKind::Or)),
            high: highest(self.high, other.high, kind == Some(NetKind::And)),
        }
    }

    pub(crate) const fn bit(self) -> Bit {
        match (self.low, self.high) {
            (0, 0) => Bit::Open,
            (1.., _) => Bit::One,
            (_, ..=-1) => Bit::Zero,
            _ => Bit::Unknown,
        }
    }

    /// The strongest level in it.
    pub(crate) const fn most(self) -> Strength {
        let (low, high) = (self.low.unsigned_abs(), self.high.unsigned_abs());
        Strength::ALL[if low > high { low } else { high } as usize]
    }

    /// What a switch that conducts lets through.
    pub(crate) fn passed(self, is_resistive: bool) -> Self {
        let level = |end: i8| {
            let strength = Strength::ALL[end.unsigned_abs() as usize].passed(is_resistive);
            strength as i8 * end.signum()
        };
        Self { low: level(self.low), high: level(self.high) }
    }

    /// What a switch lets through that may conduct or not.
    pub(crate) fn perhaps(self) -> Self {
        Self { low: self.low.min(0), high: self.high.max(0) }
    }

    /// A span can be written as several drivers, each with one strength for one level. This is the
    /// value of one of them.
    pub(crate) fn share(self, level: bool, strength: Strength) -> Bit {
        let (low, high) = if level { (self.low, self.high) } else { (-self.high, -self.low) };
        let strength = strength as i8;
        if strength == low && low > 0 {
            Bit::of(level)
        } else if strength == high {
            Bit::Unknown
        } else {
            Bit::Open
        }
    }
}

/// As `%v` writes it.
impl std::fmt::Display for Span {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (low, high) = (self.low, self.high);
        let name = |end: i8| Strength::ALL[end.unsigned_abs() as usize].name();
        let digit = |end: i8| Strength::ALL[end.unsigned_abs() as usize].digit();
        match (low, high) {
            (0, 0) => out.write_str("HiZ"),
            (0, _) => write!(out, "{}H", name(high)),
            (_, 0) => write!(out, "{}L", name(low)),
            _ if low == high => write!(out, "{}{}", name(low), u8::from(low > 0)),
            _ if low == -high => write!(out, "{}X", name(high)),
            (1.., _) => write!(out, "{}{}1", digit(high), digit(low)),
            (_, ..=-1) => write!(out, "{}{}0", digit(low), digit(high)),
            _ => write!(out, "{}{}X", digit(low), digit(high)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All spans.
    fn spans() -> Vec<Span> {
        let most = Strength::ALL.len() as i8 - 1;
        (-most..=most).flat_map(|low| (low..=most).map(move |high| Span { low, high })).collect()
    }

    /// The rule for two levels without ambiguity.
    fn stronger(a: i8, b: i8, kind: Option<NetKind>) -> [i8; 2] {
        match a.abs().cmp(&b.abs()) {
            std::cmp::Ordering::Greater => [a; 2],
            std::cmp::Ordering::Less => [b; 2],
            std::cmp::Ordering::Equal => match kind {
                Some(NetKind::And) => [a.min(b); 2],
                Some(NetKind::Or) => [a.max(b); 2],
                _ => [a, b],
            },
        }
    }

    #[test]
    fn a_joined_span_has_all_results_of_its_levels() {
        for kind in [NetKind::Wire, NetKind::And, NetKind::Or].map(Some) {
            for a in spans() {
                for b in spans() {
                    let results: Vec<i8> = (a.low..=a.high)
                        .flat_map(|x| (b.low..=b.high).flat_map(move |y| stronger(x, y, kind)))
                        .collect();
                    let low = results.iter().copied().min().unwrap();
                    let high = results.iter().copied().max().unwrap();
                    assert_eq!(a.join(b, kind), Span { low, high }, "{kind:?} {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn the_shares_of_a_span_make_it_again() {
        for span in spans() {
            let mut joined = Span::OPEN;
            for strength in Strength::ALL.into_iter().skip(1) {
                for level in [false, true] {
                    let strengths = Strengths::only(level, strength);
                    let share = Span::new(span.share(level, strength), strengths);
                    joined = joined.join(share, None);
                }
            }
            assert_eq!(joined, span);
        }
    }

    #[test]
    fn limbs_and_spans_agree() {
        let bits = [Bit::Zero, Bit::One, Bit::Unknown, Bit::Open];
        let kinds = [NetKind::Wire, NetKind::And, NetKind::Or, NetKind::Pulled(true)];
        let strengths = [Strength::Weak, Strength::Pull, Strength::Strong];
        let limb = |bit| match bit {
            Bit::Zero => Limb::ZERO,
            Bit::One => Limb { value: 1, unknown: 0 },
            Bit::Unknown => Limb { value: 1, unknown: 1 },
            Bit::Open => Limb { value: 0, unknown: 1 },
        };
        let mut drivers = Vec::new();
        for bit in bits {
            for zero in strengths {
                drivers.extend(strengths.map(|one| (bit, Strengths { zero, one })));
            }
        }
        for kind in kinds.map(Some) {
            for (a, first) in &drivers {
                for (b, second) in &drivers {
                    let mut joined = Joined::new(kind);
                    joined.join(limb(*a), *first, kind);
                    joined.join(limb(*b), *second, kind);
                    if joined.vague & 1 == 1 {
                        continue;
                    }
                    let span = Span::of_net(kind).join(Span::new(*a, *first), kind);
                    let mut other = joined;
                    other.set(0, span.join(Span::new(*b, *second), kind));
                    assert_eq!(
                        joined.value.masked(1),
                        other.value.masked(1),
                        "{kind:?} {a:?} {b:?}"
                    );
                    assert_eq!(joined.strengths, other.strengths, "{kind:?} {a:?} {b:?}");
                }
            }
        }
    }
}
