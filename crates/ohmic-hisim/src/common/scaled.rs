//! Parameters that depend on the size of the channel.
//!
//! The law is that of `hsm2set.c` of HiSIM2 2.8.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::Reader;

/// The inverses that size-dependent parameters are multiplied by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InverseSize {
    length: f64,
    width: f64,
}

impl InverseSize {
    /// Of the length and width of the gate in micrometres, each to the power
    /// that the card gives with `lbinn` and `wbinn`.
    pub(crate) fn new([length, width]: [f64; 2], [by_length, by_width]: [f64; 2]) -> Self {
        Self { length: length.powf(-by_length), width: width.powf(-by_width) }
    }
}

/// A parameter `x + lx / L + wx / W + px / (L W)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Scaled {
    /// The value for a large transistor.
    pub(crate) base: f64,
    by_length: f64,
    by_width: f64,
    by_area: f64,
}

impl Scaled {
    /// Reads the four parameters with these names.
    pub(crate) fn read(
        reader: &mut Reader<'_>,
        [base, by_length, by_width, by_area]: [&'static str; 4],
        default: f64,
    ) -> SimResult<Self> {
        Self::read_or(reader, [base, by_length, by_width, by_area], Self::fixed(default))
    }

    /// One that does not depend on the size.
    pub(crate) fn fixed(base: f64) -> Self {
        Self { base, by_length: 0.0, by_width: 0.0, by_area: 0.0 }
    }

    /// Reads the four parameters, each with that of `other` as its default.
    pub(crate) fn read_or(
        reader: &mut Reader<'_>,
        [base, by_length, by_width, by_area]: [&'static str; 4],
        other: Self,
    ) -> SimResult<Self> {
        Ok(Self {
            base: reader.or(&[base], other.base)?,
            by_length: reader.or(&[by_length], other.by_length)?,
            by_width: reader.or(&[by_width], other.by_width)?,
            by_area: reader.or(&[by_area], other.by_area)?,
        })
    }

    /// The value for a transistor of this size.
    pub(crate) fn at(&self, size: InverseSize) -> f64 {
        self.base
            + self.by_length * size.length
            + self.by_width * size.width
            + self.by_area * (size.length * size.width)
    }
}
