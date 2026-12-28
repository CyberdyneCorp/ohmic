//! The potential of the body in BSIMSOI 4.4: that of its node, or the one that
//! the gates and the ends give a fully depleted film.
//!
//! Derived from `b4soild.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::maths::{soft_step_continued, stay_below};
use super::threshold::{D, Setup, heat};
use crate::common::smooth_max;

/// Least voltage of the body above that of the depleted film.
const OFFSET: f64 = 0.02;

/// Voltages as seen from the end that acts as the source.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    /// The gate less what its depletion takes.
    pub(super) gate: D,
    pub(super) drain: D,
    pub(super) body: D,
    pub(super) substrate: D,
}

/// The potential of the body.
#[derive(Clone, Copy, Debug)]
pub(super) struct Body {
    /// Its voltage: that of its node, or that of the depleted film.
    pub(super) voltage: D,
    /// The same between bounds, first wide and then narrow ones.
    pub(super) bounded: D,
    pub(super) effective: D,
}

/// `exp(-x / 2) + 2 exp(-x)`.
fn decay(x: f64) -> f64 {
    let half = (-0.5 * x).exp();
    half + 2.0 * half * half
}

/// Loses the part of `x` by which the film is not yet depleted.
fn undepleted(reach: D, x: D, charge: f64) -> D {
    let missing = smooth_max(reach - x - 0.005, 2.5e-5);
    x - missing.square() * (0.5 / charge)
}

impl Setup<'_> {
    pub(super) fn body(&self, seen: &Seen) -> Body {
        let (voltage, inner) =
            if self.depletion == 0 { (seen.body, seen.body) } else { self.film(seen) };
        // Not below -5 V and not above 1.5 V.
        let raised = smooth_max(inner + (5.0 - 0.001), 0.02) - 5.0;
        let bounded = stay_below(raised, Dual::constant(1.5), 0.002);
        let effective = stay_below(bounded, heat(self.thermal.potential) * 0.95, 0.002);
        Body { voltage, bounded, effective }
    }

    /// The voltage of the body in a depleted film, and the part of it that acts
    /// on the channel.
    fn film(&self, seen: &Seen) -> (D, D) {
        let fixed = self.fixed;
        // Voltage that depletes the whole film.
        let charge = fixed.film_charge / fixed.film_capacitance;
        let potential = heat(self.thermal.potential);
        let [reach, front] = self.coupled(seen, potential);
        let front = undepleted(reach, front, charge);
        let highest = potential - 0.02;
        let front = highest - smooth_max(highest - front - 0.005, 0.02);
        let across = (potential - front).sqrt();
        let threshold = self.threshold(front, seen.drain, across, across);
        let surface = self.surface(seen.gate - threshold.voltage);
        let [reach, front] = self.coupled(seen, surface);
        let lowest = front + OFFSET;
        let voltage = if self.depletion == 2 {
            lowest
        } else {
            lowest + smooth_max(seen.body - lowest - 0.01, 1e-4)
        };
        let body = if self.depletion == 2 { voltage } else { seen.body };
        (body, undepleted(reach, voltage, charge))
    }

    /// The voltages of the body at which the film is just depleted, and that the
    /// back gate and the ends give it, where the front has the potential `surface`.
    fn coupled(&self, seen: &Seen, surface: D) -> [D; 2] {
        let (c, fixed) = (&self.card.plain, self.fixed);
        let length = self.size.d.length / fixed.litl;
        let [film, oxide] = [fixed.film_capacitance, fixed.box_capacitance];
        let back = seen.substrate - heat(self.thermal.back_flat_band);
        let depleted = surface - 0.5 * fixed.film_charge / film + c.vbsa;
        let by_ends = c.dvbd0 * decay(c.dvbd1 * length);
        if self.card.laws.front_coupling {
            let whole = film + oxide + c.cdsbs;
            let reach =
                (depleted * film + (seen.drain + c.vsce) * (by_ends * c.cdsbs)) / whole;
            return [reach, reach + back * (oxide / whole)];
        }
        let barrier = heat(self.thermal.built_in) - heat(self.thermal.potential);
        let reach = depleted + barrier * by_ends;
        let share = c.k1b - c.k2b * decay(c.dk2b * length);
        [reach, reach / (1.0 + oxide / film) + back * (share / (1.0 + film / oxide))]
    }

    /// The potential of the front of a depleted film, with the gate `above` the
    /// threshold.
    fn surface(&self, above: D) -> D {
        let (c, fixed, thermal) = (&self.card.plain, self.fixed, self.thermal);
        let [voltage, potential] = [heat(thermal.voltage), heat(thermal.potential)];
        let scale = voltage * c.nofffd;
        let below = scale * soft_step_continued(-(above + c.vofffd) / scale);
        let over = scale * soft_step_continued((above - c.vofffd) / scale);
        let k1 = &fixed.long;
        let bend = over + heat(thermal.root) * (2.0 * k1.k1);
        let inverted = over * bend / (voltage.square() * (c.moinfd * k1.k1_oxide)) + 1.0;
        let on = potential + voltage * inverted.ln();
        let behind = 1.0 / (1.0 / fixed.film_capacitance + 1.0 / fixed.box_capacitance);
        on - below * (self.card.oxide / (self.card.oxide + behind))
    }
}
