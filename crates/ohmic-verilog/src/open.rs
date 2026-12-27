//! The two values of a net with a real number that are no numbers: `` `wrealZState ``, with which a
//! driver leaves the net to others, and `` `wrealXState `` for one that is not known. The manual
//! of Verilog-AMS has neither, but models in use have both. They are quiet NaNs of our own.

/// `` `wrealZState ``
pub(crate) const OPEN: f64 = f64::from_bits(0x7ff8_0000_0000_007a);
/// `` `wrealXState ``
pub(crate) const UNKNOWN: f64 = f64::from_bits(0x7ff8_0000_0000_0078);

pub(crate) const fn is_open(value: f64) -> bool {
    value.to_bits() == OPEN.to_bits()
}

pub(crate) const fn is_unknown(value: f64) -> bool {
    value.to_bits() == UNKNOWN.to_bits()
}

/// Whether two numbers are the same, or the same of the two values.
pub(crate) fn is_same(a: f64, b: f64) -> bool {
    a == b || (is_open(a) || is_unknown(a)) && a.to_bits() == b.to_bits()
}

/// Whether two numbers are known to differ.
pub(crate) fn differs(a: f64, b: f64) -> bool {
    a != b && !is_neither(a) && !is_neither(b)
}

pub(crate) const fn is_neither(value: f64) -> bool {
    is_open(value) || is_unknown(value)
}

/// The result of a calculation: nothing is known after one with either value.
pub(crate) fn calculated(result: f64, operands: [f64; 2]) -> f64 {
    // Processors keep the bits of a NaN, but not all in the same way.
    if result.is_nan() && operands.into_iter().any(is_neither) { UNKNOWN } else { result }
}
