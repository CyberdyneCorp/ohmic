//! `.option scale`: the unit of sizes on elements, for layouts in micrometres.
//!
//! The parameters are those that ngspice 47 multiplies for BSIM4 4.5. From 4.6 on it
//! leaves out `sa`, `sb`, `sd` and `sc`, which are lengths like the others. Model
//! cards, the area of diodes, bipolar transistors and JFETs, and default sizes stay
//! as they are.

use ohmic_device::{ParamSet, ParamValue};

use crate::request::device_name;

/// Lengths of a transistor, and its areas.
const LENGTHS: [&str; 8] = ["l", "w", "pd", "ps", "sa", "sb", "sd", "sc"];
const AREAS: [&str; 2] = ["ad", "as"];

/// The factor on a parameter of an element, whose name starts with `letter`.
fn factor(letter: char, parameter: &str, scale: f64) -> f64 {
    match letter {
        'm' if LENGTHS.contains(&parameter) => scale,
        'm' if AREAS.contains(&parameter) => scale * scale,
        'r' | 'c' | 'd' if matches!(parameter, "l" | "w") => scale,
        _ => 1.0,
    }
}

/// Turns the sizes that an element gives into metres.
pub(crate) fn to_metres(letter: char, params: &mut ParamSet, scale: f64) {
    if scale == 1.0 {
        return;
    }
    for name in LENGTHS.iter().chain(&AREAS) {
        let by = factor(letter, name, scale);
        if let Some(value) = params.number(name).filter(|_| by != 1.0) {
            params.set(*name, ParamValue::Number(value * by));
        }
    }
}

impl crate::Deck {
    /// What to multiply a value by that is meant for a parameter of a device
    /// as the netlist writes it: `.option scale` holds for later changes, too.
    #[must_use]
    pub fn size_factor(&self, device: &str, parameter: &str) -> f64 {
        let own = device_name(device).rsplit('.').next().unwrap_or(device);
        let letter = own.chars().next().unwrap_or_default().to_ascii_lowercase();
        factor(letter, &parameter.to_ascii_lowercase(), self.scale)
    }
}
