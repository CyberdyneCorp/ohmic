//! Constants of one transistor of BSIMSOI 4.4 that no voltage changes.
//!
//! Derived from `b4soitemp.c` and `b4soiset.c` of BSIMSOI 4.4 of the UC Berkeley
//! BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::super::instance::Instance;
use super::super::maths::exp_continued;
use super::card::Card;
use super::eot;
use super::size::{LongChannel, ROOT_CHARGE, Size, thermal_voltage};
use super::thermal::Thermal;
use crate::common::constants::{CHARGE, OXIDE, SILICON};

/// Leakage by the field at the surface of one end: `agidl` to `fgidl`, or
/// those of `gisl`.
#[derive(Clone, Copy, Debug)]
pub(super) struct SurfaceLeakage {
    pub(super) a: f64,
    pub(super) b: f64,
    pub(super) c: f64,
    pub(super) e: f64,
    pub(super) r: f64,
    pub(super) k: f64,
    pub(super) f: f64,
}

/// Drain or source.
#[derive(Clone, Copy, Debug)]
pub(super) struct End {
    /// Width of the junction in metres.
    pub(super) width: f64,
    pub(super) leakage: SurfaceLeakage,
    /// Emission coefficients of the diffusion, of the recombination in both
    /// directions and of the tunnelling, and the voltages of the last two.
    pub(super) ideal: f64,
    pub(super) recombining: [f64; 2],
    pub(super) recombination_voltage: f64,
    pub(super) tunnelling: f64,
    pub(super) tunnelling_voltage: f64,
    /// Capacitance of the junction in farads, its potential in volts, and its
    /// grading, with the changes of the first two per kelvin.
    pub(super) capacitance: [f64; 2],
    pub(super) potential: [f64; 2],
    pub(super) grading: f64,
    /// Overlap with the gate in farads: the fixed and the lightly doped part.
    pub(super) overlap: [f64; 2],
    /// Area through which the gate tunnels, with the factor of the current.
    pub(super) tunnel: f64,
    /// Capacitance to the substrate in accumulation, at least, and at the edge.
    pub(super) back: [f64; 3],
}

/// The charge between drain or source and the substrate.
#[derive(Clone, Copy, Debug)]
pub(super) struct Back {
    /// Flat band and threshold in volts, and where the two parts meet.
    pub(super) flat_band: f64,
    pub(super) threshold: f64,
    pub(super) middle: f64,
    /// Relative position of that: `asd`.
    pub(super) position: f64,
    /// Whether accumulation is at the lower voltage.
    pub(super) falls: bool,
}

/// The parasitic bipolar transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bipolar {
    /// Share of the emitter current that reaches the collector.
    pub(super) transport: f64,
    /// Factors of the current for the length, and of the stored charge.
    pub(super) current: f64,
    pub(super) charge: f64,
    pub(super) early: f64,
}

/// All constants.
#[derive(Clone, Debug)]
pub(super) struct Fixed {
    pub(super) long: LongChannel,
    /// Source and drain.
    pub(super) ends: [End; 2],
    pub(super) back: Back,
    pub(super) bipolar: Bipolar,
    /// Characteristic length in metres.
    pub(super) litl: f64,
    /// Capacitances of the buried oxide and of the film in F/m², and the charge
    /// of the depleted film in C/m².
    pub(super) box_capacitance: f64,
    pub(super) film_capacitance: f64,
    pub(super) film_charge: f64,
    /// Flat band of the gate over drain and source in volts.
    pub(super) end_flat_band: f64,
    /// `eta0` and the shift of the threshold by `dvtp2` and `dvtp3`.
    pub(super) eta0: f64,
    pub(super) pocket: f64,
    /// Area of the channel for tunnelling in m² with the factors of the current.
    pub(super) tunnel: [f64; 2],
    pub(super) tunnel_ratio: f64,
    pub(super) tunnel_area: f64,
    /// Thickness of the oxide for the charges in metres.
    pub(super) charge_thickness: f64,
    /// Debye length in metres.
    pub(super) debye: f64,
    /// The flat band of `capmod=3` in volts without self-heating.
    pub(super) flat_band: f64,
    /// Root of the potential of the surface at the ambient temperature.
    pub(super) ambient_root: f64,
    /// For `mobmod=4`: a shift of the drive, and the drive at the threshold.
    pub(super) mobility_shift: f64,
    pub(super) mobility_drive: f64,
    /// Conductance of the gate in siemens.
    pub(super) gate: f64,
    /// Resistances of the body and of its contact in ohm.
    pub(super) body: [f64; 2],
    /// Thermal resistance in K/W and capacitance in J/K.
    pub(super) heat: [f64; 2],
}

