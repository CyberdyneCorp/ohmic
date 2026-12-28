//! The potential of the body in BSIMDD 2.1 and BSIMFD 2.1. The gates and the
//! ends set the least one, from which a contact or charge may raise it.
//!
//! Derived from `b3soiddld.c` of BSIMDD 2.1 and `b3soifdld.c` of BSIMFD 2.1 of
//! the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use super::super::super::maths::stay_below;
use super::super::film::{Seen, undepleted};
use super::super::threshold::{D, Setup, heat};
use super::card::Card;
use super::parameters::Sized as Values;
use crate::common::constants::{CHARGE, OXIDE, SILICON};
use crate::common::smooth_max;

/// Smoothness of the changes, in volts.
const STEP: f64 = 0.005;
const RISE: f64 = 0.02;
/// Voltage of the body in equilibrium above the least one.
const OFFSET: f64 = 0.02;

/// Capacitances in F/m² and charges of a film.
#[derive(Clone, Copy, Debug)]
pub(super) struct Film {
    /// Half the voltage over the whole film when it is depleted.
    depleting: f64,
    /// Voltage that depletes the part of the film that `vbsa` leaves.
    charge: f64,
    /// Capacitance of that part over that of the buried oxide.
    ratio: f64,
    /// Both in series.
    pub(super) behind: f64,
    /// Factor of the bulk charge beyond the depleted part: `adice`.
    pub(super) bulk_charge: f64,
}

impl Film {
    pub(super) fn new(card: &Card) -> Self {
        let c = &card.base.plain;
        let [film, buried] = [SILICON / c.tsi, OXIDE / c.tbox];
        let doping = CHARGE * card.base.scales.nch.base * 1e6;
        let left = c.tsi * c.tsi - 2.0 * SILICON * card.scales.vbsa.base / doping;
        let thickness = if left < 0.0 { c.tsi } else { left.sqrt() };
        let part = SILICON / thickness;
        let series = buried * film / (buried + film);
        Self {
            depleting: 0.5 * doping * c.tsi / film,
            charge: doping * thickness / part,
            ratio: part / buried,
            behind: 1.0 / (1.0 / buried + 1.0 / part),
            bulk_charge: card.plain.adice0 / (1.0 + series / card.base.oxide),
        }
    }
}

/// Potentials of the body above the acting source in volts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Potentials {
    /// Of a film that is just depleted, bounded, and at its front.
    pub(super) depleted: D,
    pub(super) bounded: D,
    pub(super) front: D,
    /// The least one, that the gates and the ends set.
    pub(super) least: D,
    /// Of the body with its charge, and as the channel sees it.
    pub(super) body: D,
    pub(super) effective: D,
}

/// `exp(-x / 2) + 2 exp(-x)`.
fn decay(x: f64) -> f64 {
    let half = (-0.5 * x).exp();
    half + 2.0 * half * half
}

impl Film {
    /// The potentials for the voltages `seen`. Without a potential of its own,
    /// the body has the least one.
    pub(super) fn potentials(
        &self,
        setup: &Setup<'_>,
        p: &Values,
        seen: &Seen,
        is_full: bool,
    ) -> Potentials {
        let (fixed, thermal) = (setup.fixed, setup.thermal);
        let potential = heat(thermal.potential);
        let highest = potential - p.delp;
        let by_ends = p.dvbd0 * decay(p.dvbd1 * setup.size.d.length / fixed.litl);
        let barrier = heat(thermal.built_in) - potential;
        let depleted = potential - self.depleting + p.vbsa + barrier * by_ends;
        let back = seen.substrate - heat(thermal.back_flat_band);
        let coupled = depleted - (depleted - back) * (p.kb1 / (1.0 + self.ratio));
        let bounded = highest - smooth_max(highest - coupled - STEP, 4.0 * STEP);
        let front = undepleted(depleted, bounded, self.charge);
        let across = (potential - front).sqrt();
        let threshold = setup.threshold(front, seen.drain, across, across).voltage;
        let missing = smooth_max(threshold - seen.gate - RISE, RISE * RISE);
        let least = bounded - missing * self.share_of_gate(setup, p, front, across);
        let body = if is_full {
            least
        } else {
            let raised = least + OFFSET;
            raised + smooth_max(seen.body - raised - 0.01, 1e-4)
        };
        let acting = undepleted(depleted - missing, body, self.charge);
        let effective = stay_below(acting, highest, STEP);
        Potentials { depleted, bounded, front, least, body, effective }
    }

    /// How much of the voltage that the gate lacks to the threshold lowers the
    /// potential of the body.
    fn share_of_gate(&self, setup: &Setup<'_>, p: &Values, front: D, across: D) -> D {
        let k1 = setup.fixed.long.k1;
        let below = heat(setup.thermal.potential) - front;
        let root = ((below + across * k1) * (4.0 / (k1 * k1)) + 1.0).sqrt();
        let ratio = p.kb3 * setup.fixed.box_capacitance / setup.card.oxide;
        (root * ratio + 1.0).recip()
    }
}
