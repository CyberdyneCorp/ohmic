//! Threshold voltage and drive of the gate in BSIMSOI 4.4.
//!
//! Derived from `b4soild.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::maths::{LARGEST_EXPONENT, exp_clamped, short_channel, soft_step};
use super::card::Card;
use super::fixed::Fixed;
use super::size::{Size, share};
use super::thermal::Thermal;
use crate::common::{above_three_eighths, keep_above};

/// A quantity with its slopes by the voltages of gate, drain, body and substrate
/// above the source, and by the temperature.
pub(super) type D = Dual<5>;

/// One transistor with its card at one temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct Setup<'a> {
    pub(super) card: &'a Card,
    pub(super) size: &'a Size,
    pub(super) fixed: &'a Fixed,
    pub(super) thermal: &'a Thermal,
    /// Whether the film is fully depleted, and whether the body is contacted.
    pub(super) depletion: i32,
    pub(super) contacted: bool,
}

/// A quantity that only depends on the temperature.
pub(super) fn heat(quantity: Dual<1>) -> D {
    quantity.lift([4])
}

/// The threshold at one potential of the body.
#[derive(Clone, Copy, Debug)]
pub(super) struct Threshold {
    pub(super) voltage: D,
    /// Swing below the threshold.
    pub(super) swing: D,
    /// Depth of the depletion in metres.
    pub(super) depth: D,
}

impl Setup<'_> {
    /// Decay over the distance `by` in units of twice the characteristic length,
    /// which `by_body` changes with the potential of the body.
    pub(super) fn reach(&self, depth: D, body: D, by_body: f64, by: f64) -> D {
        let length = (depth * (super::thermal::scale(self.card) * self.card.thickness)).sqrt();
        short_channel(-(0.5 * by) / (length * above_three_eighths(body * by_body)))
    }

    /// At the potential `body`, with the root of the potential across the
    /// depletion, `across`, and the one that the body effect sees, `extended`.
    pub(super) fn threshold(&self, body: D, drain: D, across: D, extended: D) -> Threshold {
        let (p, d) = (&self.size.p, &self.size.d);
        let (long, thermal) = (&self.fixed.long, self.thermal);
        let [root, potential] = [heat(thermal.root), heat(thermal.potential)];
        let depth = heat(thermal.depth) * across / root;
        let short = self.reach(depth, body, p.dvt2, p.dvt1 * d.length);
        let narrow = self.reach(depth, body, p.dvt2w, p.dvt1w * d.width * d.length);
        let coupling = body * p.cdscb + drain * p.cdscd + p.cdsc;
        let interface = depth.recip() * (p.nfactor * self.card.film) + coupling * short + p.cit;
        let swing = above_three_eighths(interface / self.card.oxide);
        let barrier = heat(thermal.built_in) - potential;
        let lateral = root * (long.k1_oxide * ((1.0 + p.lpe0 / d.length).sqrt() - 1.0))
            + (body * p.kt2 + (p.kt1 + p.kt1l / d.length)) * heat(thermal.change);
        let lowering = keep_above(body * p.etab + self.fixed.eta0, 1e-4);
        let width = potential * (self.card.thickness / (d.width + p.w0));
        let body_effect =
            (extended * long.k1_oxide - root * long.k1) * (1.0 + p.lpeb / d.length).sqrt();
        let voltage = body_effect - body * long.k2 - (short * p.dvt0 + narrow * p.dvt0w) * barrier
            + (body * p.k3b + p.k3) * width
            + lateral
            - lowering * heat(thermal.lowering) * drain
            - self.pocket(swing, drain)
            + self.card.polarity * long.threshold;
        Threshold { voltage, swing, depth }
    }

    /// How pockets of doping at the ends lower the threshold.
    fn pocket(&self, swing: D, drain: D) -> D {
        let (p, length) = (&self.size.p, self.size.d.length);
        let mut shift = Dual::constant(0.0);
        if p.dvtp0 > 0.0 {
            let far = (exp_clamped(drain * -p.dvtp1) + 1.0) * p.dvtp0 + length;
            shift = swing * heat(self.thermal.voltage) * (length / far).ln();
        }
        if self.fixed.pocket != 0.0 && p.dvtp4 != 0.0 {
            // `tanh` of `dvtp4 vds`.
            let tanh = (drain.value * p.dvtp4).tanh();
            shift = shift + drain.chain(tanh, p.dvtp4 * (1.0 - tanh * tanh)) * self.fixed.pocket;
        }
        shift
    }

    /// The drive of the gate `above` the threshold, that is smooth through it.
    /// `minv` sets the part that moderate inversion has, and `offset` shifts
    /// the current below the threshold.
    pub(super) fn drive(&self, above: D, scale: D, minv: f64, offset: f64) -> D {
        let share = share(minv);
        let over = above * share / scale;
        if over.value > LARGEST_EXPONENT {
            return above;
        }
        let voltage = heat(self.thermal.voltage);
        let depletion = heat(self.thermal.depletion) / self.card.oxide;
        let below = (offset - above * (1.0 - share)) / scale;
        if below.value > LARGEST_EXPONENT {
            return voltage * depletion * ((above - offset) / scale).exp();
        }
        let denominator = scale / (voltage * depletion) * below.exp() + share;
        scale * soft_step(over) / denominator
    }
}
