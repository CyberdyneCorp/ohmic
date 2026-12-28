//! What follows from the size of a transistor alone.
//!
//! Derived from `hsm2temp.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::device_error;

use super::card::Card;
use super::instance::Instance;
use super::parameters::{Plain, Sized};
use crate::common::constants::{CHARGE, INTRINSIC, ROOM_SLOPE, SILICON, VACUUM};
use crate::common::{SMALL, above, beyond, under};

/// Micrometres per metre.
const MICRO: f64 = 1e6;
/// Lowest doping, and the width of the bend above it, per cubic metre.
const LEAST_DOPING: f64 = 1e21;
const DOPING_BEND: f64 = 1e4;

/// Geometry, doping and what follows from them, in metres where nothing else
/// is said.
#[derive(Clone, Copy, Debug)]
pub(super) struct Size {
    /// The gate as drawn, with the corrections of the card, for one finger.
    pub(super) gate_length: f64,
    /// The same in micrometres.
    pub(super) length_um: f64,
    pub(super) width_um: f64,
    /// The channel of one finger.
    pub(super) length: f64,
    pub(super) width: f64,
    /// Of all fingers together.
    pub(super) whole_width: f64,
    /// Length for the channel beside the isolation: `lgatesm`.
    pub(super) isolation_length: f64,
    pub(super) isolation_width: f64,
    /// Shift of the threshold of a small gate: `dVthsm`.
    pub(super) small_shift: f64,
    /// Doping: of the substrate, and on average.
    pub(super) substrate: f64,
    pub(super) doping: f64,
    /// Logarithm for the overlap of the pockets.
    pub(super) pocket_overlap: f64,
    /// Twice the Fermi potential at room temperature, with and without the pocket.
    pub(super) bulk_potential: f64,
    pub(super) substrate_potential: f64,
    /// Widths of depletion per root of a volt, with and without the pocket: for
    /// the average doping and for that of the pocket.
    pub(super) depletion: f64,
    pub(super) pocket_depletion: f64,
    /// Oxide without quantum effects, in farads per square metre.
    pub(super) oxide: f64,
    /// Permittivity of the oxide.
    pub(super) permittivity: f64,
    /// Factor of the depletion of the gate: `cnstpgd`.
    pub(super) gate_depletion: f64,
    /// Exponent of the smoothing of the drain voltage: `ddlt`.
    pub(super) smoothing: f64,
    pub(super) mobility: Mobility,
    pub(super) impact: Impact,
    pub(super) parasitic: Parasitic,
    /// Factor of the reduction of the length: `clmmod`.
    pub(super) modulation: f64,
    /// Factor on `vmax`.
    pub(super) velocity: f64,
    /// Fringe capacitance of one side of the gate in farads.
    pub(super) fringe: f64,
    /// `cqyb0`.
    pub(super) lateral: f64,
    /// Resistances of drain and source, and of the gate, in ohm.
    pub(super) series: [f64; 2],
    pub(super) gate_resistance: f64,
}

/// The mobility before the temperature counts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mobility {
    pub(super) coulomb: [f64; 2],
    pub(super) phonon: f64,
    /// Exponent of the scattering at the surface: `muesr`.
    pub(super) surface: f64,
    /// Shares of the charges of bulk and channel in the field: `ndep`, `ninv`.
    pub(super) shares: [f64; 2],
    pub(super) by_drain: f64,
}

/// Impact ionisation.
#[derive(Clone, Copy, Debug)]
pub(super) struct Impact {
    pub(super) by_gate: f64,
    pub(super) by_bulk: f64,
    pub(super) length: f64,
    pub(super) factor: f64,
    pub(super) exponent: f64,
}

/// The current beside the channel: `ptl0`, `pt40` and `gdl0`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Parasitic {
    pub(super) punch: f64,
    pub(super) by_potential: f64,
    pub(super) drift: f64,
}

/// The doping profile.
struct Doping {
    substrate: f64,
    pocket: f64,
    average: f64,
    overlap: f64,
    /// `mueph1` with the variation of the element.
    phonon: f64,
}

