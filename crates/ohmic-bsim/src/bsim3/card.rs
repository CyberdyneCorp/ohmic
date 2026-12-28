//! What a model card of BSIM3 says.
//!
//! Derived from `b3set.c` and `b3mpar.c` of BSIM3 3.0 to 3.3.0 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::{ModelCard, ParamValue};
use ohmic_models::kit::{CELSIUS, Reader};

use super::parameters::{Defaults, Scales};
use super::releases;
use crate::common::constants::{OXIDE, PI};
use crate::common::{Partition, Scaled, switch};
use crate::version::Bsim3;

/// Dopings above these are in 1/m^3, all others in 1/cm^3.
const DOPINGS: [(&str, f64); 8] = [
    ("nch", 1e20),
    ("lnch", 1e20),
    ("wnch", 1e20),
    ("pnch", 1e20),
    ("ngate", 1.000_001e24),
    ("lngate", 1e23),
    ("wngate", 1e23),
    ("pngate", 1e23),
];

/// Both spellings of the threshold voltage and its dependences on the size.
const THRESHOLD: [[&str; 2]; 4] =
    [["vth0", "vtho"], ["lvth0", "lvtho"], ["wvth0", "wvtho"], ["pvth0", "pvtho"]];

/// Which of the parameters are given that others are worked out from.
#[derive(Clone, Copy, Debug)]
pub(super) struct Given {
    pub(super) k1: bool,
    pub(super) k2: bool,
    pub(super) gamma1: bool,
    pub(super) gamma2: bool,
    pub(super) nch: bool,
    pub(super) vbx: bool,
    pub(super) vth0: bool,
    pub(super) vfb: bool,
}

/// How the effective length or width differs from the drawn one:
/// `offset + by_length / l^a + by_width / w^b + by_both / (l^a w^b)` at each side.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shrink {
    pub(super) offset: f64,
    pub(super) by_length: f64,
    pub(super) by_width: f64,
    pub(super) by_both: f64,
    /// `a` and `b`.
    pub(super) exponents: [f64; 2],
}

/// Voltages and temperature coefficients of one part of a junction.
#[derive(Clone, Copy, Debug)]
pub(super) struct JunctionPart {
    /// Zero-bias capacitance in F/m^2, or in F/m along an edge.
    pub(super) capacitance: f64,
    pub(super) potential: f64,
    pub(super) grading: f64,
    /// Relative change of the capacitance and fall of the potential per kelvin.
    pub(super) capacitance_slope: f64,
    pub(super) potential_slope: f64,
}

/// The junctions of drain and source.
#[derive(Clone, Copy, Debug)]
pub(super) struct JunctionCard {
    /// Saturation current in A/m^2, and along the edge in A/m: `js`, `jsw`.
    pub(super) saturation: f64,
    pub(super) edge_saturation: f64,
    /// Emission coefficient and temperature exponent: `nj`, `xti`.
    pub(super) emission: f64,
    pub(super) exponent: f64,
    /// Current above which the exponential becomes a line: `ijth`.
    pub(super) largest: f64,
    /// Voltage above which it becomes a line in 3.0 and 3.1.
    pub(super) tangent: Option<f64>,
    /// Whether its current follows the temperature, as from 3.1 on.
    pub(super) follows_temperature: bool,
    pub(super) bottom: JunctionPart,
    pub(super) edge: JunctionPart,
    pub(super) gate_edge: JunctionPart,
}

/// Sizes and resistances of drain and source for `acm`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Diffusion {
    /// `acm`.
    pub(super) method: i32,
    /// Whether `acm=12` works out the sizes that the element does not give:
    /// `calcacm`.
    pub(super) own_sizes: bool,
    /// `hdif`, `ldif` and `ld` in metres.
    pub(super) half_length: f64,
    pub(super) lightly_doped: f64,
    pub(super) under_gate: f64,
    /// Factor on the drawn width: `wmlt`.
    pub(super) width_factor: f64,
    /// Sheet resistance in ohms per square: `rsh`.
    pub(super) sheet: f64,
    /// Of drain and source: `rd` and `rs`, then `rdc` and `rsc`.
    pub(super) resistances: [f64; 2],
    pub(super) contacts: [f64; 2],
}

