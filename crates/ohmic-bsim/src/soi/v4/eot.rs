//! The thickness of the insulator for the charges with `mtrlmod=1`.
//!
//! Derived from `b4soitemp.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use super::card::Card;
use super::fixed::{swing, theta};
use super::size::{LongChannel, Size, share, thermal_voltage};
use super::thermal::Thermal;
use crate::common::Polysilicon;
use crate::common::constants::{CHARGE, VACUUM};
use ohmic_models::kit::Dual;

/// The bias and the size at which `eot` was measured.
struct Measurement {
    voltage: f64,
    /// Change of the temperature relative to `tnom`.
    change: f64,
    built_in: f64,
    potential: f64,
}

/// In metres, at the bias and the size of the measurement.
pub(super) fn thickness(
    card: &Card,
    size: &Size,
    thermal: &Thermal,
    long: &LongChannel,
    nominal: f64,
) -> f64 {
    let (p, c) = (&size.p, &card.plain);
    let voltage = thermal_voltage(c.tempeot);
    let carriers = thermal.intrinsic.value;
    let at = Measurement {
        voltage,
        change: c.tempeot / nominal - 1.0,
        built_in: voltage * (1e20 * p.nch / (carriers * carriers)).ln(),
        potential: 2.0 * voltage * (p.nch / carriers).ln(),
    };
    let drive = at.drive(card, size, thermal, long);
    let above = card.polarity * long.threshold - long.flat_band - at.potential;
    let above = (4.0 * above).max(0.0);
    let mut thickness = c.eot;
    for _ in 0..5 {
        let field = (drive + above) / (2e8 * thickness);
        let centre = c.ados * 1.9e-9 / (1.0 + field.powf(0.7 * c.bdos));
        let last = thickness;
        thickness = c.eot - card.permittivity / c.epsrsub * centre;
        if (thickness - last).abs() <= 1e-12 {
            break;
        }
    }
    thickness
}

impl Measurement {
    /// The drive of the gate in volts.
    fn drive(&self, card: &Card, size: &Size, thermal: &Thermal, long: &LongChannel) -> f64 {
        let (p, c) = (&size.p, &card.plain);
        let depth = thermal.depth.value;
        let length = (super::thermal::scale(card) * card.thickness * depth).sqrt();
        let short = theta(p.dvt1 * c.leffeot, length);
        let factor = swing((p.nfactor * card.film / depth + p.cdsc * short + p.cit) / card.oxide);
        let pocket = if p.dvtp0 > 0.0 {
            factor * self.voltage * (c.leffeot / (c.leffeot + 2.0 * p.dvtp0)).ln()
        } else {
            0.0
        };
        let barrier = self.built_in - self.potential;
        let narrow = p.dvt0w * theta(p.dvt1w * c.weffeot * c.leffeot, length);
        let root = self.potential.sqrt();
        let lateral = long.k1_oxide * ((1.0 + p.lpe0 / c.leffeot).sqrt() - 1.0) * root
            + (p.kt1 + p.kt1l / c.leffeot) * self.change;
        let threshold = card.polarity * long.threshold
            + (long.k1_oxide - long.k1) * root * (1.0 + p.lpeb / c.leffeot).sqrt()
            - (p.dvt0 * short + narrow) * barrier
            + p.k3 * card.thickness * self.potential / (c.weffeot + p.w0)
            + lateral
            - pocket;
        let above = self.gate(card, size, long) - threshold;
        let scale = factor * self.voltage;
        let share = share(p.minv);
        let (over, below) = (share * above / scale, (p.voff - (1.0 - share) * above) / scale);
        if over > 100.0 {
            return above;
        }
        let depletion = thermal.depletion.value / card.oxide;
        if below > 100.0 {
            return self.voltage * depletion * ((above - p.voff) / scale).exp();
        }
        scale * over.exp().ln_1p() / (share + factor / depletion * below.exp())
    }

    /// The voltage of the gate without what its depletion takes. As in the
    /// original, that is not counted from the flat band.
    fn gate(&self, card: &Card, size: &Size, long: &LongChannel) -> f64 {
        let gate = card.polarity * card.plain.vddeot;
        if gate <= long.flat_band + self.potential || card.plain.epsrgate == 0.0 {
            return gate;
        }
        Polysilicon {
            onset: card.plain.epsrgate * VACUUM,
            doping: size.p.ngate,
            charge: CHARGE * card.film,
            capacitance: card.oxide,
        }
        .effective(Dual::<1>::constant(gate))
        .value
    }
}
