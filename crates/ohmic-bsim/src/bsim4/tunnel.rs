//! Currents through the oxide, and band-to-band tunnelling where the gate lies
//! over source and drain.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::channel::Flowing;
use super::maths::{HIGHEST, exp_wide, smooth_max, soft_plus};
use super::setup::Setup;
use super::threshold::lift;
use crate::common::exp_clamped;
use crate::version::Bsim4;

/// Factors of tunnelling by electrons: current (A/V²) and exponent (V/m).
const ELECTRONS: [f64; 2] = [4.972_32e-7, 7.456_69e11];
/// The same by holes.
const HOLES: [f64; 2] = [3.425_37e-7, 1.166_45e12];
/// Ratios of the factors of tunnelling in inversion to those of electrons.
const VALENCE: [f64; 2] = [0.756_10, 1.317_24];
/// Smoothness of the change from accumulation to depletion in volts.
pub(super) const ACCUMULATION: f64 = 0.02;

/// Tunnelling through a barrier: `current exp(exponent (a - b v) (1 + c v))`.
#[derive(Clone, Copy, Debug)]
struct Barrier {
    /// Factors of the current and of the exponent.
    current: f64,
    exponent: f64,
    /// Constant, linear and quadratic part of the polynomial.
    polynomial: [f64; 3],
}

impl Barrier {
    fn new(current: f64, exponent: f64, [a, b, c]: [f64; 3]) -> Self {
        Self { current, exponent, polynomial: [a, a * c - b, b * c] }
    }

    /// Transparency for `volts` over the oxide.
    fn at<const N: usize>(&self, volts: Dual<N>) -> Dual<N> {
        let [constant, linear, square] = self.polynomial;
        let polynomial = volts * (linear - volts * square) + constant;
        exp_clamped(polynomial * self.exponent) * self.current
    }
}

/// Currents through the oxide of one finger.
#[derive(Clone, Copy, Debug)]
pub(super) struct Oxide {
    /// Whether tunnelling goes by the voltage of the gate before its depletion.
    whole_gate: bool,
    /// Flat band over the channel in volts, and the body effect in V½.
    flat: f64,
    body_effect: f64,
    channel: Option<ToChannel>,
    /// Into source and drain where the gate lies over them.
    edges: Option<[Barrier; 2]>,
    edge_offset: f64,
    bulk: Option<ToBulk>,
}

/// Tunnelling between gate and channel.
#[derive(Clone, Copy, Debug)]
struct ToChannel {
    barrier: Barrier,
    /// Scale of the turn-on in volts.
    scale: f64,
    /// The threshold without bias, if that of the bias is not used.
    threshold: Option<f64>,
    division: Division,
}

/// How the current of the channel divides between source and drain.
#[derive(Clone, Copy, Debug)]
enum Division {
    /// `pigcd` in 1/V.
    Given(f64),
    /// By the field, with this factor in volts.
    ByField(f64),
}

/// Tunnelling between gate and bulk.
#[derive(Clone, Copy, Debug)]
struct ToBulk {
    accumulation: Barrier,
    accumulation_scale: f64,
    inversion: Barrier,
    inversion_scale: f64,
    /// Voltage over the oxide where it starts in inversion.
    onset: f64,
}

/// Currents between the gate and the channel, seen from the end that acts as
/// the source, and between gate and bulk.
#[derive(Clone, Copy, Debug)]
pub(super) struct Through {
    pub(super) to_source: Dual<3>,
    pub(super) to_drain: Dual<3>,
    pub(super) to_bulk: Dual<3>,
}

