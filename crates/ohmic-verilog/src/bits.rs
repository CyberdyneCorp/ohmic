//! Vectors of four-state bits.

use std::cmp::Ordering;

/// Bits in one limb.
pub(crate) const LIMB: u32 = 64;

/// One bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bit {
    /// False.
    Zero,
    /// True.
    One,
    /// Unknown: `x`.
    Unknown,
    /// Not driven: `z`.
    Open,
}

impl Bit {
    pub(crate) const fn of(is_one: bool) -> Self {
        if is_one { Self::One } else { Self::Zero }
    }

    /// 64 times this bit.
    pub(crate) const fn limb(self) -> Limb {
        match self {
            Self::Zero => Limb::ZERO,
            Self::One => Limb { value: u64::MAX, unknown: 0 },
            Self::Unknown => Limb::X,
            Self::Open => Limb::Z,
        }
    }
}

/// 64 bits. A bit that is not known is `x` with a value of 1 and `z` with a value of 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Limb {
    pub(crate) value: u64,
    pub(crate) unknown: u64,
}

impl Limb {
    pub(crate) const ZERO: Self = Self { value: 0, unknown: 0 };
    pub(crate) const X: Self = Self { value: u64::MAX, unknown: u64::MAX };
    pub(crate) const Z: Self = Self { value: 0, unknown: u64::MAX };

    /// The bits of `mask` alone.
    pub(crate) const fn masked(self, mask: u64) -> Self {
        Self { value: self.value & mask, unknown: self.unknown & mask }
    }

    /// The bits of `mask` from `other`, the rest from this one.
    pub(crate) const fn replaced(self, other: Self, mask: u64) -> Self {
        Self {
            value: self.value & !mask | other.value & mask,
            unknown: self.unknown & !mask | other.unknown & mask,
        }
    }

    const fn ones(self) -> u64 {
        self.value & !self.unknown
    }

    const fn zeros(self) -> u64 {
        !self.value & !self.unknown
    }

    /// The bits that are 1 and those that are 0; the rest is unknown.
    const fn known(ones: u64, zeros: u64) -> Self {
        Self { value: !zeros, unknown: !(ones | zeros) }
    }

    const fn not(self) -> Self {
        Self::known(self.zeros(), self.ones())
    }

    pub(crate) const fn and(self, other: Self) -> Self {
        Self::known(self.ones() & other.ones(), self.zeros() | other.zeros())
    }

    pub(crate) const fn or(self, other: Self) -> Self {
        Self::known(self.ones() | other.ones(), self.zeros() & other.zeros())
    }

    const fn xor(self, other: Self) -> Self {
        let ones = self.ones() & other.zeros() | self.zeros() & other.ones();
        let zeros = self.ones() & other.ones() | self.zeros() & other.zeros();
        Self::known(ones, zeros)
    }

    /// What two drivers of the same strength make of a net.
    pub(crate) const fn resolved(self, other: Self) -> Self {
        let (open, others) = (self.unknown & !self.value, other.unknown & !other.value);
        let same = !(self.value ^ other.value) & !(self.unknown ^ other.unknown);
        // Where both drive different levels the bit is unknown.
        let clash = !(open | others | same);
        Self {
            value: open & other.value | !open & (self.value | clash),
            unknown: open & other.unknown | !open & (self.unknown | clash),
        }
    }
}

/// The lowest `count` bits.
pub(crate) const fn low_mask(count: u32) -> u64 {
    if count >= LIMB { u64::MAX } else { (1 << count) - 1 }
}

/// How many limbs hold so many bits.
pub(crate) const fn limbs(width: u32) -> usize {
    width.div_ceil(LIMB) as usize
}

/// A vector of at least one bit. Bits beyond the width are 0 inside. The first limb is stored
/// here, because almost all vectors have no other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bits {
    width: u32,
    first: Limb,
    rest: Vec<Limb>,
}