/// Noise parameters.
#[derive(Clone, Copy, Debug)]
pub(super) struct NoiseCard {
    pub(super) law: i32,
    /// `noia`, `noib` and `noic`.
    pub(super) traps: [f64; 3],
    pub(super) saturation_field: f64,
    pub(super) frequency_exponent: f64,
    pub(super) current_exponent: f64,
    pub(super) coefficient: f64,
    /// Offset of the length: `lintnoi`.
    pub(super) length_offset: f64,
}

/// A parsed model card.
#[derive(Clone, Debug)]
pub(super) struct Card {
    pub(super) release: Bsim3,
    /// 1 for `nmos`, -1 for `pmos`.
    pub(super) polarity: f64,
    pub(super) mobility_law: i32,
    pub(super) charge_law: i32,
    pub(super) partition: Option<Partition>,
    /// Defaults of the elements: `nqsmod` and `acnqsmod`.
    pub(super) transient_nqs: i32,
    pub(super) small_signal_nqs: i32,
    /// Whether sizes that scale parameters are in micrometres.
    pub(super) micrometres: bool,
    /// Whether to look for doubtful values: `paramchk`.
    pub(super) thorough: bool,
    /// Thickness of the oxide in metres, and that at which `k1` and `k2` were found.
    pub(super) oxide: f64,
    pub(super) reference_oxide: f64,
    /// Temperature of the parameters in kelvin.
    pub(super) nominal: Option<f64>,
    pub(super) scales: Scales,
    pub(super) given: Given,
    /// Change of the drawn length and width: `xl` and `xw`.
    pub(super) mask: [f64; 2],
    /// Factor on the drawn length: `lmlt` of 3.2.
    pub(super) length_factor: f64,
    pub(super) length: Shrink,
    pub(super) width: Shrink,
    /// The same for the charges.
    pub(super) charge_length: Shrink,
    pub(super) charge_width: Shrink,
    /// Overlap of the gate over source and drain in F/m of width, and over the
    /// bulk in F/m of length: `cgso`, `cgdo` and `cgbo`.
    pub(super) overlaps: [f64; 3],
    pub(super) junctions: JunctionCard,
    pub(super) diffusion: Diffusion,
    pub(super) noise: NoiseCard,
}

impl Card {
    /// Reads `card` for `instance`, which asks for `release`.
    pub(super) fn read(instance: &str, card: &ModelCard, release: Bsim3) -> SimResult<Self> {
        let (card, _) = releases::known(card, release);
        let card = &in_centimetres(&card);
        Self::parse(&mut Reader::model(instance, card), &card.kind, release)
    }

    /// Reads the parameters. Those it does not know are left over in `reader`.
    pub(super) fn parse(r: &mut Reader<'_>, kind: &str, release: Bsim3) -> SimResult<Self> {
        let polarity = if kind == "pmos" { -1.0 } else { 1.0 };
        let is_newest = release == Bsim3::V3_3;
        let mobility_law = switch(r, "mobmod", &[1, 2, 3])?.unwrap_or(1);
        let oxide = r.positive(&["tox"], 150e-10)?;
        let defaults = Defaults {
            polarity,
            mobility_law,
            lowest_body: if release == Bsim3::V3_0 { -5.0 } else { -3.0 },
            drout: r.or(&["drout"], 0.56)?,
            fringe: 2.0 * OXIDE / PI * (1.0 + 0.4e-6 / oxide).ln(),
        };
        let given = given(r)?;
        let mut scales = Scales::read(r, &defaults)?;
        scales.vth0 = Scaled::read_any(r, THRESHOLD, scales.vth0.base)?;
        if release == Bsim3::V3_0 && scales.u0.base > 1.0 {
            // Its dependences on the size are in m^2/Vs in either case.
            scales.u0.base /= 1e4;
        }
        let [[length, charge_length], [width, charge_width]] = shrinks(r)?;
        // 3.0 has no overlap of the gate over the bulk by default, and no negative one.
        let (bulk_overlap, least) = if release == Bsim3::V3_0 {
            (0.0, 0.0)
        } else {
            (charge_width.offset, f64::NEG_INFINITY)
        };
        let overlaps = overlaps(r, &scales, oxide, charge_length.offset, bulk_overlap, least)?;
        let (charge_laws, charge_law) = releases::charge_laws(release);
        // The choice of model and bin has used these. A version may be a text,
        // so what this gives does not matter.
        let _ = r.number(&["level", "version", "lmin", "lmax", "wmin", "wmax"]);
        Ok(Self {
            release,
            polarity,
            mobility_law,
            charge_law: switch(r, "capmod", charge_laws)?.unwrap_or(charge_law),
            partition: Partition::of(r.or(&["xpart"], 0.0)?),
            transient_nqs: switch(r, "nqsmod", &[0, 1])?.unwrap_or(0),
            small_signal_nqs: if is_newest {
                switch(r, "acnqsmod", &[0, 1])?.unwrap_or(0)
            } else {
                0
            },
            micrometres: r.or(&["binunit"], 1.0)? == 1.0,
            thorough: r.or(&["paramchk"], 0.0)? == 1.0,
            oxide,
            reference_oxide: r.positive(&["toxm"], oxide)?,
            nominal: r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS),
            scales,
            given,
            mask: [r.or(&["xl"], 0.0)?, r.or(&["xw"], 0.0)?],
            length_factor: if is_newest { 1.0 } else { r.positive(&["lmlt"], 1.0)? },
            length,
            width,
            charge_length,
            charge_width,
            overlaps,
            junctions: junctions(r, release)?,
            diffusion: diffusion(r)?,
            noise: noise(r, polarity, release)?,
        })
    }

    /// Capacitance of the oxide in F/m^2.
    pub(super) fn oxide_capacitance(&self) -> f64 {
        OXIDE / self.oxide
    }
}

