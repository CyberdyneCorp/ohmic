//! What follows from the size of a transistor alone.
//!
//! Derived from `hsmhv2temp.c` of HiSIM_HV 2.2.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::device_error;

use super::card::Card;
use super::instance::Instance;
use super::parameters::{Plain, Sized};
use crate::common::constants::{CHARGE, INTRINSIC, OXIDE, ROOM_SLOPE, SILICON, VACUUM};
use crate::common::{SMALL, Stress, above, under};

/// Micrometres per metre.
pub(super) const MICRO: f64 = 1e6;
/// Largest exponent of a factor for the length.
const LARGEST_EXPONENT: f64 = 80.0;

/// Geometry, doping and what follows from them, in metres where nothing else
/// is said.
#[derive(Clone, Copy, Debug)]
pub(super) struct Size {
    /// The gate as drawn, with the corrections of the card, for one finger.
    pub(super) gate_length: f64,
    /// Its width in micrometres.
    pub(super) width_um: f64,
    /// The channel of one finger.
    pub(super) length: f64,
    pub(super) width: f64,
    pub(super) fingers: f64,
    /// Of all fingers together: for the current, the charges and the drift region.
    pub(super) whole_width: f64,
    pub(super) charge_width: f64,
    pub(super) drift_width: f64,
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
    /// Widths of depletion per root of a volt, for the average doping and for
    /// that of the pocket.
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
    pub(super) series: Series,
    pub(super) drift: Drift,
    pub(super) heating: Heating,
    /// In ohm.
    pub(super) gate_resistance: f64,
}

/// The mobility before the temperature counts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mobility {
    pub(super) phonon: f64,
    /// Exponent of the scattering at the surface: `muesr`.
    pub(super) surface: f64,
    /// Shares of the charges of bulk and channel in the field: `ndep`, `ninv`.
    pub(super) shares: [f64; 2],
    pub(super) by_drain: f64,
}

/// Impact ionisation in the channel, and in the drift region.
#[derive(Clone, Copy, Debug)]
pub(super) struct Impact {
    pub(super) by_gate: f64,
    pub(super) by_bulk: f64,
    pub(super) length: f64,
    pub(super) factor: f64,
    pub(super) exponent: f64,
    /// `subld1` and `subld2`.
    pub(super) in_drift: [f64; 2],
    /// `ibpc1`.
    pub(super) by_bulk_rise: f64,
}

/// The current beside the channel: `ptl0`, `pt40` and `gdl0`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Parasitic {
    pub(super) punch: f64,
    pub(super) by_potential: f64,
    pub(super) drift: f64,
}

/// Resistances of drain and source, in ohm and ohm metres.
#[derive(Clone, Copy, Debug)]
pub(super) struct Series {
    /// Of the diffusions of source and drain: `rs0`, `rd0`.
    pub(super) sheet: [f64; 2],
    /// Factors of the drift regions of source and drain on `rs` and `rd`.
    pub(super) factors: [f64; 2],
    /// Those on `rdvd`.
    pub(super) by_drain: [f64; 2],
    /// `rd23` for this size.
    pub(super) inside: f64,
}

/// The drift region: `cordrift=1`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drift {
    /// `Ldrift`, and the lengths of the overlaps with source and drain.
    pub(super) length: f64,
    pub(super) overlaps: [f64; 2],
    /// Factors on `rdrmue` and `rdrvmax`.
    pub(super) mobility: f64,
    pub(super) velocity: f64,
    /// `Xmax`, `kdep` and `kjunc`.
    pub(super) depth: f64,
    pub(super) below_gate: f64,
    pub(super) at_junction: f64,
}

/// The way of the heat for one transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Heating {
    /// Factor on `rth0`, and the capacitance in joules per kelvin.
    pub(super) resistance: f64,
    pub(super) capacitance: f64,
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