impl Bits {
    /// Every bit from the same bit of `limb`.
    pub(crate) fn filled(width: u32, limb: Limb) -> Self {
        let mut bits =
            Self { width, first: limb, rest: vec![limb; limbs(width).saturating_sub(1)] };
        bits.trim();
        bits
    }

    pub(crate) fn zero(width: u32) -> Self {
        Self::filled(width, Limb::ZERO)
    }

    pub(crate) fn unknown(width: u32) -> Self {
        Self::filled(width, Limb::X)
    }

    /// The lowest bits of a number.
    pub(crate) fn number(width: u32, value: u64) -> Self {
        let mut bits = Self::zero(width);
        bits.first.value = value;
        bits.trim();
        bits
    }

    /// A vector of at most 64 bits.
    pub(crate) const fn one_limb(width: u32, limb: Limb) -> Self {
        Self { width, first: limb.masked(low_mask(width)), rest: Vec::new() }
    }

    pub(crate) fn from_limbs(width: u32, limbs: impl IntoIterator<Item = Limb>) -> Self {
        let mut bits = Self::zero(width);
        for (own, limb) in bits.iter_mut().zip(limbs) {
            *own = limb;
        }
        bits.trim();
        bits
    }

    pub(crate) fn flag(is_one: bool) -> Self {
        Self::number(1, u64::from(is_one))
    }

    /// One bit that is unknown for `None`.
    pub(crate) fn truth(value: Option<bool>) -> Self {
        value.map_or_else(|| Self::unknown(1), Self::flag)
    }

    /// The text as a vector, eight bits for a character.
    pub(crate) fn text(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut bits = Self::zero((bytes.len().max(1) as u32).saturating_mul(8));
        for (index, byte) in bytes.iter().rev().enumerate() {
            let limb = bits.limb_mut(index / 8);
            limb.value |= u64::from(*byte) << (index % 8 * 8);
        }
        bits
    }

    /// The number of bits.
    pub(crate) const fn width(&self) -> u32 {
        self.width
    }

    pub(crate) fn limb(&self, index: usize) -> Limb {
        if index == 0 { self.first } else { self.rest[index - 1] }
    }