impl Oxide {
    /// `None` when all of them are off.
    pub(super) fn new(setup: &Setup<'_>) -> Option<Self> {
        let (card, p, size) = (setup.card, &setup.p, &setup.size);
        let choices = &card.choices;
        if choices.gate_current == 0 && !choices.bulk_current {
            return None;
        }
        let [current, exponent] = if card.polarity > 0.0 { ELECTRONS } else { HOLES };
        let thickness = card.oxide.thickness;
        let thin = |thickness: f64| {
            (card.oxide.reference / thickness).powf(p.ntox) / (thickness * thickness)
        };
        let area = size.weff * size.leff * thin(thickness);
        // Up to version 4.6 the thickness enters twice.
        let sign = if card.release < Bsim4::V4_7 { -thickness * thickness } else { thickness };
        let thermal = if choices.temperature < 2 { setup.thermal } else { setup.nominal_thermal };
        let edge = |length: f64, polynomial| {
            let length = if card.release >= Bsim4::V4_8 { length.max(0.0) } else { length };
            let thickness = thickness * p.poxedge;
            let current = current * size.weff * length * thin(thickness);
            Barrier::new(current, -exponent * thickness, polynomial)
        };
        let gate = choices.gate_current != 0;
        let threshold = card.polarity * setup.vth0;
        Some(Self {
            whole_gate: card.release >= Bsim4::V4_8,
            flat: setup.flat_band(),
            body_effect: setup.k1ox,
            channel: gate.then(|| ToChannel {
                barrier: Barrier::new(
                    current * area,
                    -exponent * thickness,
                    [p.aigc, p.bigc, p.cigc],
                ),
                scale: thermal * p.nigc,
                threshold: (choices.gate_current == 1).then_some(threshold),
                division: if card.given.pigcd {
                    Division::Given(p.pigcd)
                } else {
                    Division::ByField(exponent * sign)
                },
            }),
            edges: gate.then(|| {
                [
                    edge(card.offsets.tunnelling[0], [p.aigs, p.bigs, p.cigs]),
                    edge(card.offsets.tunnelling[1], [p.aigd, p.bigd, p.cigd]),
                ]
            }),
            edge_offset: setup.vfbsd + p.vfbsdoff,
            bulk: choices.bulk_current.then(|| ToBulk::new(setup, area, thermal)),
        })
    }

    /// The current from the gate into the diffusion below it, for `volts`
    /// between them. `end` is 0 for the source and 1 for the drain.
    pub(super) fn edge(&self, end: usize, volts: f64) -> Dual<1> {
        let Some(edges) = &self.edges else {
            return Dual::constant(0.0);
        };
        let [volts] = Dual::variables([volts]);
        let field = ((volts - self.edge_offset).square() + 1e-4).sqrt();
        volts * field * edges[end].at(field)
    }

    /// The other currents, for the voltages `vgs` and `vbs` from the end that
    /// acts as the source.
    pub(super) fn through(&self, at: &Flowing, vgs: Dual<3>, vbs: Dual<3>) -> Through {
        let none = Dual::constant(0.0);
        let mut through = Through { to_source: none, to_drain: none, to_bulk: none };
        let bulk = lift(at.body.bulk);
        let flat = self.flat + bulk - at.gate;
        let accumulated = smooth_max(flat - ACCUMULATION, 4.0 * ACCUMULATION * self.flat.abs());
        let depleted = at.gate - (self.flat - accumulated) - bulk - at.drive;
        let inverted = self.over_depletion(depleted) + at.drive;
        if let Some(channel) = &self.channel {
            let gate = if self.whole_gate { vgs } else { at.gate };
            [through.to_source, through.to_drain] = channel.at(at, gate, inverted);
        }
        if let Some(law) = &self.bulk {
            let gate = if self.whole_gate { vgs - vbs } else { at.gate - bulk };
            // A negative voltage only comes from rounding.
            let accumulated = if accumulated.value < 0.0 { none } else { accumulated };
            through.to_bulk = gate * law.at(flat, accumulated, inverted);
        }
        through
    }

    /// Voltage over the oxide from the charge of the depletion region.
    fn over_depletion(&self, depleted: Dual<3>) -> Dual<3> {
        if self.body_effect == 0.0 {
            return Dual::constant(0.0);
        }
        if depleted.value < 0.0 {
            return -depleted;
        }
        let half = 0.5 * self.body_effect;
        ((depleted + half * half).sqrt() - half) * self.body_effect
    }
}

impl ToChannel {
    /// Currents into the ends that act as source and drain.
    fn at(&self, at: &Flowing, gate: Dual<3>, over_oxide: Dual<3>) -> [Dual<3>; 2] {
        let above = match self.threshold {
            Some(threshold) => at.gate - threshold,
            None => at.gate - at.threshold,
        };
        let whole =
            gate * soft_plus(above, Dual::constant(self.scale)) * self.barrier.at(over_oxide);
        let slope = match self.division {
            Division::Given(slope) => Dual::constant(slope),
            Division::ByField(factor) => {
                let drive = at.drive + 1e-20;
                (1.0 - at.vdseff / drive * 0.5) * factor / drive.square()
            }
        };
        let fall = -slope * at.vdseff;
        let square = fall.square() + 2e-4;
        let exp = exp_clamped(fall);
        let to_source = (exp - fall + (1e-4 - 1.0)) / square;
        let to_drain = (fall * exp - exp + (1.0 + 1e-4)) / square;
        [whole * to_source, whole * to_drain]
    }
}