impl Doping {
    fn new(
        card: &Card,
        p: &Sized,
        instance: &Instance,
        stress: Stress,
        width: f64,
        gate: f64,
    ) -> Self {
        let plain = &card.plain;
        let mut phonon = p.mueph1;
        let (mut substrate, mut pocket, mut extra) = (p.nsubc, p.nsubp, p.npext);
        if let Some(given) = instance.doping.filter(|_| card.choices.variation) {
            let given = given * 1e6;
            phonon *= plain.mphdfm * (given / substrate).ln() + 1.0;
            pocket += given - substrate;
            extra += given - substrate;
            substrate = given;
        }
        let at_edge = pocket
            * (1.0 + plain.nsubp0 / width.powf(plain.nsubwp))
            * stress.factor([p.nsubpsti1, p.nsubpsti2, p.nsubpsti3]);
        substrate *= 1.0 + plain.nsubcw / width.powf(plain.nsubcwp);
        let lp = plain.lp;
        let mut average = if gate > lp {
            (substrate * (gate - lp) + at_edge * lp) / gate
        } else {
            at_edge + (at_edge - substrate) * (lp - gate) / lp
        };
        let tail = 0.5 * gate - lp;
        let reach = 1.0 / (1.0 / tail + 1.0 / plain.lpext);
        average += reach.max(0.0) * (extra - substrate) / gate;
        let overlap = if gate <= 2.0 * lp {
            ((2.0 * at_edge - (at_edge - substrate) * gate / lp - substrate) / substrate).ln()
        } else {
            0.0
        };
        Self { substrate, pocket, average, overlap, phonon }
    }

    fn check(&self, name: &str) -> SimResult<()> {
        // The potential of the bulk needs more carriers than pure silicon has.
        let sound = [(self.substrate, INTRINSIC), (self.average, INTRINSIC), (self.pocket, 0.0)];
        if sound.iter().any(|(n, least)| !(n > least && n.is_finite())) || !self.overlap.is_finite()
        {
            let message = "the doping for this size is too low; check `nsubcw`, `nsubp0` and \
                           `nsubcdfm`";
            return Err(device_error(name, message));
        }
        Ok(())
    }
}

impl Mobility {
    fn new(plain: &Plain, p: &Sized, phonon: f64, [lg, wg]: [f64; 2]) -> Self {
        let by_length = lg.powf(plain.ndeplp);
        Self {
            phonon: phonon
                * (1.0 + plain.muephw / wg.powf(plain.muepwp))
                * (1.0 + plain.muephl / lg.powf(plain.mueplp))
                * (1.0 + plain.muephs / (lg * wg).powf(plain.muepsp)),
            surface: plain.muesr0
                * (1.0 + plain.muesrl / lg.powf(plain.mueslp))
                * (1.0 + plain.muesrw / wg.powf(plain.mueswp)),
            shares: [p.ndep * by_length / (by_length + plain.ndepl) / SILICON, p.ninv / SILICON],
            by_drain: plain.ninvd * (1.0 + plain.ninvdw / wg.powf(plain.ninvdwp)),
        }
    }

    /// The sign of the phonon mobility reaches a power of the velocity, which only a
    /// whole `bb` allows.
    fn check(&self, name: &str, plain: &Plain) -> SimResult<()> {
        if self.phonon <= 0.0 && plain.bb.fract() != 0.0 {
            let message = "the phonon mobility for this size is zero or less, which `bb` does not \
                           allow; check `muephl` and `muephw`";
            return Err(device_error(name, message));
        }
        Ok(())
    }
}

impl Impact {
    fn new(plain: &Plain, p: &Sized, gate: f64, width: f64) -> Self {
        let by_width = width.powf(plain.svgswp);
        let lg = gate * MICRO;
        let in_drift = plain.subld1 * (1.0 + plain.subld1l / lg.powf(plain.subld1lp));
        Self {
            by_gate: p.svgs * (1.0 + plain.svgsl / gate.powf(plain.svgslp)) * by_width
                / (by_width + plain.svgsw),
            by_bulk: p.svbs * (1.0 + plain.svbsl / gate.powf(plain.svbslp)),
            length: plain.slg * (1.0 + plain.slgl / gate.powf(plain.slglp)),
            factor: p.sub1 * (1.0 + plain.sub1l / gate.powf(plain.sub1lp)),
            exponent: p.sub2 * (1.0 + plain.sub2l / gate),
            in_drift: [in_drift, plain.subld2],
            by_bulk_rise: p.ibpc1 * (1.0 + plain.ibpc1l / lg.powf(plain.ibpc1lp)),
        }
    }
}