    fn limb_mut(&mut self, index: usize) -> &mut Limb {
        if index == 0 { &mut self.first } else { &mut self.rest[index - 1] }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = Limb> + Clone + '_ {
        std::iter::once(self.first).chain(self.rest.iter().copied())
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = &mut Limb> {
        std::iter::once(&mut self.first).chain(&mut self.rest)
    }

    /// Clears what lies beyond the width.
    fn trim(&mut self) {
        let mask = low_mask((self.width - 1) % LIMB + 1);
        let last = self.rest.last_mut().unwrap_or(&mut self.first);
        *last = last.masked(mask);
    }

    /// The bit at `index`, which is unknown beyond the width.
    pub(crate) fn bit(&self, index: u32) -> Bit {
        if index >= self.width {
            return Bit::Unknown;
        }
        let limb = self.limb((index / LIMB) as usize);
        let shift = index % LIMB;
        match (limb.value >> shift & 1, limb.unknown >> shift & 1) {
            (0, 0) => Bit::Zero,
            (1, 0) => Bit::One,
            (0, _) => Bit::Open,
            _ => Bit::Unknown,
        }
    }

    pub(crate) fn set_bit(&mut self, index: u32, bit: Bit) {
        let mask = 1 << (index % LIMB);
        let limb = match bit {
            Bit::Zero => Limb::ZERO,
            Bit::One => Limb { value: u64::MAX, unknown: 0 },
            Bit::Unknown => Limb::X,
            Bit::Open => Limb::Z,
        };
        let own = self.limb_mut((index / LIMB) as usize);
        *own = own.replaced(limb, mask);
    }

    /// `==?`: like [`Bits::equals`], but `x` and `z` on the right side fit everything.
    pub(crate) fn fits(&self, pattern: &Self) -> Option<bool> {
        let mut is_known = true;
        for (a, b) in self.iter().zip(pattern.iter()) {
            let known = !b.unknown;
            if (a.value ^ b.value) & known & !a.unknown != 0 {
                return Some(false);
            }
            is_known &= a.unknown & known == 0;
        }
        is_known.then_some(true)
    }

    /// How many bits are 1.
    pub(crate) fn ones(&self) -> u32 {
        self.iter().map(|limb| (limb.value & !limb.unknown).count_ones()).sum()
    }

    pub(crate) fn is_known(&self) -> bool {
        self.iter().all(|limb| limb.unknown == 0)
    }

    pub(crate) fn is_negative(&self) -> bool {
        self.bit(self.width - 1) == Bit::One
    }

    /// The number without sign, if it is known and fits.
    pub(crate) fn to_u64(&self) -> Option<u64> {
        let fits = self.rest.iter().all(|limb| *limb == Limb::ZERO);
        (fits && self.first.unknown == 0).then_some(self.first.value)
    }

    /// The number, if it is known and fits.
    pub(crate) fn to_i64(&self, signed: bool) -> Option<i64> {
        if !(signed && self.is_negative()) {
            return self.to_u64().and_then(|value| i64::try_from(value).ok());
        }
        let magnitude = self.negated().to_u64()?;
        0_i64.checked_sub_unsigned(magnitude)
    }

    /// The nearest real number, if every bit is known.
    pub(crate) fn to_f64(&self, signed: bool) -> Option<f64> {
        if !self.is_known() {
            return None;
        }
        if signed && self.is_negative() {
            return self.negated().to_f64(false).map(|value| -value);
        }
        let scale = 2_f64.powi(64);
        let limbs: Vec<Limb> = self.iter().collect();
        Some(limbs.iter().rev().fold(0.0, |sum, limb| sum * scale + limb.value as f64))
    }

    /// The same with 0 for each unknown bit, as the standard converts to real numbers.
    pub(crate) fn settled(&self) -> Self {
        let known = |limb: Limb| Limb { value: limb.value & !limb.unknown, unknown: 0 };
        Self::from_limbs(self.width(), self.iter().map(known))
    }

    /// The 64 bits of a real number.
    pub(crate) fn real(value: f64) -> Self {
        Self::number(64, value.to_bits())
    }

    /// The real number that the bits are, or 0 if one is not known.
    pub(crate) fn to_real(&self) -> f64 {
        self.to_u64().map_or(0.0, f64::from_bits)
    }

    /// A real number, rounded to the nearest whole one.
    pub(crate) fn from_f64(width: u32, value: f64) -> Self {
        let mut magnitude = value.abs().round();
        if !magnitude.is_finite() {
            return Self::unknown(width);
        }
        let mut parts = Vec::new();
        let scale = 2_f64.powi(64);
        while magnitude > 0.0 {
            parts.push(Limb { value: (magnitude % scale) as u64, unknown: 0 });
            magnitude = (magnitude / scale).floor();
        }
        let bits = Self::from_limbs(width, parts);
        if value < 0.0 { bits.negated() } else { bits }
    }

    /// Whether it counts as true, if that is known.
    pub(crate) fn is_true(&self) -> Option<bool> {
        if self.iter().any(|limb| limb.ones() != 0) {
            Some(true)
        } else {
            self.is_known().then_some(false)
        }
    }

    /// The same with another width. New bits are 0, or copies of the highest bit.
    pub(crate) fn resized(&self, width: u32, signed: bool) -> Self {
        let fill = if signed {
            match self.bit(self.width - 1) {
                Bit::Zero => Limb::ZERO,
                Bit::One => Limb { value: u64::MAX, unknown: 0 },
                Bit::Unknown => Limb::X,
                Bit::Open => Limb::Z,
            }
        } else {
            Limb::ZERO
        };
        if width <= LIMB && self.width <= LIMB {
            let limb = fill.replaced(self.first, low_mask(self.width));
            return Self { width, first: limb.masked(low_mask(width)), rest: Vec::new() };
        }
        let mut bits = Self::filled(width, fill);
        bits.insert(0, self);
        bits
    }

    /// Writes `part` at `offset`, as far as there is room.
    pub(crate) fn insert(&mut self, offset: u32, part: &Self) {
        let room = self.width.saturating_sub(offset).min(part.width);
        let mut done = 0;
        while done < room {
            let at = offset + done;
            let count = (LIMB - at % LIMB).min(room - done);
            let limb = part.extract_limb(done);
            let shifted =
                Limb { value: limb.value << (at % LIMB), unknown: limb.unknown << (at % LIMB) };
            let own = self.limb_mut((at / LIMB) as usize);
            *own = own.replaced(shifted, low_mask(count) << (at % LIMB));
            done += count;
        }
    }

    /// 64 bits from `offset` on, with 0 beyond the end.
    pub(crate) fn extract_limb(&self, offset: u32) -> Limb {
        let get = |index: usize| {
            if index < limbs(self.width) { self.limb(index) } else { Limb::ZERO }
        };
        let (index, shift) = ((offset / LIMB) as usize, offset % LIMB);
        let low = get(index);
        if shift == 0 {
            return low;
        }
        let high = get(index + 1);
        Limb {
            value: low.value >> shift | high.value << (LIMB - shift),
            unknown: low.unknown >> shift | high.unknown << (LIMB - shift),
        }
    }

    /// `width` bits from `offset` on, with 0 beyond the end.
    pub(crate) fn extract(&self, offset: u32, width: u32) -> Self {
        let parts = (0..limbs(width) as u32).map(|index| self.extract_limb(offset + index * LIMB));
        Self::from_limbs(width, parts)
    }

    fn map(mut self, change: impl Fn(Limb) -> Limb) -> Self {
        self.iter_mut().for_each(|limb| *limb = change(*limb));
        self.trim();
        self
    }

    /// Joins two vectors of the same width limb by limb.
    pub(crate) fn zip(mut self, other: &Self, join: impl Fn(Limb, Limb) -> Limb) -> Self {
        for (own, limb) in self.iter_mut().zip(other.iter()) {
            *own = join(*own, limb);
        }
        self.trim();
        self
    }

    pub(crate) fn not(self) -> Self {
        self.map(Limb::not)
    }

    pub(crate) fn and(self, other: &Self) -> Self {
        self.zip(other, Limb::and)
    }

    pub(crate) fn or(self, other: &Self) -> Self {
        self.zip(other, Limb::or)
    }

    pub(crate) fn xor(self, other: &Self) -> Self {
        self.zip(other, Limb::xor)
    }

    /// Whether all bits are 1.
    pub(crate) fn all(&self) -> Option<bool> {
        self.clone().not().is_true().map(|any_zero| !any_zero)
    }

    /// Whether an odd number of bits is 1.
    pub(crate) fn odd(&self) -> Option<bool> {
        self.is_known()
            .then(|| self.iter().map(|limb| limb.value.count_ones()).sum::<u32>() % 2 == 1)
    }

    /// The sum of two vectors of one width.
    pub(crate) fn plus(self, other: &Self, carry: bool) -> Self {
        if !(self.is_known() && other.is_known()) {
            return Self::unknown(self.width);
        }
        let mut sum = self;
        let mut carry = carry;
        for (own, limb) in sum.iter_mut().zip(other.iter()) {
            let (value, first) = own.value.overflowing_add(limb.value);
            let (value, second) = value.overflowing_add(u64::from(carry));
            own.value = value;
            carry = first || second;
        }
        sum.trim();
        sum
    }

    pub(crate) fn minus(self, other: &Self) -> Self {
        let other = other.clone().not();
        self.plus(&other, true)
    }

    pub(crate) fn negated(&self) -> Self {
        Self::zero(self.width).minus(self)
    }

    /// The lowest bits of the product of two vectors of one width.
    pub(crate) fn times(&self, other: &Self) -> Self {
        if !(self.is_known() && other.is_known()) {
            return Self::unknown(self.width);
        }
        if self.rest.is_empty() {
            return Self::number(self.width, self.first.value.wrapping_mul(other.first.value));
        }
        let count = limbs(self.width);
        let mut product = vec![0_u64; count];
        for (shift, limb) in self.iter().enumerate() {
            let mut carry = 0_u128;
            for (index, factor) in other.iter().take(count - shift).enumerate() {
                let place = &mut product[shift + index];
                carry += u128::from(limb.value) * u128::from(factor.value) + u128::from(*place);
                *place = carry as u64;
                carry >>= 64;
            }
        }
        Self::from_limbs(self.width, product.into_iter().map(|value| Limb { value, unknown: 0 }))
    }

    /// Quotient and remainder of numbers without sign, or nothing for a divisor of zero.
    fn divided(&self, divisor: &Self) -> Option<(Self, Self)> {
        if divisor.is_true() != Some(true) {
            return None;
        }
        if self.rest.is_empty() {
            let (a, b) = (self.first.value, divisor.first.value);
            return Some((Self::number(self.width, a / b), Self::number(self.width, a % b)));
        }
        // One bit more, as the remainder is doubled before it is compared.
        let wide = divisor.resized(self.width + 1, false);
        let mut rest = Self::zero(self.width + 1);
        let mut quotient = Self::zero(self.width);
        for index in (0..self.width).rev() {
            rest = rest.shifted_left(1);
            rest.set_bit(0, self.bit(index));
            if rest.compare(&wide, false) != Ordering::Less {
                rest = rest.minus(&wide);
                quotient.set_bit(index, Bit::One);
            }
        }
        Some((quotient, rest.resized(self.width, false)))
    }

    /// Quotient, or remainder with the sign of the dividend. Division by zero is unknown.
    pub(crate) fn over(&self, divisor: &Self, signed: bool, wants_rest: bool) -> Self {
        if !(self.is_known() && divisor.is_known()) {
            return Self::unknown(self.width);
        }
        let is_minus = |bits: &Self| signed && bits.is_negative();
        let magnitude = |bits: &Self| if is_minus(bits) { bits.negated() } else { bits.clone() };
        let Some((quotient, rest)) = magnitude(self).divided(&magnitude(divisor)) else {
            return Self::unknown(self.width);
        };
        let (result, negate) = if wants_rest {
            (rest, is_minus(self))
        } else {
            (quotient, is_minus(self) != is_minus(divisor))
        };
        if negate { result.negated() } else { result }
    }

    /// A power, with the special cases of table 5-6 of the standard.
    pub(crate) fn power(&self, exponent: &Self, signed: (bool, bool)) -> Self {
        if !(self.is_known() && exponent.is_known()) {
            return Self::unknown(self.width);
        }
        let one = Self::number(self.width, 1);
        if signed.1 && exponent.is_negative() {
            let is_minus_one = signed.0 && self.negated() == one && self.is_negative();
            return match self.is_true() {
                Some(true) if *self == one => one,
                Some(true) if is_minus_one && exponent.bit(0) == Bit::One => self.clone(),
                Some(true) if is_minus_one => one,
                Some(true) => Self::zero(self.width),
                _ => Self::unknown(self.width),
            };
        }
        let mut result = one;
        let mut square = self.clone();
        // Higher bits of the exponent have no effect: `a ** 2 ** n` is 0 or 1 in n bits.
        let used = exponent.width.min(self.width + 1);
        let last = (0..exponent.width).rev().find(|&index| exponent.bit(index) == Bit::One);
        let Some(last) = last else { return result };
        for index in 0..=last.min(used) {
            if exponent.bit(index) == Bit::One {
                result = result.times(&square);
            }
            square = square.times(&square);
        }
        let is_even = self.bit(0) == Bit::Zero;
        if is_even && last > used { Self::zero(self.width) } else { result }
    }

    pub(crate) fn shifted_left(&self, count: u32) -> Self {
        let mut bits = Self::zero(self.width);
        if count < self.width {
            bits.insert(count, self);
        }
        bits
    }

    /// Shifts to the right, and fills with 0 or the highest bit.
    pub(crate) fn shifted_right(&self, count: u32, signed: bool) -> Self {
        if count >= self.width {
            return self.extract(self.width - 1, 1).resized(self.width, signed).masked_if(signed);
        }
        self.extract(count, self.width - count).resized(self.width, signed)
    }

    fn masked_if(self, keep: bool) -> Self {
        if keep { self } else { Self::zero(self.width) }
    }

    /// Compares two known vectors of one width.
    pub(crate) fn compare(&self, other: &Self, signed: bool) -> Ordering {
        if signed && self.is_negative() != other.is_negative() {
            return if self.is_negative() { Ordering::Less } else { Ordering::Greater };
        }
        let count = limbs(self.width);
        let pairs = (0..count).rev().map(|index| (self.limb(index).value, other.limb(index).value));
        pairs.map(|(a, b)| a.cmp(&b)).find(|order| order.is_ne()).unwrap_or(Ordering::Equal)
    }

    /// Whether two vectors are equal, if the known bits tell.
    pub(crate) fn equals(&self, other: &Self) -> Option<bool> {
        self.clone().xor(other).is_true().map(|differs| !differs)
    }

    /// Whether two vectors agree in all bits, except those where one of them is `z`, or `x` as
    /// well.
    pub(crate) fn matches(&self, other: &Self, any_x: bool) -> bool {
        self.iter().zip(other.iter()).all(|(a, b)| {
            let open = |limb: Limb| if any_x { limb.unknown } else { limb.unknown & !limb.value };
            let differ = (a.value ^ b.value) | (a.unknown ^ b.unknown);
            differ & !(open(a) | open(b)) == 0
        })
    }

    /// What `cond ? a : b` is while the condition is unknown: the bits that are the same.
    pub(crate) fn merged(self, other: &Self) -> Self {
        self.zip(other, |a, b| {
            let same = !(a.value ^ b.value) & !(a.unknown | b.unknown);
            Limb::X.replaced(a, same)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vector from letters, the highest bit first.
    fn bits(text: &str) -> Bits {
        let mut bits = Bits::zero(text.len() as u32);
        for (index, letter) in text.chars().rev().enumerate() {
            let bit = match letter {
                '0' => Bit::Zero,
                '1' => Bit::One,
                'z' => Bit::Open,
                _ => Bit::Unknown,
            };
            bits.set_bit(index as u32, bit);
        }
        bits
    }

    #[test]
    fn logic_follows_the_tables_of_the_standard() {
        let (a, b) = (bits("00001111xxxxzzzz"), bits("01xz01xz01xz01xz"));
        assert_eq!(a.clone().and(&b), bits("000001xx0xxx0xxx").and(&bits("1111111111111111")));
        assert_eq!(a.clone().or(&b), bits("01xx1111x1xxx1xx"));
        assert_eq!(a.clone().xor(&b), bits("01xx10xxxxxxxxxx"));
        assert_eq!(a.zip(&b, Limb::resolved), bits("0xx0x1x1xxxx01xz"));
        assert_eq!(bits("01xz").not(), bits("10xx"));
    }

    #[test]
    fn wide_numbers_agree_with_those_of_the_machine() {
        let mut seed = 1_u128;
        let mut next = || {
            seed = seed.wrapping_mul(0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645).wrapping_add(1);
            seed ^ seed >> 77
        };
        let wide = |value: u128| {
            let limbs = [value as u64, (value >> 64) as u64];
            Bits::from_limbs(128, limbs.map(|value| Limb { value, unknown: 0 }))
        };
        for round in 0..200 {
            let (a, b) = (next(), next() >> (round % 120));
            assert_eq!(wide(a).plus(&wide(b), false), wide(a.wrapping_add(b)));
            assert_eq!(wide(a).minus(&wide(b)), wide(a.wrapping_sub(b)));
            assert_eq!(wide(a).times(&wide(b)), wide(a.wrapping_mul(b)));
            let b = b.max(1);
            assert_eq!(wide(a).over(&wide(b), false, false), wide(a / b));
            assert_eq!(wide(a).over(&wide(b), false, true), wide(a % b));
            let (sa, sb) = (a.cast_signed(), b.cast_signed());
            let quotient = sa.wrapping_div(sb).cast_unsigned();
            assert_eq!(wide(a).over(&wide(b), true, false), wide(quotient));
            assert_eq!(wide(a).compare(&wide(b), true), sa.cmp(&sb));
            let shift = round % 130;
            let shifted = a.checked_shr(shift).unwrap_or(0);
            assert_eq!(wide(a).shifted_right(shift, false), wide(shifted));
            let shifted = (sa >> shift.min(127)).cast_unsigned();
            assert_eq!(wide(a).shifted_right(shift, true), wide(shifted));
            assert_eq!(wide(a).shifted_left(shift), wide(a.checked_shl(shift).unwrap_or(0)));
            let power = a.wrapping_pow(round);
            let exponent = Bits::number(32, u64::from(round));
            assert_eq!(wide(a).power(&exponent, (false, false)), wide(power));
        }
    }

    #[test]
    fn powers_follow_the_table_of_special_cases() {
        let eight = |value: i8| Bits::number(8, u64::from(value.cast_unsigned()));
        let power = |a: i8, b: i8| eight(a).power(&eight(b), (true, true));
        for (a, b, expected) in [(1, -3, 1), (-1, -3, -1), (-1, -2, 1), (3, -1, 0), (-2, 3, -8)] {
            assert_eq!(power(a, b), eight(expected), "{a} ** {b}");
        }
        assert_eq!(power(0, -1), Bits::unknown(8));
        assert_eq!(power(0, 0), eight(1));
        let huge = Bits::zero(200).not();
        assert_eq!(Bits::number(16, 2).power(&huge, (false, false)), Bits::zero(16));
        assert_eq!(Bits::number(16, 0xffff).power(&huge, (false, false)), Bits::number(16, 0xffff));
    }

    #[test]
    fn real_numbers_are_rounded() {
        assert_eq!(Bits::from_f64(8, 2.5), Bits::number(8, 3));
        assert_eq!(Bits::from_f64(8, -1.4).to_i64(true), Some(-1));
        assert_eq!(Bits::from_f64(100, 2_f64.powi(80)).to_f64(false), Some(2_f64.powi(80)));
        assert_eq!(Bits::number(8, 255).to_f64(true), Some(-1.0));
        assert_eq!(Bits::from_f64(8, f64::NAN), Bits::unknown(8));
    }

    #[test]
    fn parts_can_lie_across_limbs() {
        let mut wide = Bits::zero(200);
        let part = Bits::number(70, 0xdead_beef_cafe_f00d).not();
        wide.insert(61, &part);
        assert_eq!(wide.extract(61, 70), part);
        assert_eq!(wide.extract(131, 69), Bits::zero(69));
        assert_eq!(wide.bit(60), Bit::Zero);
        assert_eq!(bits("1x").resized(4, true), bits("111x"));
        assert_eq!(bits("x1").resized(70, true).bit(69), Bit::Unknown);
    }

    #[test]
    fn patterns_match_where_they_have_no_wildcard() {
        assert!(bits("1zz0").matches(&bits("1010"), false));
        assert!(!bits("1x10").matches(&bits("1010"), false));
        assert!(bits("1x10").matches(&bits("1010"), true));
        assert_eq!(bits("0011").merged(&bits("0101")), bits("0xx1"));
    }
}
