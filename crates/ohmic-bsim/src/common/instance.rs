//! Parameters of an element that BSIM3 and BSIM4 share.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::{Reader, device_error};

/// Length and width when the element gives none, in metres. ngspice has the same.
const DEFAULT_SIZE: f64 = 5e-6;

/// The channel as drawn, and its changes for one element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Channel {
    /// Drawn length in metres.
    pub(crate) length: f64,
    /// Drawn width in metres, of all fingers together.
    pub(crate) width: f64,
    /// Number of equal transistors in parallel.
    pub(crate) multiplier: f64,
    /// Added to the threshold, in volts: `delvto`.
    pub(crate) threshold_shift: f64,
    /// Factor on the low-field mobility: `mulu0`.
    pub(crate) mobility_factor: f64,
}

impl Channel {
    /// Reads `l`, `w`, `m`, `mulu0` and the names in `shift`.
    pub(crate) fn read(reader: &mut Reader<'_>, shift: &[&'static str]) -> SimResult<Self> {
        Ok(Self {
            length: reader.positive(&["l"], DEFAULT_SIZE)?,
            width: reader.positive(&["w"], DEFAULT_SIZE)?,
            multiplier: reader.positive(&["m"], 1.0)?,
            threshold_shift: reader.or(shift, 0.0)?,
            mobility_factor: reader.or(&["mulu0"], 1.0)?,
        })
    }

    /// Fails when a changed size belongs to another bin of the model than
    /// `card`: the other cards are not known any more once a circuit is built.
    /// The bin may be for the width of one of the `fingers`.
    pub(crate) fn check_bin(&self, name: &str, card: &ModelCard, fingers: f64) -> SimResult<()> {
        let Self { length, width, .. } = *self;
        let fits = card
            .bin
            .is_none_or(|bin| bin.holds(length, width) || bin.holds(length, width / fingers));
        if fits {
            return Ok(());
        }
        let message = format!(
            "l={length:e} and w={width:e} are outside the bin `{}` that this element was built \
             with; change the size in the netlist or with a parameter",
            card.name
        );
        Err(device_error(name, message))
    }
}

/// The source and drain regions. `None` is what the element does not give, for
/// which some models work out a value of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Junctions {
    /// Area in square metres: `ad`, `as`.
    pub(crate) drain_area: Option<f64>,
    pub(crate) source_area: Option<f64>,
    /// Perimeter in metres: `pd`, `ps`.
    pub(crate) drain_perimeter: Option<f64>,
    pub(crate) source_perimeter: Option<f64>,
    /// Number of squares of the diffusion: `nrd`, `nrs`.
    pub(crate) drain_squares: Option<f64>,
    pub(crate) source_squares: Option<f64>,
}

impl Junctions {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            drain_area: magnitude(reader, "ad")?,
            source_area: magnitude(reader, "as")?,
            drain_perimeter: magnitude(reader, "pd")?,
            source_perimeter: magnitude(reader, "ps")?,
            drain_squares: magnitude(reader, "nrd")?,
            source_squares: magnitude(reader, "nrs")?,
        })
    }
}

/// Where the solution starts: `off`, `ic` and its parts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct InitialVoltages {
    /// Whether the transistor is off in the first iteration.
    pub(crate) off: bool,
    /// Initial `vds`, `vgs` and `vbs` with their real signs.
    pub(crate) voltages: [Option<f64>; 3],
}

impl InitialVoltages {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let off = reader.flag("off")?;
        let list = reader.list("ic", 3)?;
        let mut voltages = [None; 3];
        for (index, name) in ["icvds", "icvgs", "icvbs"].into_iter().enumerate() {
            voltages[index] = reader.number(&[name])?.or(list.get(index).copied());
        }
        Ok(Self { off, voltages })
    }
}

/// A number that is zero or more, if given.
pub(crate) fn magnitude(reader: &mut Reader<'_>, name: &'static str) -> SimResult<Option<f64>> {
    match reader.number(&[name])? {
        None => Ok(None),
        Some(_) => reader.magnitude(&[name], 0.0).map(Some),
    }
}

/// One of the whole numbers in `allowed`, if given: a switch between equations.
pub(crate) fn switch(
    reader: &mut Reader<'_>,
    name: &'static str,
    allowed: &'static [i32],
) -> SimResult<Option<i32>> {
    match reader.number(&[name])? {
        None => Ok(None),
        Some(_) => reader.choice(&[name], allowed).map(Some),
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::{ParamSet, SizeBin};

    use super::*;

    #[test]
    fn a_changed_size_has_to_stay_in_its_bin() {
        let bin = Some(SizeBin { length: [1e-6, 2e-6], width: [1e-6, 10e-6] });
        let params = ParamSet::default();
        let mut card = ModelCard { name: "n.1".to_owned(), kind: "nmos".to_owned(), params, bin };
        let check = |card: &ModelCard, length, width, fingers| {
            let channel = Channel {
                length,
                width,
                multiplier: 1.0,
                threshold_shift: 0.0,
                mobility_factor: 1.0,
            };
            channel.check_bin("m1", card, fingers)
        };
        assert!(check(&card, 1.5e-6, 5e-6, 1.0).is_ok());
        assert!(check(&card, 1.5e-6, 20e-6, 4.0).is_ok());
        let error = check(&card, 3e-6, 5e-6, 1.0).unwrap_err().to_string();
        assert!(error.contains("`n.1`") && error.contains("l=3e-6"), "{error}");
        card.bin = None;
        assert!(check(&card, 3e-6, 5e-6, 1.0).is_ok());
    }
}