/// The exponent of the smoothing of the drain voltage.
fn smoothing(card: &Card, length: f64) -> f64 {
    let plain = &card.plain;
    let limited = |x: f64| {
        let x = x.max(0.0);
        x * plain.ddltmax / (x + plain.ddltmax)
    };
    if card.choices.linear_smoothing {
        limited(plain.ddltslp * length) + plain.ddltict + SMALL
    } else {
        limited(plain.ddltslp * length + plain.ddltict) + 1.0
    }
}

/// The lengths that the element or the card gives, in metres.
struct Lengths {
    /// Overlaps with source and drain: `lovers` and `loverld`.
    overlaps: [f64; 2],
    /// `ldrift1s` and `ldrift2s`, `ldrift1` and `ldrift2`.
    drifts: [[f64; 2]; 2],
}

impl Lengths {
    fn new(card: &Card, instance: &Instance) -> Self {
        let plain = &card.plain;
        let [lover, lovers, loverld, first, second, first_source, second_source] = instance.own;
        let [gives_lover, gives_lovers, gives_first, gives_second] = card.gives_source;
        let at_drain = loverld.unwrap_or(plain.loverld);
        let drain = [first.unwrap_or(plain.ldrift1), second.unwrap_or(plain.ldrift2)];
        let symmetric = card.choices.symmetric;
        // A symmetric transistor has at the source what the drain has.
        let other = |own: Option<f64>, given: bool, value: f64, drain: f64| {
            own.unwrap_or(if symmetric && !given { drain } else { value })
        };
        let near = other(lover, gives_lover, plain.lover, at_drain);
        Self {
            overlaps: [other(lovers, gives_lovers, plain.lovers, near), at_drain],
            drifts: [
                [
                    other(first_source, gives_first, plain.ldrift1s, drain[0]),
                    other(second_source, gives_second, plain.ldrift2s, drain[1]),
                ],
                drain,
            ],
        }
    }
}

impl Series {
    fn new(
        card: &Card,
        p: &Sized,
        instance: &Instance,
        lengths: &Lengths,
        [lg, wg]: [f64; 2],
    ) -> Self {
        let plain = &card.plain;
        let area = lg * wg;
        let ends = &instance.junctions;
        let by_length = |factor: f64, power: f64| (-factor * lg.powf(power)).min(LARGEST_EXPONENT);
        let by_drift = |[first, second]: [f64; 2]| {
            (first * p.rdslp1 * MICRO + p.rdict1) * (second * plain.rdslp2 * MICRO + plain.rdict2)
        };
        let drifts = lengths.drifts.map(by_drift);
        // The original leaves both at zero without `rd` and `rs`.
        let counts = p.rd > 0.0 || p.rs > 0.0;
        let for_drain = if counts && p.rdvd != 0.0 {
            by_length(plain.rdvdl, plain.rdvdlp).exp()
                * (1.0 + plain.rdvds / area.powf(plain.rdvdsp))
        } else {
            0.0
        };
        let whole = 1.0 + plain.rds / area.powf(plain.rdsp);
        let by_drain = std::array::from_fn(|end| {
            let factor = for_drain * drifts[end];
            let overlap = lengths.overlaps[end] * MICRO;
            let line = 1.0 + plain.rdov11 - plain.rdov11 / (plain.rdov12 + SMALL) * overlap;
            let bent = above(line * factor, factor, 10e-3);
            let bent = under(bent, factor * (plain.rdov11 + 1.0), 50e-6);
            above(bent + (1.0 - p.rdov13) * overlap * factor, 0.0, 50e-6)
        });
        let inside = if p.rd23 == 0.0 {
            0.0
        } else {
            let value = p.rd23
                * (1.0 + plain.rd23s / area.powf(plain.rd23sp))
                * by_length(plain.rd23l, plain.rd23lp).exp();
            crate::common::beyond(value, 1e-8)
        };
        Self {
            sheet: [ends.source_squares, ends.drain_squares]
                .map(|squares| plain.rsh.max(0.0) * squares.unwrap_or(1.0)),
            factors: drifts.map(|by_drift| whole * by_drift),
            by_drain,
            inside,
        }
    }
}

