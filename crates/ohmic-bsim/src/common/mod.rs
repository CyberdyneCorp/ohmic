//! What BSIM3 and BSIM4 share.

mod alike;
mod charge;
mod gate;
mod maths;
mod mode;
mod saturation;
mod scaled;
mod table;

pub(crate) use alike::Alike;
#[cfg(test)]
pub(crate) use alike::tests::transistors;
pub(crate) use charge::{
    Charges, LightlyDoped, Partition, Regions, SMOOTHNESS, depletion, inversion,
};
pub(crate) use gate::Polysilicon;
pub(crate) use maths::{
    LARGEST, LARGEST_EXPONENT, SMALLEST, above_a_tenth, above_a_twentieth, above_three_eighths,
    exp_clamped, exp_continued, keep_above, saturate, smooth_max,
};
pub(crate) use mode::{BULK, DRAIN, GATE, Mode, bulk_voltages, from_bulk, from_drain, lift};
pub(crate) use saturation::{Saturating, saturated_share};
pub(crate) use scaled::{InverseSize, Scaled, names_of};
pub(crate) use table::parameter_table;

use ohmic_device::{BuildWarning, ElementSpec, ModelCard};
pub(crate) use ohmic_models::kit::{
    Adjustable, Channel, Field, InitialVoltages, Junctions, Notes, Told, magnitude, switch,
};
use ohmic_models::kit::{Reader, note_unread};

use crate::version::Family;

/// Constants as rounded in Berkeley's code. Results only match with these.
/// From `b3temp.c` of BSIM3 3.3.0 and `b4temp.c` of BSIM4 4.8.3.
pub(crate) mod constants {
    /// `k/q` in volts per kelvin.
    pub(crate) const BOLTZMANN_VOLTAGE: f64 = 8.617_087e-5;
    /// Elementary charge in coulombs.
    pub(crate) const CHARGE: f64 = 1.602_19e-19;
    /// Permittivity of vacuum in farads per metre.
    pub(crate) const VACUUM: f64 = 8.854_18e-12;
    /// Permittivity of silicon dioxide in farads per metre, in BSIM3.
    pub(crate) const OXIDE: f64 = 3.453_133e-11;
    /// Permittivity of silicon in farads per metre.
    pub(crate) const SILICON: f64 = 1.035_94e-10;
    /// The circle constant.
    #[allow(clippy::approx_constant, reason = "the results of the original depend on it")]
    pub(crate) const PI: f64 = 3.141_592_654;
}

/// Adds the warnings about one model card: parameters that the model does not
/// know, which `reader` was not asked for, those without an effect, and another
/// release.
pub(crate) fn note_card(
    spec: &ElementSpec,
    card: &ModelCard,
    reader: &Reader<'_>,
    warnings: &mut Vec<BuildWarning>,
) {
    note_unread(spec, card, reader, warnings);
    note_unknown(spec, card, &reader.leftover(), warnings);
    let release = Family::of(card).and_then(|family| family.other_release(card));
    warnings.extend(release.map(|message| BuildWarning {
        instance: spec.name.clone(),
        model: Some(card.name.clone()),
        parameter: "version".to_owned(),
        message,
    }));
}

/// Adds the warnings about the parameters `names` of a card, which its model
/// does not have.
pub(crate) fn note_unknown(
    spec: &ElementSpec,
    card: &ModelCard,
    names: &[&str],
    warnings: &mut Vec<BuildWarning>,
) {
    let unknown = names.iter().map(|name| BuildWarning {
        instance: spec.name.clone(),
        model: Some(card.name.clone()),
        parameter: (*name).to_owned(),
        message: format!("`{name}` has no effect: the model has no such parameter"),
    });
    warnings.extend(unknown);
}

/// Fringe capacitance of a gate with an oxide of `thickness` metres, in farads
/// per metre.
pub(crate) fn fringe(thickness: f64) -> f64 {
    2.0 * constants::OXIDE / constants::PI * (1.0 + 0.4e-6 / thickness).ln()
}