/// Factor and exponent of tunnelling by electrons and by holes.
pub(super) const ELECTRONS: [f64; 2] = [3.425_37e-7, 1.166_45e12];
pub(super) const HOLES: [f64; 2] = [4.972_32e-7, 7.456_69e11];

impl Fixed {
    /// `thermal` is that at the ambient temperature.
    pub(super) fn new(card: &Card, size: &Size, instance: &Instance, thermal: &Thermal) -> Self {
        let (p, c, d) = (&size.p, &card.plain, &size.d);
        let contacts = &instance.contacts;
        let long =
            LongChannel::new(card, size, thermal.potential.value, instance.channel.threshold_shift);
        let nominal = card.nominal.unwrap_or(instance.temperature.nominal);
        let litl = if card.laws.material {
            (super::thermal::scale(card) * p.xj * card.thickness).sqrt()
        } else {
            (3.0 * 3.9 / card.permittivity * p.xj * c.tox).sqrt()
        };
        let thickness = if card.laws.material { c.etsi } else { c.tsi };
        let ratio =
            |edge: f64| (c.toxref / (c.toxqm * edge)).powf(c.ntox) / (c.toxqm * edge).powi(2);
        let carriers = if card.polarity > 0.0 { HOLES } else { ELECTRONS };
        let area = d.width / d.segments * d.length;
        let tunnel_area = if card.laws.older {
            0.0
        } else {
            contacts.tunnel_area.unwrap_or(contacts.gate_area) / d.fingers
        };
        let charge_thickness = if card.laws.material {
            eot::thickness(card, size, thermal, &long, nominal)
        } else {
            c.tox - c.dtoxcv
        };
        let resistance = if c.rbody == 0.0 {
            0.0
        } else {
            contacts.factor.unwrap_or(card.body_factor) * c.rbody * c.rhalo
                / (2.0 * c.rbody + c.rhalo * d.length)
                * d.width
                / d.segments
                / d.fingers
        };
        let heat_width = (d.width + c.wth0) / d.segments * d.fingers;
        let [resistive, capacitive] = instance.thermal(card.heat);
        Self {
            ends: ends(card, size, instance, Back::least(card, size, thermal)),
            back: Back::new(card, size, thermal),
            bipolar: Bipolar::new(card, size),
            litl,
            box_capacitance: OXIDE / c.tbox,
            film_capacitance: SILICON / thickness,
            film_charge: CHARGE * card.scales.nch.base * (1.0 + p.lpe0 / d.length) * 1e6 * c.tsi,
            end_flat_band: end_flat_band(card, size, thermal, nominal),
            eta0: p.eta0 + size.stress.shifts[2],
            pocket: p.dvtp2 / d.length.powf(p.dvtp3),
            tunnel: [carriers[0] * (area + tunnel_area) * ratio(1.0), -carriers[1] * c.toxqm],
            tunnel_ratio: ratio(1.0),
            tunnel_area,
            charge_thickness,
            debye: (card.film * thermal_voltage(nominal) / (CHARGE * p.nch * 1e6)).sqrt() / 3.0,
            flat_band: flat_band(card, size, thermal, &long, charge_thickness)
                + card.polarity * instance.channel.threshold_shift,
            ambient_root: thermal.root.value,
            mobility_shift: {
                let above =
                    card.polarity * long.threshold - long.flat_band - thermal.potential.value;
                let factor = if card.polarity > 0.0 { 2.0 } else { 2.5 };
                (factor * above).max(0.0)
            },
            mobility_drive: mobility_drive(card, size, thermal, nominal),
            gate: gate_conductance(card, size, instance),
            body: [resistance, contacts.squares * c.rbsh],
            heat: [resistive / heat_width, capacitive * heat_width],
            long,
        }
    }
}

fn gate_conductance(card: &Card, size: &Size, instance: &Instance) -> f64 {
    let (c, d) = (&card.plain, &size.d);
    let ohms = c.rshg * (c.xgw + d.width / d.segments / 3.0 / c.ngcon)
        / (c.ngcon * d.fingers * (instance.channel.length - c.xgl));
    if ohms > 0.0 { 1.0 / ohms } else { 1e3 }
}

/// Of the gate over drain and source.
fn end_flat_band(card: &Card, size: &Size, thermal: &Thermal, nominal: f64) -> f64 {
    let (p, c) = (&size.p, &card.plain);
    let voltage = thermal_voltage(nominal);
    if !card.laws.material {
        return if p.ngate > 0.0 { voltage * (p.ngate / 1e20).ln() } else { 0.0 };
    }
    let half_gap = 0.5 * (c.bg0sub - c.tbgasub * nominal * nominal / (nominal + c.tbgbsub));
    let level = (voltage * (p.nsd / thermal.intrinsic.value).ln()).min(half_gap);
    c.phig - (c.easub + half_gap - card.polarity * level)
}

