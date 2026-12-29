//! The MOS transistor models of the HiSIM family.
//!
//! The models were developed by Hiroshima University and STARC. `NOTICE.md` has
//! the copyright notices and terms, and says what was changed.
//!
//! The crate lies above [`ohmic_models`], whose rules hold here as well:
//! [`is_hisim`] tells which model cards belong here, and [`build`] makes devices
//! of the elements with such a card. `level` picks the model and `version` its
//! release, as in ngspice 47:
//!
//! | `level` | `version` | Model |
//! | --- | --- | --- |
//! | 68 | none, 2.8.0 | HiSIM2 2.8.0 |
//! | 73 | none, 2.2.0 | HiSIM_HV 2.2.0 |
//!
//! A parameter of a card that the model does not know adds a warning, because
//! the cards of foundries often carry parameters of other simulators.

mod common;
mod hisim2;
mod hisimhv;
mod notes;
mod version;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, ModelCard, Options};
use ohmic_models::kit::required_card;

pub use version::{is_binned_level, is_high_voltage, is_hisim};

use version::Version;

/// The parameters that an element may give, in lower case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceNames {
    /// Those that take one number.
    pub numbers: &'static [&'static str],
    /// Those that take a list of numbers.
    pub lists: &'static [&'static str],
    /// Words without a value.
    pub flags: &'static [&'static str],
}

/// What an element with this card may give, or `None` when the card is not for
/// a model of this crate.
#[must_use]
pub fn instance_names(card: &ModelCard) -> Option<InstanceNames> {
    let numbers: &'static [&'static str] =
        if is_high_voltage(card) { &hisimhv::NUMBERS } else { &hisim2::NUMBERS };
    is_hisim(card).then_some(InstanceNames { numbers, lists: &["ic"], flags: &["off"] })
}

/// Builds elements whose card [`is_hisim`], and sets their temperature.
///
/// Elements of the same model form one batch, in the order of `elements`.
/// Parameters without an effect add to `warnings`, once for each model card.
pub fn build(
    elements: &[ElementSpec],
    options: &Options,
    layout: &mut dyn Layout,
    warnings: &mut Vec<BuildWarning>,
) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
    let mut hisim2 = hisim2::Builder::default();
    let mut hisimhv = hisimhv::Builder::default();
    for spec in elements {
        layout.begin_device();
        let card = required_card(spec, &["nmos", "pmos"])?;
        match Version::of(&spec.name, card)? {
            Version::Hisim2 => hisim2.add(spec, options, layout, warnings)?,
            Version::HisimHv => hisimhv.add(spec, options, layout, warnings)?,
        }
    }
    let mut batches = Vec::new();
    hisim2.finish(options, &mut batches, warnings)?;
    hisimhv.finish(options, &mut batches, warnings)?;
    Ok(batches)
}