/// The mean length of diffusion for this element, and the one that the
/// parameters refer to.
fn diffusion(plain: &Plain, instance: &Instance) -> (Option<f64>, f64) {
    let half = 0.5 * instance.channel.length;
    let reference = 2.0 / (1.0 / (plain.saref + half) + 1.0 / (plain.sbref + half));
    let [a, b, distance] = instance.stress;
    let fingers = instance.fingers;
    let applies = a > 0.0 && b > 0.0 && (fingers == 1.0 || (fingers > 1.0 && distance > 0.0));
    if !applies {
        return (None, reference);
    }
    let mut sum = 0.0;
    let mut offset = 0.0;
    let mut finger = 0.0;
    while finger < fingers {
        sum += 1.0 / (a + half + offset) + 1.0 / (b + half + offset);
        offset += distance + instance.channel.length;
        finger += 1.0;
    }
    (Some(2.0 * fingers / sum), reference)
}

/// The factor of the stress of the isolation on a parameter, from the three
/// parameters for it.
fn by_stress((own, reference): (Option<f64>, f64), [length, share, power]: [f64; 3]) -> f64 {
    let Some(own) = own else { return 1.0 };
    let share = 1.0 / (1.0 + share);
    let at = |distance: f64| 1.0 + share * (length / distance).powf(power);
    at(own) / at(reference)
}

impl Doping {
    fn new(card: &Card, p: &Sized, instance: &Instance, [lg, wg]: [f64; 2], gate: f64) -> Self {
        let plain = &card.plain;
        let stress = diffusion(plain, instance);
        let mut phonon = p.mueph1;
        let (mut substrate, mut pocket) = (p.nsubc, p.nsubp);
        let mut extra = plain.npext * (1.0 + plain.npextw / wg.powf(plain.npextwp));
        if let Some(given) = instance.doping.filter(|_| card.choices.variation) {
            let given = given * 1e6;
            let slope = instance.doping_slope.unwrap_or(plain.mphdfm);
            phonon *= slope * (given / substrate).ln() + 1.0;
            pocket += given - substrate;
            extra += given - substrate;
            substrate = given;
        }
        let [a, b, c] = instance.well;
        let well = a + plain.web * b + plain.wec * c;
        let raised = |doping: f64, by: f64| above(doping + by * well, LEAST_DOPING, DOPING_BEND);
        substrate = raised(substrate, plain.nsubcwpe);
        pocket = raised(pocket, plain.nsubpwpe);
        extra = raised(extra, plain.npextwpe);
        if plain.nsubpfac < 1.0 {
            let factor =
                2.0 * (1.0 - plain.nsubpfac) / plain.nsubpl * lg + 2.0 * plain.nsubpfac - 1.0;
            let factor = under(factor, 1.0, plain.nsubpdlt);
            pocket *= above(factor, plain.nsubpfac, plain.nsubpdlt);
        }
        let at_edge = pocket
            * (1.0 + plain.nsubpw / wg.powf(plain.nsubpwp))
            * by_stress(stress, [p.nsubpsti1, p.nsubpsti2, p.nsubpsti3]);
        let narrow = (1.0 + plain.nsubcw / wg.powf(plain.nsubcwp))
            * (1.0 + plain.nsubcw2 / wg.powf(plain.nsubcwp2));
        substrate *= under(narrow, plain.nsubcmax / substrate, 0.01);
        substrate *= by_stress(stress, [p.nsubcsti1, p.nsubcsti2, p.nsubcsti3]);
        let lp = plain.lp;
        let mut average = if gate > lp {
            (substrate * (gate - lp) + at_edge * lp) / gate
        } else {
            at_edge + (at_edge - substrate) * (lp - gate) / lp
        };
        let tail = beyond(0.5 * gate - lp, 1e-10);
        let reach = plain.lpext.max(0.0);
        average += tail * reach / (tail + reach) * (extra - substrate) / gate;
        let overlap = if gate <= 2.0 * lp {
            ((2.0 * at_edge - (at_edge - substrate) * gate / lp - substrate) / substrate).ln()
        } else {
            0.0
        };
        Self { substrate, pocket, average, overlap, phonon }
    }
}

