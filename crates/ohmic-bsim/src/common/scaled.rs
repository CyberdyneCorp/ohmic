//! Parameters that depend on the size of the channel.
//!
//! The law is that of `b3temp.c` of BSIM3 3.3.0 and `b4temp.c` of BSIM4 4.8.3
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::Reader;

/// The four names of a parameter that scales: `names_of!("cit")` is
/// `["cit", "lcit", "wcit", "pcit"]`.
macro_rules! names_of {
    ($name:literal) => {
        [$name, concat!("l", $name), concat!("w", $name), concat!("p", $name)]
    };
}
pub(crate) use names_of;

/// The inverses that size-dependent parameters are multiplied by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InverseSize {
    length: f64,
    width: f64,
}

impl InverseSize {
    /// Of the effective length and width in metres. With `micrometres`, which
    /// is `binunit=1`, the card gives its dependences for sizes in those.
    pub(crate) fn new(length: f64, width: f64, micrometres: bool) -> Self {
        let unit = if micrometres { 1e-6 } else { 1.0 };
        Self { length: unit / length, width: unit / width }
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
    /// Reads the parameters with the names of [`names_of`].
    pub(crate) fn read(
        reader: &mut Reader<'_>,
        names: [&'static str; 4],
        default: f64,
    ) -> SimResult<Self> {
        Self::read_any(reader, names.map(|name| [name]), default)
    }

    /// The same for a parameter with other names. The last one written counts.
    pub(crate) fn read_any<const N: usize>(
        reader: &mut Reader<'_>,
        [base, by_length, by_width, by_area]: [[&'static str; N]; 4],
        default: f64,
    ) -> SimResult<Self> {
        Ok(Self {
            base: reader.or(&base, default)?,
            by_length: reader.or(&by_length, 0.0)?,
            by_width: reader.or(&by_width, 0.0)?,
            by_area: reader.or(&by_area, 0.0)?,
        })
    }

    /// The same for a parameter without a dependence on the area.
    pub(crate) fn read_by_sides(
        reader: &mut Reader<'_>,
        [base, by_length, by_width]: [&'static str; 3],
        default: f64,
    ) -> SimResult<Self> {
        Ok(Self {
            base: reader.or(&[base], default)?,
            by_length: reader.or(&[by_length], 0.0)?,
            by_width: reader.or(&[by_width], 0.0)?,
            by_area: 0.0,
        })
    }

    /// The same, with a default for each of the four numbers.
    pub(crate) fn read_like(
        reader: &mut Reader<'_>,
        [base, by_length, by_width, by_area]: [&'static str; 4],
        default: Self,
    ) -> SimResult<Self> {
        Ok(Self {
            base: reader.or(&[base], default.base)?,
            by_length: reader.or(&[by_length], default.by_length)?,
            by_width: reader.or(&[by_width], default.by_width)?,
            by_area: reader.or(&[by_area], default.by_area)?,
        })
    }

    /// A default whose dependences on length, width and area are all `others`.
    pub(crate) fn with_dependences(base: f64, others: f64) -> Self {
        Self { base, by_length: others, by_width: others, by_area: others }
    }

    /// The value for a transistor of this size.
    pub(crate) fn at(&self, size: InverseSize) -> f64 {
        self.base
            + self.by_length * size.length
            + self.by_width * size.width
            + self.by_area * (size.length * size.width)
    }
}

impl From<f64> for Scaled {
    /// A parameter that does not depend on the size.
    fn from(base: f64) -> Self {
        Self { base, ..Self::default() }
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::{ModelCard, ParamSet, ParamValue};

    use super::*;

    #[test]
    fn a_parameter_scales_with_length_width_and_area() {
        let mut params = ParamSet::default();
        for (name, value) in [("cit", 1.0), ("lcit", 2.0), ("wcit", 3.0), ("pcit", 4.0)] {
            params.set(name, ParamValue::Number(value));
        }
        let card = ModelCard { name: "n".to_owned(), kind: "nmos".to_owned(), params, bin: None };
        let mut reader = Reader::model("m1", &card);
        let cit = Scaled::read(&mut reader, names_of!("cit"), 9.0).unwrap();
        assert!((cit.at(InverseSize::new(2e-6, 10e-6, true)) - 2.5).abs() < 1e-12);
        assert!((cit.at(InverseSize::new(2.0, 10.0, false)) - 2.5).abs() < 1e-12);
        let missing = Scaled::read(&mut reader, names_of!("cdsc"), 9.0).unwrap();
        assert_eq!(missing.at(InverseSize::new(1e-6, 1e-6, true)), 9.0);
        assert!(reader.leftover().is_empty());
    }
}
