//! The BSIM MOS transistor models.
//!
//! The models were developed by the BSIM Research Group of the University of
//! California, Berkeley. `NOTICE.md` has the copyright notices and terms, and
//! says what was changed.
//!
//! The crate lies above [`ohmic_models`], whose rules hold here as well:
//! [`is_bsim`] tells which model cards belong here, and [`build`] makes devices
//! of the elements with such a card. `level` picks the model and `version` its
//! release, as in ngspice 47:
//!
//! | `level` | `version` | Model |
//! | --- | --- | --- |
//! | 4 | any | BSIM1 |
//! | 5 | any | BSIM2 |
//! | 8, 49 | none, 3.3 | BSIM3 3.3.0 |
//! | 8, 49 | 3.0, 3.1 | BSIM3 3.0 and 3.1 |
//! | 8, 49 | 3.2 to 3.2.4 | BSIM3 3.2 to 3.2.4 |
//! | 14, 54 | none, 4.8 | BSIM4 4.8.3 |
//! | 14, 54 | 4.7, 4.6 | BSIM4 4.7.0, 4.6.5 |
//! | 14, 54 | 4.0 to 4.5 | BSIM4 4.5.0 |
//! | 10, 58 | any | BSIMSOI 4.4 |
//! | 57 | any | BSIMPD 2.2.3 |
//! | 56 | any | BSIMDD 2.1 |
//! | 55 | any | BSIMFD 2.1 |
//!
//! A parameter of a card that the model does not know adds a warning, because
//! the cards of foundries often carry parameters of other simulators.

mod bsim3;
mod bsim4;
mod common;
mod early;
mod names;
mod soi;
mod version;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, Options};
use ohmic_models::kit::required_card;

pub use names::{InstanceNames, instance_names};
pub use version::{is_binned_level, is_bsim, is_on_insulator};

use version::Version;

/// Builds elements whose card [`is_bsim`], and sets their temperature.
///
/// Elements of the same model form one batch, in the order of `elements`.
/// Parameters without an effect, and values that are replaced, add to
/// `warnings`, once for each model card.
pub fn build(
    elements: &[ElementSpec],
    options: &Options,
    layout: &mut dyn Layout,
    warnings: &mut Vec<BuildWarning>,
) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
    let mut bsim3 = bsim3::Builder::default();
    let mut bsim4 = bsim4::Builder::default();
    let mut early = early::Builder::default();
    let mut soi = soi::Builder::default();
    for spec in elements {
        layout.begin_device();
        let card = required_card(spec, &["nmos", "pmos"])?;
        match Version::of(&spec.name, card)? {
            Version::Bsim3(release) => bsim3.add(spec, release, options, layout, warnings)?,
            Version::Bsim4(release) => bsim4.add(spec, release, options, layout, warnings)?,
            Version::Early(model) => early.add(spec, model, options, layout, warnings)?,
            Version::Soi(model) => soi.add(spec, model, options, layout, warnings)?,
        }
    }
    let mut batches = Vec::new();
    bsim3.finish(options, &mut batches)?;
    bsim4.finish(options, &mut batches)?;
    early.finish(options, &mut batches)?;
    soi.finish(options, &mut batches)?;
    Ok(batches)
}