impl Mobility {
    fn new(plain: &Plain, p: &Sized, phonon: f64, stress: f64, [lg, wg]: [f64; 2]) -> Self {
        let area = lg * wg;
        let phonon = phonon
            * (1.0 + plain.muephw / (wg + plain.muepwd * MICRO).powf(plain.muepwp))
            * (1.0 + plain.muephl / (lg + plain.muepld * MICRO).powf(plain.mueplp))
            * (1.0 + plain.muephw2 / wg.powf(plain.muepwp2))
            * (1.0 + plain.muephl2 / lg.powf(plain.mueplp2))
            * (1.0 + plain.muephs / area.powf(plain.muepsp))
            * stress;
        let (by_length, by_width) = (lg.powf(plain.ndeplp), wg.powf(plain.ndepwp));
        let bulk = p.ndep * by_length / (by_length + plain.ndepl).max(1e-8) * by_width
            / (by_width + plain.ndepw).max(1e-8);
        Self {
            coulomb: [p.muecb0 * lg.powf(plain.muecb0lp), p.muecb1 * lg.powf(plain.muecb1lp)],
            phonon,
            surface: plain.muesr0
                * (1.0 + plain.muesrl / lg.powf(plain.mueslp))
                * (1.0 + plain.muesrw / wg.powf(plain.mueswp)),
            shares: [bulk / SILICON, p.ninv / SILICON],
            by_drain: plain.ninvd * (1.0 + plain.ninvdl / lg.powf(plain.ninvdlp)),
        }
    }
}

impl Impact {
    fn new(plain: &Plain, p: &Sized, gate: f64, width: f64) -> Self {
        let by_width = width.powf(plain.svgswp);
        Self {
            by_gate: p.svgs * (1.0 + plain.svgsl / gate.powf(plain.svgslp)) * by_width
                / (by_width + plain.svgsw),
            by_bulk: p.svbs * (1.0 + plain.svbsl / gate.powf(plain.svbslp)),
            length: plain.slg * (1.0 + plain.slgl / gate.powf(plain.slglp)),
            factor: p.sub1 * (1.0 + plain.sub1l / gate.powf(plain.sub1lp)),
            exponent: p.sub2 * (1.0 + plain.sub2l / gate),
        }
    }
}

/// The exponent of the smoothing of the drain voltage.
fn smoothing(card: &Card, length: f64) -> f64 {
    let plain = &card.plain;
    let limited = |x: f64| x * plain.ddltmax / (x + plain.ddltmax);
    if card.choices.linear_smoothing {
        limited(plain.ddltslp * length) + plain.ddltict + SMALL
    } else {
        limited(plain.ddltslp * length + plain.ddltict) + 1.0
    }
}

/// Resistance of the gate in ohm.
fn gate_resistance(plain: &Plain, instance: &Instance, gate: f64, width: f64) -> f64 {
    let contacts = instance.gate_contacts;
    plain.rshg * (instance.gate_overhang + width / (3.0 * contacts))
        / (contacts * (gate - instance.gate_shortening) * instance.fingers)
}

/// Resistances of drain and source in ohm.
fn series(plain: &Plain, instance: &Instance, width: f64) -> [f64; 2] {
    let ends = [
        (plain.rd, instance.junctions.drain_squares.unwrap_or(0.0)),
        (plain.rs, instance.junctions.source_squares.unwrap_or(0.0)),
    ];
    ends.map(|(own, squares)| plain.rsh.max(0.0) * squares + own.max(0.0) / width)
}

