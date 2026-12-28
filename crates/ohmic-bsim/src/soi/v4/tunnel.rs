//! Tunnelling through the gate in BSIMSOI 4.4.
//!
//! Derived from `b4soild.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::maths::{
    LARGEST_EXPONENT, SMALLEST, effective_flat_band, exp_clamped, exp_continued, soft_step,
    soft_step_continued,
    stay_below,
};
use super::channel::Channel;
use super::fixed::{ELECTRONS, End, HOLES};
use super::threshold::{D, Setup, heat};

/// Gap by which a gate of the other doping shifts the flat band, in volts.
pub(super) const OPPOSITE: f64 = 1.12;

/// Factor and exponent of the current in inversion and in accumulation.
const INVERSION: [f64; 2] = [3.7622e-7, -3.1051e10];
const ACCUMULATION: [f64; 2] = [4.9758e-7, -2.357e10];

/// Currents from the gate.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tunnelling {
    /// To the acting source and drain.
    pub(super) ends: [D; 2],
    pub(super) body: D,
}

/// How a current depends on the voltage `volts` over the oxide: `a`, `b`, `c`.
fn exponent<const N: usize>([a, b, c]: [f64; 3], volts: Dual<N>) -> Dual<N> {
    volts * ((a * c - b) - volts * (b * c)) + a
}

/// Into one end, over the edge of the gate at `volts` above it.
fn edge(setup: &Setup<'_>, end: &End, volts: D) -> D {
    let (p, c) = (&setup.size.p, &setup.card.plain);
    let carriers = if setup.card.polarity > 0.0 { HOLES[1] } else { ELECTRONS[1] };
    let above = volts - setup.fixed.end_flat_band;
    let field = (above.square() + 1e-4).sqrt();
    let growth = exponent([p.aigsd, p.bigsd, p.cigsd], field) * (-carriers * c.toxqm * p.poxedge);
    volts * field * exp_clamped(growth) * end.tunnel
}

impl Setup<'_> {
    /// Flat band of the gate over the body.
    pub(super) fn tunnel_flat_band(&self) -> Dual<1> {
        let long = &self.fixed.long;
        self.card.polarity * long.threshold
            - self.thermal.potential
            - self.thermal.root * long.k1
    }

    /// `gates` are the voltages from the gate to the acting source and drain.
    pub(super) fn tunnelling(
        &self,
        channel: &Channel,
        gates: [D; 2],
        ends: [&End; 2],
    ) -> Tunnelling {
        let laws = &self.card.laws;
        let none = Dual::constant(0.0);
        let to_body = laws.body_tunnel && self.depletion != 2;
        let mut result = Tunnelling { ends: [none; 2], body: none };
        if !to_body && !laws.channel_tunnel {
            return result;
        }
        let flat_band = heat(self.tunnel_flat_band());
        let (gate, body) = (channel.seen.gate, channel.body.voltage);
        let effective = effective_flat_band(flat_band, gate - body, 0.02, 4.0);
        let inverted = self.over_oxide(channel, flat_band, effective);
        if laws.channel_tunnel {
            let shares = self.into_channel(channel, inverted);
            result.ends = [0, 1].map(|index: usize| {
                shares[index] + edge(self, ends[index], gates[index])
            });
        }
        if to_body {
            let accumulated = flat_band - effective;
            let accumulated = if accumulated.value < 0.0 { none } else { accumulated };
            result.body = self.into_body(channel, flat_band, [inverted, accumulated]);
        }
        result
    }

    /// The voltage over the oxide in depletion and inversion.
    fn over_oxide(&self, channel: &Channel, flat_band: D, effective: D) -> D {
        let k1 = self.fixed.long.k1_oxide;
        if k1 == 0.0 {
            return Dual::constant(0.0);
        }
        let gate = channel.seen.gate;
        let above = gate - channel.drive - effective - channel.body.effective;
        let root = if above.value < 0.0 {
            above / k1
        } else {
            ((above * (4.0 / k1 / k1) + 1.0).sqrt() - 1.0) * (k1 / 2.0)
        };
        gate - root.square() - channel.body.voltage - flat_band
    }

    /// Through the channel to both ends.
    fn into_channel(&self, channel: &Channel, over_oxide: D) -> [D; 2] {
        let p = &self.size.p;
        let scale = heat(self.thermal.voltage) * p.nigc;
        let gate = channel.seen.gate;
        let above = gate - self.card.polarity * self.fixed.long.threshold;
        let exponential = above / scale;
        let supply = if exponential.value > LARGEST_EXPONENT {
            above
        } else if exponential.value < -LARGEST_EXPONENT {
            scale * SMALLEST
        } else {
            scale * soft_step(exponential)
        };
        let [factor, slope] = self.fixed.tunnel;
        let growth = exponent([p.aigc, p.bigc, p.cigc], over_oxide) * slope;
        let current = gate * supply * exp_clamped(growth) * factor;
        let along = channel.seen.drain * -p.pigcd;
        let decay = exp_clamped(along);
        let whole = along.square() + 2e-4;
        [
            current * (decay - 1.0 + 1e-4 - along) / whole,
            current * (along * decay - decay + 1.0 + 1e-4) / whole,
        ]
    }

    fn into_body(&self, channel: &Channel, flat_band: D, [inverted, accumulated]: [D; 2]) -> D {
        let (p, c, d) = (&self.size.p, &self.card.plain, &self.size.d);
        let volts = channel.seen.gate - channel.body.voltage;
        let is_forward = volts.value >= 0.0;
        let (over_oxide, [factor, slope], shape, breakdown) = if is_forward {
            (inverted, INVERSION, [p.alphagb1, p.betagb1], c.vgb1)
        } else {
            (accumulated, ACCUMULATION, [p.alphagb2, p.betagb2], c.vgb2)
        };
        let over_oxide = stay_below(over_oxide, Dual::constant(c.voxh), c.deltavox);
        let supply = if is_forward {
            soft_step_continued((over_oxide - c.ebg) / c.vevb) * c.vevb
        } else {
            soft_step_continued((flat_band - volts) / c.vecb) * c.vecb
        };
        let rest = if breakdown == 0.0 {
            Dual::constant(1.0)
        } else {
            1.0 - over_oxide / breakdown
        };
        let rest = if rest.value < 0.01 { Dual::constant(0.01) } else { rest };
        let growth = (shape[0] - over_oxide * shape[1]) * (slope * c.toxqm) / rest;
        let area = channel.width * (d.length / d.segments) + self.fixed.tunnel_area;
        area * volts * supply * exp_continued(growth) * (factor * self.fixed.tunnel_ratio)
    }

    /// From the part of the gate with the other doping, of `area` in m², to the
    /// contact of the body.
    pub(super) fn into_contact(&self, volts: Dual<2>, area: f64) -> Dual<2> {
        let (p, c) = (&self.size.p, &self.card.plain);
        let flat_band = self.tunnel_flat_band().lift::<2>([1]) + OPPOSITE;
        if !self.card.laws.body_tunnel || volts.value >= flat_band.value {
            return Dual::constant(0.0);
        }
        let below = flat_band - volts;
        let field = (below + (below.square() + 1e-4).sqrt() - 1e-2) * 0.5;
        let [factor, slope] = if self.card.polarity > 0.0 { ELECTRONS } else { HOLES };
        let growth = exponent([p.aigbcp2, p.bigbcp2, p.cigbcp2], field) * (-slope * c.toxqm);
        volts * field * exp_clamped(growth) * (factor * area * self.fixed.tunnel_ratio)
    }
}