/// The card with every doping in 1/cm^3.
pub(super) fn in_centimetres(card: &ModelCard) -> ModelCard {
    let mut card = card.clone();
    for (name, limit) in DOPINGS {
        if let Some(value) = card.params.number(name).filter(|value| *value > limit) {
            card.params.set(name, ParamValue::Number(value * 1e-6));
        }
    }
    card
}

fn given(r: &mut Reader<'_>) -> SimResult<Given> {
    let mut has = |names: &[&'static str]| r.number(names).map(|value| value.is_some());
    Ok(Given {
        k1: has(&["k1"])?,
        k2: has(&["k2"])?,
        gamma1: has(&["gamma1"])?,
        gamma2: has(&["gamma2"])?,
        nch: has(&["nch"])?,
        vbx: has(&["vbx"])?,
        vth0: has(&["vth0", "vtho"])?,
        vfb: has(&["vfb"])?,
    })
}

/// The laws of length and width, each for the current and the charge.
fn shrinks(r: &mut Reader<'_>) -> SimResult<[[Shrink; 2]; 2]> {
    let length = Shrink {
        offset: r.or(&["lint"], 0.0)?,
        by_length: r.or(&["ll"], 0.0)?,
        by_width: r.or(&["lw"], 0.0)?,
        by_both: r.or(&["lwl"], 0.0)?,
        exponents: [r.or(&["lln"], 1.0)?, r.or(&["lwn"], 1.0)?],
    };
    let charge_length = Shrink {
        offset: r.or(&["dlc"], length.offset)?,
        by_length: r.or(&["llc"], length.by_length)?,
        by_width: r.or(&["lwc"], length.by_width)?,
        by_both: r.or(&["lwlc"], length.by_both)?,
        ..length
    };
    let width = Shrink {
        offset: r.or(&["wint"], 0.0)?,
        by_length: r.or(&["wl"], 0.0)?,
        by_width: r.or(&["ww"], 0.0)?,
        by_both: r.or(&["wwl"], 0.0)?,
        exponents: [r.or(&["wln"], 1.0)?, r.or(&["wwn"], 1.0)?],
    };
    let charge_width = Shrink {
        offset: r.or(&["dwc"], width.offset)?,
        by_length: r.or(&["wlc"], width.by_length)?,
        by_width: r.or(&["wwc"], width.by_width)?,
        by_both: r.or(&["wwlc"], width.by_both)?,
        ..width
    };
    Ok([[length, charge_length], [width, charge_width]])
}

/// `cgso`, `cgdo` and `cgbo`, where `length` and `width` are `dlc` and `dwc` and
/// `least` bounds the first two.
fn overlaps(
    r: &mut Reader<'_>,
    scales: &Scales,
    oxide: f64,
    length: f64,
    width: f64,
    least: f64,
) -> SimResult<[f64; 3]> {
    let per_area = OXIDE / oxide;
    let has_length = r.number(&["dlc"])?.is_some() && length > 0.0;
    let default = |lightly_doped: f64| {
        if has_length {
            (length * per_area - lightly_doped).max(least)
        } else {
            0.6 * scales.xj.base * per_area
        }
    };
    Ok([
        r.or(&["cgso"], default(scales.cgsl.base))?,
        r.or(&["cgdo"], default(scales.cgdl.base))?,
        r.or(&["cgbo"], 2.0 * width * per_area)?,
    ])
}

fn junctions(r: &mut Reader<'_>, release: Bsim3) -> SimResult<JunctionCard> {
    let bottom = JunctionPart {
        capacitance: r.or(&["cj"], 5e-4)?,
        potential: r.or(&["pb"], 1.0)?,
        grading: r.fraction(&["mj"], 0.5)?,
        capacitance_slope: r.or(&["tcj"], 0.0)?,
        potential_slope: r.or(&["tpb"], 0.0)?,
    };
    let edge = JunctionPart {
        capacitance: r.or(&["cjsw"], 5e-10)?,
        potential: r.or(&["pbsw"], 1.0)?,
        grading: r.fraction(&["mjsw"], 0.33)?,
        capacitance_slope: r.or(&["tcjsw"], 0.0)?,
        potential_slope: r.or(&["tpbsw"], 0.0)?,
    };
    let gate_edge = JunctionPart {
        capacitance: r.or(&["cjswg"], edge.capacitance)?,
        potential: r.or(&["pbswg"], edge.potential)?,
        grading: r.fraction(&["mjswg"], edge.grading)?,
        capacitance_slope: r.or(&["tcjswg"], 0.0)?,
        potential_slope: r.or(&["tpbswg"], 0.0)?,
    };
    Ok(JunctionCard {
        saturation: r.or(&["js"], 1e-4)?,
        edge_saturation: r.or(&["jsw"], 0.0)?,
        emission: r.positive(&["nj"], 1.0)?,
        exponent: r.or(&["xti"], 3.0)?,
        largest: r.magnitude(&["ijth"], 0.1)?,
        tangent: (release < Bsim3::V3_2).then_some(0.5),
        follows_temperature: release >= Bsim3::V3_1,
        bottom,
        edge,
        gate_edge,
    })
}

fn diffusion(r: &mut Reader<'_>) -> SimResult<Diffusion> {
    let method = switch(r, "acm", &[0, 1, 2, 3, 11, 12, 13])?.unwrap_or(0);
    Ok(Diffusion {
        method,
        own_sizes: r.or(&["calcacm"], 0.0)? > 0.0 && method == 12,
        half_length: r.or(&["hdif"], 0.0)?,
        lightly_doped: r.or(&["ldif"], 0.0)?,
        under_gate: r.or(&["ld"], 0.0)?,
        width_factor: r.or(&["wmlt"], 1.0)?,
        sheet: r.magnitude(&["rsh"], 0.0)?,
        resistances: [r.magnitude(&["rd"], 0.0)?, r.magnitude(&["rs"], 0.0)?],
        contacts: [r.magnitude(&["rdc"], 0.0)?, r.magnitude(&["rsc"], 0.0)?],
    })
}

fn noise(r: &mut Reader<'_>, polarity: f64, release: Bsim3) -> SimResult<NoiseCard> {
    let is_newest = release == Bsim3::V3_3;
    let laws: &[i32] = match release {
        Bsim3::V3_0 => &[1, 2],
        Bsim3::V3_3 => &[1, 2, 3, 4, 5, 6],
        _ => &[1, 2, 3, 4],
    };
    let traps = if polarity > 0.0 { [1e20, 5e4, -1.4e-12] } else { [9.9e18, 2.4e3, 1.4e-12] };
    Ok(NoiseCard {
        law: switch(r, "noimod", laws)?.unwrap_or(1),
        traps: [r.or(&["noia"], traps[0])?, r.or(&["noib"], traps[1])?, r.or(&["noic"], traps[2])?],
        saturation_field: r.or(&["em"], 4.1e7)?,
        frequency_exponent: r.or(&["ef"], 1.0)?,
        current_exponent: r.or(&["af"], 1.0)?,
        coefficient: r.or(&["kf"], 0.0)?,
        length_offset: if is_newest { r.or(&["lintnoi"], 0.0)? } else { 0.0 },
    })
}