impl Size {
    /// The size of the element `name`. Fails when nothing is left of the channel.
    pub(super) fn new(
        name: &str,
        card: &Card,
        p: &Sized,
        instance: &Instance,
        [lg, wg]: [f64; 2],
    ) -> SimResult<Self> {
        let plain = &card.plain;
        let (gate, gate_width) = (lg / MICRO, wg / MICRO);
        let area = lg * wg;
        let length = gate - 2.0 * (plain.xld + plain.ll / (gate + plain.lld).powf(plain.lln));
        let width =
            gate_width - 2.0 * (plain.xwd + plain.wl / (gate_width + plain.wld).powf(plain.wln));
        if length <= 1e-9 || !length.is_finite() {
            let message = format!("the effective channel length is {length} m, which is too short");
            return Err(device_error(name, message));
        }
        if width <= 0.0 || !width.is_finite() {
            let message = format!("the effective channel width is {width} m");
            return Err(device_error(name, message));
        }
        let doping = Doping::new(card, p, instance, [lg, wg], gate);
        let sound = [doping.substrate, doping.pocket, doping.average];
        if sound.iter().any(|n| !(*n > 0.0 && n.is_finite())) || !doping.overlap.is_finite() {
            let message = "the doping for this size is zero or less; check `nsubcw`, `nsubpw` and \
                           `npextw`";
            return Err(device_error(name, message));
        }
        let whole_width = width * instance.fingers;
        let stress = diffusion(plain, instance);
        let phonon = doping.phonon;
        let mobile = by_stress(stress, [p.muesti1, p.muesti2, p.muesti3]);
        let fermi = |doping: f64| 2.0 / ROOM_SLOPE * (doping / INTRINSIC).ln();
        let depletion = |doping: f64| (2.0 * SILICON / CHARGE / doping).sqrt();
        let permittivity = VACUUM * plain.kappa;
        let mobility = Mobility::new(plain, p, phonon, mobile, [lg, wg]);
        // Its sign reaches a power of the velocity, which only a whole `bb` allows.
        if mobility.phonon <= 0.0 && plain.bb.fract() != 0.0 {
            let message = "the phonon mobility for this size is zero or less, which `bb` does not \
                           allow; check `muephl` and `muephw`";
            return Err(device_error(name, message));
        }
        let isolation_length = gate + plain.wl1 / area.powf(plain.wl1p);
        Ok(Self {
            gate_length: gate,
            length_um: lg,
            width_um: wg,
            length,
            width,
            whole_width,
            isolation_length,
            isolation_width: p.wsti
                * (1.0 + plain.wstil / (isolation_length * MICRO).powf(plain.wstilp))
                * (1.0 + plain.wstiw / wg.powf(plain.wstiwp)),
            small_shift: p.wl2 / area.powf(plain.wl2p),
            substrate: doping.substrate,
            doping: doping.average,
            pocket_overlap: doping.overlap,
            bulk_potential: fermi(doping.average),
            substrate_potential: fermi(doping.substrate),
            depletion: depletion(doping.average),
            pocket_depletion: depletion(doping.pocket),
            oxide: permittivity / plain.tox,
            permittivity,
            gate_depletion: (1.0 + 1.0 / lg).powf(plain.pgd4) * p.pgd1,
            smoothing: smoothing(card, lg),
            mobility,
            impact: Impact::new(plain, p, gate, width),
            parasitic: Parasitic {
                punch: plain.ptl * lg.powf(-plain.ptlp),
                by_potential: plain.pt4 * lg.powf(-plain.pt4p),
                drift: plain.gdl * (lg + plain.gdld * MICRO).powf(-plain.gdlp),
            },
            modulation: 1.0 + lg.powf(plain.clm5) * plain.clm6,
            velocity: (1.0 + plain.vover / lg.powf(plain.voverp))
                * (1.0 + plain.vovers / area.powf(plain.voversp)),
            fringe: crate::common::constants::OXIDE / std::f64::consts::FRAC_PI_2
                * whole_width
                * (1.0 + plain.tpoly / plain.tox).ln(),
            lateral: MICRO * whole_width * plain.xqy1 / lg.powf(plain.xqy2),
            series: series(plain, instance, whole_width),
            gate_resistance: gate_resistance(plain, instance, gate, width),
        })
    }
}
