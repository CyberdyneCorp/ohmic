//! Currents into the body in BSIMSOI 4.4: at the surface of drain and source,
//! through their junctions, of the parasitic bipolar transistor and of impact
//! ionisation.
//!
//! Derived from `b4soild.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::maths::{LARGEST, SMALLEST, exp_clamped, exp_continued};
use super::channel::Channel;
use super::film::Seen;
use super::fixed::{End, SurfaceLeakage};
use super::thermal::JunctionFactors;
use super::threshold::{D, Setup, heat};
use crate::common::smooth_max;

/// A quantity with its slopes by the voltages from the body to the acting source
/// and to the acting drain, and by the temperature.
pub(super) type J = Dual<3>;

/// `kT/q` as the junctions that do not follow the temperature have it.
const FIXED_VOLTAGE: f64 = 0.026;

/// The law of the leakage at the surface that BSIMPD has instead of `gidlmod`.
pub(super) const WITHOUT_BODY: i32 = 2;

/// Source and drain as the bias has them, the acting source first.
#[derive(Clone, Copy, Debug)]
pub(super) struct Acting<'a> {
    pub(super) ends: [&'a End; 2],
    pub(super) factors: [&'a JunctionFactors; 2],
    /// Voltages from the body to each of them.
    pub(super) volts: [J; 2],
}

/// The currents.
#[derive(Clone, Copy, Debug)]
pub(super) struct Leakage {
    /// From the acting source and drain to the body.
    pub(super) surface: [D; 2],
    /// From the body to both.
    pub(super) junctions: [J; 2],
    /// From the acting drain to the acting source.
    pub(super) bipolar: J,
    /// Diffusion currents that store charge.
    pub(super) diffusion: [J; 2],
    /// From the acting drain to the body: by the channel, and by the bipolar
    /// transistor, of which the first holds the value.
    pub(super) impact: D,
    pub(super) by_bipolar: J,
}

impl Leakage {
    pub(super) const NONE: Self = Self {
        surface: [Dual::constant(0.0); 2],
        junctions: [Dual::constant(0.0); 2],
        bipolar: Dual::constant(0.0),
        diffusion: [Dual::constant(0.0); 2],
        impact: Dual::constant(0.0),
        by_bipolar: Dual::constant(0.0),
    };
}

/// A junction quantity that only depends on the temperature.
pub(super) fn warm(quantity: Dual<1>) -> J {
    quantity.lift([2])
}

/// The current of the field at the surface below the edge of the gate, whose
/// voltage is `gate`. `drop` is the voltage of this end above the other one and
/// `body` that of the body above this end.
fn surface(p: &SurfaceLeakage, law: i32, width: f64, field: D, body: D) -> D {
    let off = p.a <= 0.0 || p.b <= 0.0 || field.value <= 0.0 || p.c < 0.0;
    if off || (law == 0 && body.value > 0.0) {
        return Dual::constant(0.0);
    }
    let current = field * exp_clamped(-p.b / field) * (width * p.a);
    if law == WITHOUT_BODY {
        return current;
    }
    if law == 0 {
        if p.c < SMALLEST {
            return current;
        }
        let cube = -(body * body.square());
        return current * cube / (cube + p.c);
    }
    let distance = body - p.f;
    if distance.value == 0.0 {
        return current * LARGEST;
    }
    current * exp_clamped(p.k / distance)
}

/// `exp` of a voltage `volts` in reverse that a barrier `barrier` bounds.
fn bounded(volts: J, scale: J, barrier: f64) -> J {
    if barrier - volts.value < 1e-3 {
        return (-volts / scale * (barrier * 1e3)).exp();
    }
    exp_continued(-volts / scale * barrier / (barrier - volts))
}

/// Diffusion, recombination and tunnelling per area.
fn junction(
    setup: &Setup<'_>,
    end: &End,
    factors: &JunctionFactors,
    volts: J,
    exponential: J,
) -> J {
    let (p, change) = (&setup.size.p, warm(setup.thermal.change));
    let mut density = Dual::constant(0.0);
    if factors.diffusion.value != 0.0 {
        density = density + warm(factors.diffusion) * (exponential - 1.0);
    }
    if factors.recombination.value != 0.0 {
        let [forward, reverse] = end.recombining.map(|emission| emission * FIXED_VOLTAGE);
        let forward = (change * p.ntrecf + 1.0) * forward;
        let reverse = (change * p.ntrecr + 1.0) * reverse;
        let current =
            exp_continued(volts / forward) - bounded(volts, reverse, end.recombination_voltage);
        density = density + warm(factors.recombination) * current;
    }
    if factors.tunnelling.value != 0.0 {
        let scale = Dual::constant(end.tunnelling * FIXED_VOLTAGE);
        let current = 1.0 - bounded(volts, scale, end.tunnelling_voltage);
        density = density + warm(factors.tunnelling) * current;
    }
    density
}

impl Setup<'_> {
    /// All currents. `gates` are the gate voltages without what the depletion of
    /// the gate takes, above the acting source and drain.
    pub(super) fn leakage(
        &self,
        channel: &Channel,
        gates: [D; 2],
        acting: &Acting<'_>,
        no_bipolar: bool,
    ) -> Leakage {
        let (p, c) = (&self.size.p, &self.card.plain);
        let drain = channel.seen.drain;
        let surface = self.surfaces(&channel.seen, gates, acting.ends);
        let voltage = warm(self.thermal.voltage);
        let exponentials = [0, 1]
            .map(|index| exp_continued(acting.volts[index] / (voltage * acting.ends[index].ideal)));
        let mut junctions = [0, 1].map(|index| {
            let (end, factors) = (acting.ends[index], acting.factors[index]);
            junction(self, end, factors, acting.volts[index], exponentials[index])
                * (end.width * c.tsi)
        });
        let bipolar = self.bipolar(acting, exponentials, no_bipolar, drain.value);
        for (whole, part) in junctions.iter_mut().zip(bipolar.emitters) {
            *whole = *whole + part;
        }
        let ratio = if p.alpha0 > 0.0 { self.impact(channel) } else { Dual::constant(0.0) };
        let transport = bipolar.transport;
        let (impact, by_bipolar) = if self.card.laws.impact == 0 {
            let whole = ratio * (channel.current + p.fbjtii * transport.value);
            let by_bipolar = transport * (ratio.value * p.fbjtii);
            (whole, Dual { value: 0.0, ..by_bipolar })
        } else {
            let own = self.impact_of_bipolar(transport, acting.volts[1]);
            (ratio * channel.current + own.value, Dual { value: 0.0, ..own })
        };
        Leakage {
            surface,
            junctions,
            bipolar: transport,
            diffusion: bipolar.diffusion,
            impact,
            by_bipolar,
        }
    }

    /// The currents of the field at the surface from the acting source and drain
    /// to the body.
    pub(super) fn surfaces(&self, seen: &Seen, gates: [D; 2], ends: [&End; 2]) -> [D; 2] {
        let (c, law) = (&self.card.plain, self.card.laws.band);
        let (drain, body) = (seen.drain, seen.body);
        let distance = if self.card.laws.material {
            c.epsrsub * self.card.thickness / self.card.permittivity
        } else {
            3.0 * 3.9 / self.card.permittivity * self.card.thickness
        };
        let shift = if self.card.laws.material { self.fixed.end_flat_band } else { 0.0 };
        let at = |index: usize, gate: D, drop: D, body: D| {
            let end = ends[index];
            let share = if law == 0 { 1.0 } else { end.leakage.r };
            let field = (drop - gate * share - end.leakage.e + shift) / distance;
            surface(&end.leakage, law, end.width, field, body)
        };
        let at_source = if law == WITHOUT_BODY {
            at(0, gates[0], Dual::constant(0.0), body)
        } else {
            at(0, gates[1], -drain, body)
        };
        [at_source, at(1, gates[0], drain, body - drain)]
    }

    /// Impact ionisation of the channel relative to its current.
    fn impact(&self, channel: &Channel) -> D {
        let (p, length) = (&self.size.p, self.size.d.length);
        let change = heat(self.thermal.change);
        let field = p.esatii * length;
        let by_length = p.sii0 * field / (1.0 + field);
        let by_gate = channel.above * ((channel.drive * p.sii1 + 1.0).recip() + p.sii2);
        let saturation = (change * self.card.plain.tii + 1.0) * p.vdsatii0 - p.lii / length
            + by_gate * by_length / (channel.seen.drain * p.siid + 1.0);
        let excess = channel.seen.drain - saturation;
        let scale = excess * (excess * p.beta0 + p.beta1) + p.beta2;
        let scale = if scale.value < 1e-5 { Dual::constant(1e-5) } else { scale };
        let ratio = exp_clamped(excess / scale) * p.alpha0;
        if ratio.value > 10.0 { Dual::constant(10.0) } else { ratio }
    }

    /// The same for the bipolar transistor alone: `iiimod=1`.
    fn impact_of_bipolar(&self, transport: J, body_drain: J) -> J {
        let (p, length) = (&self.size.p, self.size.d.length);
        let built_in = (warm(self.thermal.change) * self.card.plain.tvbci + 1.0) * p.vbci;
        let across = built_in - body_drain;
        let growth = if across.value > 0.0 {
            exp_clamped(across.powf(p.mbjtii - 1.0) * -p.abjtii)
        } else {
            Dual::constant(1.0)
        };
        transport * across * growth * ((p.cbjtii + p.ebjtii * length) / length)
    }

    fn bipolar(
        &self,
        acting: &Acting<'_>,
        exponentials: [J; 2],
        is_off: bool,
        drain: f64,
    ) -> Transport {
        let none = Dual::constant(0.0);
        if acting.factors.iter().all(|factors| factors.bipolar.value == 0.0) {
            return Transport { emitters: [none; 2], diffusion: [none; 2], transport: none };
        }
        let (d, fixed) = (&self.size.d, &self.fixed.bipolar);
        let area = d.width / d.segments * self.card.plain.tsi;
        let lost = 1.0 - fixed.transport;
        let lost = if self.card.laws.older && lost < 1e-2 { 0.0 } else { lost };
        let injected = [0, 1].map(|index: usize| {
            let level = warm(acting.factors[index].injection) * (exponentials[index] - 1.0);
            if level.value < 1e-5 { none } else { level }
        });
        let emitted = [0, 1].map(|index: usize| {
            let density = warm(acting.factors[index].bipolar) * area;
            density * (exponentials[index] - 1.0) / (injected[index] + 1.0).sqrt()
        });
        let mut transport = none;
        if !is_off && drain != 0.0 {
            let early = (acting.volts[0] + acting.volts[1]) / fixed.early + 1.0;
            let charge = smooth_sum(early, injected[0] + injected[1]);
            let factor = if charge.value < 0.1 { Dual::constant(10.0) } else { charge.recip() };
            let current = warm(acting.factors[1].bipolar) * (area * fixed.current);
            transport = current * fixed.transport * (exponentials[0] - exponentials[1]) * factor;
        }
        Transport {
            emitters: emitted.map(|current| current * (fixed.current * lost)),
            diffusion: emitted.map(|current| current * fixed.charge),
            transport,
        }
    }
}

/// `(x + sqrt(x² + 4 y)) / 2`.
fn smooth_sum(x: J, y: J) -> J {
    if y.value == 0.0 {
        return smooth_max(x, 0.0);
    }
    (x + (x.square() + y * 4.0).sqrt()) * 0.5
}

/// Currents of the parasitic bipolar transistor.
struct Transport {
    /// From the body to the ends, of the part that does not reach the other one.
    emitters: [J; 2],
    diffusion: [J; 2],
    transport: J,
}