/// Theta of a characteristic length: `x + 2 x²` with `x = exp(-by / (2 length))`.
pub(super) fn theta(by: f64, length: f64) -> f64 {
    super::super::maths::short_channel(Dual::<1>::constant(-0.5 * by / length)).value
}

/// `vfbzb`: the flat band of a wide and long channel at zero bias of the body.
fn flat_band(card: &Card, size: &Size, thermal: &Thermal, long: &LongChannel, toxp: f64) -> f64 {
    let (p, d) = (&size.p, &size.d);
    let [potential, root] = [thermal.potential.value, thermal.root.value];
    let barrier = thermal.built_in.value - potential;
    let length = (super::thermal::scale(card) * card.thickness * thermal.depth.value).sqrt();
    let narrow = p.dvt0w * theta(p.dvt1w * d.width * d.length, length) * barrier;
    let short = p.dvt0 * theta(p.dvt1 * d.length, length) * barrier;
    let lateral = long.k1_oxide * ((1.0 + p.lpe0 / d.length).sqrt() - 1.0) * root
        + (p.kt1 + p.kt1l / d.length) * thermal.change.value;
    // Without the changes by the isolation and by the element.
    let threshold = card.polarity * long.plain_threshold - narrow - short
        + p.k3 * toxp * potential / (d.width + p.w0)
        + lateral;
    let k1 = if card.laws.older { long.k1 } else { long.plain_k1 };
    threshold - potential - k1 * root
}

/// The drive at the threshold for `mobmod=4`.
fn mobility_drive(card: &Card, size: &Size, thermal: &Thermal, nominal: f64) -> f64 {
    let p = &size.p;
    if card.laws.mobility != 4 {
        return 1.0;
    }
    let length = (super::thermal::scale(card) * card.thickness * thermal.depth.value).sqrt();
    // Not the usual sum: the original has a quotient here.
    let growth = p.dvt1 * size.d.length / length;
    let theta = if growth < 100.0 {
        let e = growth.exp();
        e / ((e - 1.0).powi(2) + 2.0 * e * super::super::maths::SMALLEST)
    } else {
        1.0 / (super::super::maths::LARGEST - 2.0)
    };
    let share = p.nfactor * card.film / thermal.depth.value + p.cdsc * theta + p.cit;
    let factor = swing(share / card.oxide);
    let voltage = factor * thermal_voltage(nominal);
    let exponent = exp_continued(Dual::<1>::constant((p.voff / voltage).min(100.0))).value;
    let share = super::size::share(p.minv);
    let slope = share + exponent * card.oxide / thermal.depletion.value * factor;
    voltage * std::f64::consts::LN_2 / slope
}

/// `1 + x`, and above zero for any `x`.
pub(super) fn swing(x: f64) -> f64 {
    if x >= -0.5 { 1.0 + x } else { (1.0 + 3.0 * x) / (3.0 + 8.0 * x) }
}

fn ends(card: &Card, size: &Size, instance: &Instance, least: f64) -> [End; 2] {
    let (p, c, d) = (&size.p, &card.plain, &size.d);
    let (contacts, junctions) = (&instance.contacts, &instance.junctions);
    let oxide = c.toxqm * p.poxedge;
    let ratio = (c.toxref / oxide).powf(c.ntox) / (oxide * oxide);
    let factor = if card.polarity > 0.0 { HOLES[0] } else { ELECTRONS[0] };
    let edge = c.csdesw * (cfrcoeff(c.cfrcoeff) * (1.0 + c.tsi / c.tbox)).ln();
    let fixed = |overlap: f64| overlap + c.cf;
    let end = |side: Side| {
        let width = d.width / d.segments + side.extra;
        let charge_width = d.charge_width / d.segments + side.extra;
        let capacitance = side.capacitance[0] * charge_width * c.tsi * d.fingers / 1e-7;
        let perimeter =
            if side.capacitance[0] > 0.0 { side.perimeter.max(d.width) } else { side.perimeter };
        End {
            width,
            leakage: side.leakage,
            ideal: side.emission[0],
            recombining: [side.emission[1], side.emission[2]],
            recombination_voltage: side.voltages[0],
            tunnelling: side.emission[3],
            tunnelling_voltage: side.voltages[1],
            capacitance: [capacitance, capacitance * side.capacitance[1]],
            potential: [side.potential[0].max(0.1), side.potential[1]],
            grading: side.grading,
            overlap: [fixed(side.overlap[0]) * charge_width, side.overlap[1] * charge_width],
            tunnel: factor * width * d.tunnel_length * ratio,
            back: [
                OXIDE / c.tbox * side.area,
                least * side.area,
                edge * (perimeter - instance.channel.width).max(0.0),
            ],
        }
    };
    [
        end(Side {
            extra: contacts.source_perimeter,
            leakage: SurfaceLeakage {
                a: p.agisl,
                b: p.bgisl,
                c: p.cgisl,
                e: p.egisl,
                r: p.rgisl,
                k: p.kgisl,
                f: p.fgisl,
            },
            emission: [p.ndiode, p.nrecf0, p.nrecr0, p.ntun],
            voltages: [p.vrec0, p.vtun0],
            capacitance: [c.cjswg, c.tcjswg],
            potential: [c.pbswg, c.tpbswg],
            grading: c.mjswg,
            overlap: [card.checked(card.overlaps[1]), p.cgsl],
            area: junctions.source_area.unwrap_or(0.0),
            perimeter: junctions.source_perimeter.unwrap_or(0.0),
        }),
        end(Side {
            extra: contacts.drain_perimeter,
            leakage: SurfaceLeakage {
                a: p.agidl,
                b: p.bgidl,
                c: p.cgidl,
                e: p.egidl,
                r: p.rgidl,
                k: p.kgidl,
                f: p.fgidl,
            },
            emission: [p.ndioded, p.nrecf0d, p.nrecr0d, p.ntund],
            voltages: [p.vrec0d, p.vtun0d],
            capacitance: [c.cjswgd, c.tcjswgd],
            potential: [c.pbswgd, c.tpbswgd],
            grading: c.mjswgd,
            overlap: [card.checked(card.overlaps[0]), p.cgdl],
            area: junctions.drain_area.unwrap_or(0.0),
            perimeter: junctions.drain_perimeter.unwrap_or(0.0),
        }),
    ]
}

