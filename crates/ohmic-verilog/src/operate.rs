//! What the operators do with values. Nothing here depends on a design.

use std::cmp::Ordering;

use crate::bits::{Bit, Bits, Limb};
use crate::tree::{Binary, Unary};

pub(crate) fn unary(operator: Unary, value: Bits) -> Bits {
    match operator {
        Unary::Plus => value,
        Unary::Minus if value.is_known() => value.negated(),
        Unary::Minus => Bits::unknown(value.width()),
        Unary::Invert => value.not(),
        Unary::Not => Bits::truth(value.is_true().map(|is_true| !is_true)),
        Unary::And => Bits::truth(value.all()),
        Unary::Nand => Bits::truth(value.all().map(|all| !all)),
        Unary::Or => Bits::truth(value.is_true()),
        Unary::Nor => Bits::truth(value.is_true().map(|any| !any)),
        Unary::Xor => Bits::truth(value.odd()),
        Unary::Xnor => Bits::truth(value.odd().map(|odd| !odd)),
        Unary::Settle => value.settled(),
        Unary::Ones => Bits::number(crate::number::INTEGER, u64::from(value.ones())),
    }
}

/// The comparisons where some bits fit everything. They are rare, and stay out of the way of the
/// others.
#[inline(never)]
fn compare_with_holes(operator: Binary, a: &Bits, b: &Bits) -> Bits {
    match operator {
        Binary::Fits => Bits::truth(a.fits(b)),
        Binary::FitsNot => Bits::truth(a.fits(b).map(|fits| !fits)),
        _ => Bits::flag(a.matches(b, operator == Binary::Unknown)),
    }
}

/// Joins two values. `signed` is about both, except for shifts and powers, where it is about the
/// first one, and `counts_down` about the exponent.
#[inline(always)]
pub(crate) fn binary(operator: Binary, a: Bits, b: &Bits, signed: bool, counts_down: bool) -> Bits {
    match operator {
        Binary::Add => a.plus(b, false),
        Binary::Subtract if b.is_known() => a.minus(b),
        Binary::Subtract => Bits::unknown(a.width()),
        Binary::Multiply => a.times(b),
        Binary::Divide => a.over(b, signed, false),
        Binary::Remainder => a.over(b, signed, true),
        Binary::Power => a.power(b, (signed, counts_down)),
        Binary::And => a.and(b),
        Binary::Or => a.or(b),
        Binary::Xor => a.xor(b),
        Binary::Xnor => a.xor(b).not(),
        Binary::AndAlso => Bits::truth(both(a.is_true(), b.is_true())),
        Binary::OrElse => {
            let none = both(a.is_true().map(|a| !a), b.is_true().map(|b| !b));
            Bits::truth(none.map(|none| !none))
        }
        Binary::Equal => Bits::truth(a.equals(b)),
        Binary::NotEqual => Bits::truth(a.equals(b).map(|same| !same)),
        Binary::Same => Bits::flag(a == *b),
        Binary::NotSame => Bits::flag(a != *b),
        Binary::Fits | Binary::FitsNot | Binary::Open | Binary::Unknown => {
            compare_with_holes(operator, &a, b)
        }
        Binary::Less => ordered(&a, b, signed, Ordering::is_lt),
        Binary::LessEqual => ordered(&a, b, signed, Ordering::is_le),
        Binary::Greater => ordered(&a, b, signed, Ordering::is_gt),
        Binary::GreaterEqual => ordered(&a, b, signed, Ordering::is_ge),
        Binary::ShiftLeft => shift(&a, b, Bits::shifted_left),
        Binary::ShiftRight => shift(&a, b, |a, count| a.shifted_right(count, false)),
        Binary::ShiftRightSigned => shift(&a, b, |a, count| a.shifted_right(count, signed)),
    }
}

fn both(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

fn ordered(a: &Bits, b: &Bits, signed: bool, is_true: fn(Ordering) -> bool) -> Bits {
    let is_known = a.is_known() && b.is_known();
    Bits::truth(is_known.then(|| is_true(a.compare(b, signed))))
}

fn shift(a: &Bits, count: &Bits, shift: impl Fn(&Bits, u32) -> Bits) -> Bits {
    if !count.is_known() {
        return Bits::unknown(a.width());
    }
    let count = count.to_u64().and_then(|count| u32::try_from(count).ok()).unwrap_or(u32::MAX);
    shift(a, count)
}

/// The output of a buffer with an enable. If it may or may not drive, and has not the other level,
/// `level` is unknown.
pub(crate) fn switched(
    data: &Bits,
    enable: &Bits,
    active: bool,
    inverts: bool,
    level: bool,
) -> Bits {
    match enable.is_true() {
        Some(enable) if enable != active => Bits::filled(data.width(), Limb::Z),
        Some(_) if inverts => data.clone().not(),
        // A buffer does not pass `z` on.
        Some(_) => data.clone().not().not(),
        None if data.is_known() && data.is_true() == Some(level == inverts) => {
            Bits::filled(data.width(), Limb::Z)
        }
        None => Bits::unknown(data.width()),
    }
}

/// Whether going from one level to another is a rising or a falling edge.
pub(crate) const fn edges(from: Bit, to: Bit) -> (bool, bool) {
    let rises = matches!(
        (from, to),
        (Bit::Zero, Bit::One | Bit::Unknown | Bit::Open) | (Bit::Unknown | Bit::Open, Bit::One)
    );
    let falls = matches!(
        (from, to),
        (Bit::One, Bit::Zero | Bit::Unknown | Bit::Open) | (Bit::Unknown | Bit::Open, Bit::Zero)
    );
    (rises, falls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logic_with_one_known_side_may_be_known() {
        let (zero, one, x) = (Bits::flag(false), Bits::flag(true), Bits::unknown(1));
        let join = |operator, a: &Bits, b| binary(operator, a.clone(), b, false, false);
        assert_eq!(join(Binary::AndAlso, &x, &zero), zero);
        assert_eq!(join(Binary::AndAlso, &x, &one), x);
        assert_eq!(join(Binary::OrElse, &x, &one), one);
        assert_eq!(join(Binary::OrElse, &x, &zero), x);
        assert_eq!(join(Binary::Same, &x, &x), one);
        assert_eq!(join(Binary::Equal, &x, &x), x);
    }

    #[test]
    fn an_edge_leaves_or_reaches_a_level() {
        assert_eq!(edges(Bit::Zero, Bit::Open), (true, false));
        assert_eq!(edges(Bit::Unknown, Bit::One), (true, false));
        assert_eq!(edges(Bit::Unknown, Bit::Open), (false, false));
        assert_eq!(edges(Bit::Open, Bit::Zero), (false, true));
    }
}