impl Drift {
    fn new(
        plain: &Plain,
        p: &Sized,
        lengths: &Lengths,
        substrate: f64,
        [lg, wg]: [f64; 2],
    ) -> Self {
        let nover = p.nover;
        let [_, [first, second]] = lengths.drifts;
        Self {
            length: first + second,
            overlaps: lengths.overlaps,
            mobility: 1.0 + plain.rdrmuel / lg.powf(plain.rdrmuelp),
            velocity: (1.0 + plain.rdrvmaxw / wg.powf(plain.rdrvmaxwp))
                * (1.0 + plain.rdrvmaxl / lg.powf(plain.rdrvmaxlp)),
            depth: plain.rdrdjunc.hypot(plain.xldld),
            below_gate: 2.0 * SILICON / (CHARGE * nover),
            at_junction: 2.0 * SILICON / CHARGE * substrate / (nover + substrate) / nover,
        }
    }
}

/// The channel and the whole widths of the gate, or an error when nothing is
/// left of it.
fn channel_of(name: &str, plain: &Plain, gate: f64, gate_width: f64) -> SimResult<[f64; 4]> {
    let by_length = plain.ll / (gate + plain.lld).powf(plain.lln);
    let by_width = plain.wl / (gate_width + plain.wld).powf(plain.wln);
    let length = gate - (plain.xld + plain.xldld + 2.0 * by_length);
    if length <= 1e-9 || !length.is_finite() {
        let message = format!(
            "the effective channel length is {length} m, which is too short; `xld` and `xldld` \
             count for it"
        );
        return Err(device_error(name, message));
    }
    let [width, charges, drift] =
        [plain.xwd, plain.xwdc, plain.xwdld].map(|by| gate_width - 2.0 * (by + by_width));
    if [width, charges, drift].iter().any(|width| !(*width > 0.0 && width.is_finite())) {
        let message = format!("the effective channel width is {width} m; check `xwd`");
        return Err(device_error(name, message));
    }
    Ok([length, width, charges, drift])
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
        let gate = lg / MICRO;
        let area = lg * wg;
        let [length, width, charge_width, drift_width] = channel_of(name, plain, gate, wg / MICRO)?;
        let fingers = instance.fingers;
        let stress = Stress::new(
            [plain.saref, plain.sbref],
            instance.channel.length,
            fingers,
            instance.stress,
        );
        let doping = Doping::new(card, p, instance, stress, wg, gate);
        doping.check(name)?;
        let fermi = |doping: f64| 2.0 / ROOM_SLOPE * (doping / INTRINSIC).ln();
        let depletion = |doping: f64| (2.0 * SILICON / CHARGE / doping).sqrt();
        let phonon = doping.phonon * stress.factor([p.muesti1, p.muesti2, p.muesti3]);
        let mobility = Mobility::new(plain, p, phonon, [lg, wg]);
        mobility.check(name, plain)?;
        let permittivity = VACUUM * plain.kappa;
        let isolation_length = gate + plain.wl1 / area.powf(plain.wl1p);
        let lengths = Lengths::new(card, instance);
        let whole_width = width * fingers;
        Ok(Self {
            gate_length: gate,
            width_um: wg,
            length,
            width,
            fingers,
            whole_width,
            charge_width: charge_width * fingers,
            drift_width: drift_width * fingers,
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
            velocity: (1.0 + p.vover / lg.powf(plain.voverp))
                * (1.0 + plain.vovers / area.powf(plain.voversp)),
            fringe: OXIDE / std::f64::consts::FRAC_PI_2
                * whole_width
                * (1.0 + plain.tpoly / plain.tox).ln(),
            lateral: MICRO * whole_width * plain.xqy1 / lg.powf(plain.xqy2),
            series: Series::new(card, p, instance, &lengths, [lg, wg]),
            drift: Drift::new(plain, p, &lengths, doping.substrate, [lg, wg]),
            heating: Heating {
                resistance: fingers.powf(-plain.rth0nf) / whole_width
                    * (1.0 + plain.rth0w / wg.powf(plain.rth0wp)),
                capacitance: plain.cth0 * whole_width,
            },
            gate_resistance: gate_resistance(plain, instance, gate, width),
        })
    }
}

/// Resistance of the gate in ohm.
fn gate_resistance(plain: &Plain, instance: &Instance, gate: f64, width: f64) -> f64 {
    let contacts = instance.gate_contacts;
    plain.rshg * (instance.gate_overhang + width / (3.0 * contacts))
        / (contacts * (gate - instance.gate_shortening) * instance.fingers)
}