/// What the card and the element say about one end.
struct Side {
    extra: f64,
    leakage: SurfaceLeakage,
    emission: [f64; 4],
    voltages: [f64; 2],
    capacitance: [f64; 2],
    potential: [f64; 2],
    grading: f64,
    overlap: [f64; 2],
    area: f64,
    perimeter: f64,
}

fn cfrcoeff(given: f64) -> f64 {
    if (1.0..=2.0).contains(&given) { given } else { 1.0 }
}

impl Bipolar {
    fn new(card: &Card, size: &Size) -> Self {
        let (p, c, length) = (&size.p, &card.plain, size.d.length);
        let diffusion = c.ln.max(1e-15);
        let exponent = Dual::<1>::constant(-0.5 * length * length / diffusion / diffusion);
        let ratio = p.lbjt0 * (1.0 / length + 1.0 / diffusion);
        Self {
            transport: exp_continued(exponent).value,
            current: ratio.powf(p.nbjt),
            charge: 1.0 + c.ldif0 * ratio.powf(p.ndif),
            early: (p.vabjt + p.aely * length).max(1.0),
        }
    }
}

impl Back {
    fn new(card: &Card, size: &Size, thermal: &Thermal) -> Self {
        let (p, c) = (&size.p, &card.plain);
        let (voltage, carriers) = (thermal.voltage.value, thermal.intrinsic.value);
        let doping = p.nsub.abs();
        let flat_band = if card.given.vsdfb {
            p.vsdfb
        } else if p.nsub > 0.0 {
            -card.polarity * (voltage * (1e20 * p.nsub / carriers / carriers).ln() - 0.3)
        } else {
            -card.polarity * (voltage * (1e20 / doping).ln() + 0.3)
        };
        let bending = 2.0 * voltage * (doping / carriers).ln();
        let root_charge =
            if card.laws.material { (2.0e6 * CHARGE * card.film).sqrt() } else { ROOT_CHARGE };
        let gamma = root_charge * doping.sqrt() / (OXIDE / c.tbox);
        let falls = (p.nsub > 0.0) == (card.polarity > 0.0);
        let step = bending + gamma * bending.sqrt();
        let threshold = match (card.given.vsdth, falls) {
            (true, _) => p.vsdth,
            (false, true) => flat_band + step,
            (false, false) => flat_band - step,
        };
        let middle = if falls {
            flat_band + c.asd * (threshold - flat_band)
        } else {
            threshold + c.asd * (flat_band - threshold)
        };
        Self { flat_band, threshold, middle, position: c.asd, falls }
    }

    /// The least capacitance in F/m²: `csdmin`.
    pub(super) fn least(card: &Card, size: &Size, thermal: &Thermal) -> f64 {
        if let Some(given) = card.given.csdmin {
            return given;
        }
        let oxide = OXIDE / card.plain.tbox;
        let doping = size.p.nsub.abs();
        let bending = 2.0 * thermal.voltage.value * (doping / thermal.intrinsic.value).ln();
        let depth = (2.0 * card.film * bending / (CHARGE * doping * 1e6)).sqrt();
        let depletion = card.film / depth;
        depletion * oxide / (depletion + oxide)
    }
}