impl ToBulk {
    fn new(setup: &Setup<'_>, area: f64, thermal: f64) -> Self {
        let p = &setup.p;
        let [current, exponent] = ELECTRONS;
        let (current, exponent) = (current * area, -exponent * setup.card.oxide.thickness);
        Self {
            accumulation: Barrier::new(current, exponent, [p.aigbacc, p.bigbacc, p.cigbacc]),
            accumulation_scale: thermal * p.nigbacc,
            inversion: Barrier::new(
                current * VALENCE[0],
                exponent * VALENCE[1],
                [p.aigbinv, p.bigbinv, p.cigbinv],
            ),
            inversion_scale: thermal * p.nigbinv,
            onset: p.eigbinv,
        }
    }

    /// Conductance for the voltages below the flat band and over the oxide.
    fn at(&self, flat: Dual<3>, accumulated: Dual<3>, inverted: Dual<3>) -> Dual<3> {
        soft_plus(flat, Dual::constant(self.accumulation_scale)) * self.accumulation.at(accumulated)
            + soft_plus(inverted - self.onset, Dual::constant(self.inversion_scale))
                * self.inversion.at(inverted)
    }
}

/// Band-to-band tunnelling from drain or source to the bulk, driven by the
/// gate above them: `gidl` and `gisl`.
#[derive(Clone, Copy, Debug)]
pub(super) struct BandToBand {
    /// Field in V/m by volt.
    per_volt: f64,
    /// Weight of the gate voltage, and the band bending in volts.
    gate: f64,
    bending: f64,
    /// Factor of the current in S m, and exponent in V/m.
    current: f64,
    exponent: f64,
    bulk: BulkEffect,
}

/// Effect of the bulk voltage on it.
#[derive(Clone, Copy, Debug)]
enum BulkEffect {
    /// `gidlmod=0`, with `cgidl` in V³.
    Cubic(f64),
    /// `gidlmod=1`: `kgidl`, `fgidl` and the largest denominator.
    Exponential([f64; 3]),
}

impl BandToBand {
    /// The laws at source and drain; `None` where there is no current.
    pub(super) fn both(setup: &Setup<'_>) -> [Option<Self>; 2] {
        let p = &setup.p;
        [
            Self::new(setup, [p.agisl, p.bgisl, p.cgisl, p.egisl], [p.rgisl, p.kgisl, p.fgisl]),
            Self::new(setup, [p.agidl, p.bgidl, p.cgidl, p.egidl], [p.rgidl, p.kgidl, p.fgidl]),
        ]
    }

    fn new(setup: &Setup<'_>, [a, b, c, e]: [f64; 4], [r, k, f]: [f64; 3]) -> Option<Self> {
        let card = setup.card;
        let newer = card.choices.band_tunnelling == 1;
        if a <= 0.0 || b <= 0.0 || c < 0.0 || (c == 0.0 && !newer) {
            return None;
        }
        let oxide = &card.oxide;
        let (ratio, flat) = if card.choices.other_materials {
            (oxide.substrate / oxide.permittivity, setup.vfbsd)
        } else {
            (3.0, 0.0)
        };
        let highest =
            if card.release >= Bsim4::V4_8 { card.channel.gidlclamp } else { f64::INFINITY };
        Some(Self {
            per_volt: 1.0 / (ratio * oxide.thickness),
            gate: if newer { r } else { 1.0 },
            bending: e - flat,
            current: a * setup.size.weff_cj,
            exponent: b,
            bulk: if newer {
                BulkEffect::Exponential([k, f, highest])
            } else {
                BulkEffect::Cubic(c)
            },
        })
    }

    /// The current of one finger into the bulk, for the voltage `above` of the
    /// diffusion over its counterpart, the effective gate voltage `gate` and
    /// the bulk voltage `bulk` over the diffusion.
    pub(super) fn at(&self, above: Dual<3>, gate: Dual<3>, bulk: Dual<3>) -> Dual<3> {
        let field = (above - gate * self.gate - self.bending) * self.per_volt;
        if field.value <= 0.0 {
            return Dual::constant(0.0);
        }
        let effect = match self.bulk {
            BulkEffect::Cubic(_) if bulk.value > 0.0 => return Dual::constant(0.0),
            BulkEffect::Cubic(c) => {
                let cube = -bulk * bulk.square();
                cube / (cube + c)
            }
            BulkEffect::Exponential([k, f, highest]) => bulk_factor(bulk - f, k, highest),
        };
        field * exp_wide(field.recip() * -self.exponent) * self.current * effect
    }
}

/// `exp(k / x)` with `x` of at most `highest`.
fn bulk_factor(x: Dual<3>, k: f64, highest: f64) -> Dual<3> {
    if k == 0.0 {
        return Dual::constant(1.0);
    }
    let x = if x.value > highest { Dual::constant(highest) } else { x };
    if x.value == 0.0 || k / x.value >= 100.0 {
        return Dual::constant(HIGHEST);
    }
    (k / x).exp()
}
