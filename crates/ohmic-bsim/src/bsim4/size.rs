//! The effective size of the channel.
//!
//! Derived from `b4temp.c` of BSIM4 4.8.3 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::device_error;

use super::card::Card;
use super::instance::Instance;
use crate::common::InverseSize;

/// Lengths and widths of one finger in metres.
#[derive(Clone, Copy, Debug)]
pub(super) struct Size {
    /// Drawn length and width.
    pub(super) drawn_length: f64,
    pub(super) drawn_width: f64,
    /// The same with the offsets of the card added.
    pub(super) length: f64,
    pub(super) width: f64,
    /// For the current.
    pub(super) leff: f64,
    pub(super) weff: f64,
    /// For the charges.
    pub(super) leff_cv: f64,
    pub(super) weff_cv: f64,
    /// Width of the junctions.
    pub(super) weff_cj: f64,
    /// Number of fingers.
    pub(super) fingers: f64,
}

impl Size {
    pub(super) fn of(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let offsets = &card.offsets;
        let fingers = instance.fingers;
        let (drawn_length, drawn_width) =
            (instance.channel.length, instance.channel.width / fingers);
        let (length, width) = (drawn_length + offsets.drawn[0], drawn_width + offsets.drawn[1]);
        if length <= 0.0 || width <= 0.0 {
            return Err(device_error(name, "`xl` or `xw` leaves no channel"));
        }
        let smaller = |what: &str, drawn: f64, by: f64| {
            let effective = drawn - 2.0 * by;
            if effective > 0.0 && effective.is_finite() {
                return Ok(effective);
            }
            let message = format!("the effective {what} is {effective:e}, but must be above zero");
            Err(device_error(name, message))
        };
        let change = |law: &super::card::SizeLaw| law.at(length, width);
        let by_width = change(&offsets.width[1]);
        Ok(Self {
            drawn_length,
            drawn_width,
            length,
            width,
            leff: smaller("length", length, offsets.current[0] + change(&offsets.length[0]))?,
            weff: smaller("width", width, offsets.current[1] + change(&offsets.width[0]))?,
            leff_cv: smaller(
                "length for charges",
                length,
                offsets.charge[0] + change(&offsets.length[1]),
            )?,
            weff_cv: smaller("width for charges", width, offsets.charge[1] + by_width)?,
            weff_cj: smaller("width of the junctions", width, offsets.junction + by_width)?,
            fingers,
        })
    }

    /// What the parameters of the card scale with.
    pub(super) fn inverse(&self, card: &Card) -> InverseSize {
        InverseSize::new(self.leff, self.weff, card.choices.micrometres)
    }
}
