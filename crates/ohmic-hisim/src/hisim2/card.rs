//! What a model card of HiSIM2 says.
//!
//! Units, defaults and which switches exclude each other are derived from
//! `hsm2set.c` of HiSIM2 2.8.0 of Hiroshima University and STARC, and changed;
//! see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::{CELSIUS, Reader};

use super::parameters::{Kind, Plain, Scales, Sized};
use crate::common::InverseSize;

/// Square centimetres per square metre, and so on.
const PER_AREA: f64 = 1e4;
const PER_VOLUME: f64 = 1e6;
const PER_LENGTH: f64 = 1e2;

/// Where the resistances of source and drain are: `corsrd`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Resistances {
    /// Nowhere.
    None,
    /// In the equations of the channel, which are solved with them.
    Solved,
    /// In a formula for the current, with that of the drain only.
    Formula,
    /// At nodes of the circuit.
    Nodes,
}

/// The switches.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches of the card")]
pub(super) struct Choices {
    pub(super) resistances: Resistances,
    /// The channel is doped like source and drain: `codep`.
    pub(super) depletion: bool,
    /// The threshold follows the potential at the source: `corecip`.
    pub(super) reciprocal: bool,
    /// `coddlt`.
    pub(super) linear_smoothing: bool,
    /// Impact ionisation: `coisub`.
    pub(super) impact: bool,
    /// Tunnelling through the oxide: `coiigs`.
    pub(super) tunnelling: bool,
    /// Leakage at the surface of drain and source: `cogidl`.
    pub(super) surface_leakage: bool,
    /// The channel beside the isolation: `coisti`.
    pub(super) isolation: bool,
    /// Overlap charges that follow the potential: `coovlp`.
    pub(super) overlap: bool,
    /// Whether they reach the terminals: `coadov`.
    pub(super) adds_overlap: bool,
    /// Whether the overlap is solved, by the value of `coqovsm`.
    pub(super) overlap_solution: OverlapSolution,
    /// The charge that the lateral field induces: `coqy`.
    pub(super) lateral: bool,
    /// The charge of the channel lags behind: `conqs`.
    pub(super) lags: bool,
    /// Flicker, thermal and induced noise: `coflick`, `cothrml`, `coign`.
    pub(super) flicker: bool,
    pub(super) thermal: bool,
    pub(super) induced: bool,
    /// `nsubcdfm` of the element counts: `codfm`.
    pub(super) variation: bool,
    /// Resistances of gate and substrate: `corg`, `corbnet`.
    pub(super) gate_resistance: bool,
    pub(super) substrate_resistance: bool,
}

/// How the potential below an overlap is found: `coqovsm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OverlapSolution {
    /// By a formula without an inversion layer.
    WithoutInversion,
    /// By iterations.
    Exact,
    /// By a formula.
    Formula,
}

/// A card.
#[derive(Clone, Debug)]
pub(super) struct Card {
    /// 1 for `nmos`, -1 for `pmos`.
    pub(super) polarity: f64,
    pub(super) choices: Choices,
    pub(super) plain: Plain,
    scales: Scales,
    /// `tnom` in kelvin.
    pub(super) nominal: f64,
    /// Whether the card gives `cgso` and `cgdo`.
    pub(super) gives_overlap: [bool; 2],
    /// Parameters that the card gives and that have no effect with its switches.
    idle: Vec<(&'static str, &'static str)>,
}

impl Choices {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let depletion = r.choice(&["codep"], &[0, 1])? == 1;
        let resistances = match r.choice(&["corsrd"], &[0, 1, 2, -1])? {
            1 if depletion => {
                let message = "`corsrd` = 1 is not possible with `codep` = 1, use -1";
                return Err(r.error(message));
            }
            1 => Resistances::Solved,
            2 => Resistances::Formula,
            -1 => Resistances::Nodes,
            _ => Resistances::None,
        };
        let reciprocal = !depletion && r.choice(&["corecip"], &[1, 0])? == 1;
        let on = |r: &mut Reader<'_>, name| r.choice(&[name], &[0, 1]).map(|value| value == 1);
        Ok(Self {
            resistances,
            depletion,
            reciprocal,
            linear_smoothing: r.choice(&["coddlt"], &[1, 0])? == 1,
            impact: on(r, "coisub")?,
            tunnelling: on(r, "coiigs")?,
            surface_leakage: on(r, "cogidl")?,
            isolation: on(r, "coisti")? && !depletion,
            overlap: r.choice(&["coovlp"], &[1, 0])? == 1,
            adds_overlap: r.choice(&["coadov"], &[1, 0])? == 1,
            overlap_solution: match r.choice(&["coqovsm"], &[1, 0, 2])? {
                0 => OverlapSolution::WithoutInversion,
                2 => OverlapSolution::Formula,
                _ => OverlapSolution::Exact,
            },
            lateral: on(r, "coqy")? && !reciprocal,
            lags: on(r, "conqs")?,
            flicker: on(r, "coflick")?,
            thermal: on(r, "cothrml")? && !depletion,
            induced: on(r, "coign")? && !depletion,
            variation: on(r, "codfm")?,
            gate_resistance: on(r, "corg")?,
            substrate_resistance: on(r, "corbnet")?,
        })
    }
}

/// Brings the parameters that do not depend on the size to metres.
fn in_metres(plain: &mut Plain) {
    let p = plain;
    for density in [
        &mut p.npext,
        &mut p.nsubcwpe,
        &mut p.nsubpwpe,
        &mut p.npextwpe,
        &mut p.nsubcmax,
        &mut p.ndepm,
    ] {
        *density *= PER_VOLUME;
    }
    for (length, power) in [
        (&mut p.ll, p.lln),
        (&mut p.wl, p.wln),
        (&mut p.svgsl, p.svgslp),
        (&mut p.svgsw, p.svgswp),
        (&mut p.svbsl, p.svbslp),
        (&mut p.slgl, p.slglp),
        (&mut p.sub1l, p.sub1lp),
        (&mut p.slg, 1.0),
        (&mut p.sub2l, 1.0),
        (&mut p.ovslp, 1.0),
        (&mut p.gleak7, 2.0),
        (&mut p.dly3, 2.0),
    ] {
        *length /= PER_LENGTH.powf(power);
    }
    p.cit *= PER_AREA;
    for field in [&mut p.glksd3, &mut p.gleak4, &mut p.gleak5] {
        *field *= PER_LENGTH;
    }
}

/// Brings the parameters for one size to metres.
fn sized_in_metres(p: &mut Sized) {
    for density in [&mut p.nsubc, &mut p.nsubp, &mut p.nsti, &mut p.nover] {
        *density *= PER_VOLUME;
    }
    for length in [
        &mut p.nsubpsti1,
        &mut p.nsubcsti1,
        &mut p.muesti1,
        &mut p.vmax,
        &mut p.glksd1,
        &mut p.nfalp,
    ] {
        *length /= PER_LENGTH;
    }
    for field in [&mut p.glksd2, &mut p.gleak2, &mut p.glkb2, &mut p.gidl2] {
        *field *= PER_LENGTH;
    }
    p.wfc *= PER_AREA;
    p.nftrp *= PER_AREA;
    p.gidl1 /= PER_LENGTH.sqrt();
}

/// What has no effect with these switches, and why.
fn idle(card: &ModelCard, choices: &Choices) -> Vec<(&'static str, &'static str)> {
    let given = |name: &str| card.params.number(name).is_some_and(|value| value != 0.0);
    let mut idle = Vec::new();
    let mut add = |applies: bool, names: &[&'static str], why: &'static str| {
        if applies {
            idle.extend(names.iter().filter(|name| given(name)).map(|name| (*name, why)));
        }
    };
    add(
        true,
        &["coiprv", "copprv", "bypass", "byptol", "info", "noise", "show", "depvtmp"],
        "the results do not depend on it",
    );
    add(
        choices.reciprocal,
        &["sc2", "scp2", "sc4", "coqy", "bs1", "bs2"],
        "it only counts with `corecip` = 0",
    );
    add(
        choices.depletion,
        &["corecip", "coisti", "cothrml", "coign", "ibpc1"],
        "it only counts with `codep` = 0",
    );
    add(
        !choices.depletion,
        &["ndepm", "tndep", "depmue0", "depmueph1", "depvmax", "depleak", "depeta"],
        "it only counts with `codep` = 1",
    );
    add(choices.induced && !choices.thermal, &["coign"], "it only counts with `cothrml` = 1");
    idle
}

impl Card {
    /// Reads the card for the element `instance`.
    pub(super) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        Self::parse(&mut Reader::model(instance, card), card)
    }

    /// Reads the card, and leaves in `reader` which names it has.
    pub(super) fn parse(reader: &mut Reader<'_>, card: &ModelCard) -> SimResult<Self> {
        let polarity = if card.kind == "pmos" { -1.0 } else { 1.0 };
        let choices = Choices::read(reader)?;
        let kind = Kind {
            polarity,
            depletion: choices.depletion,
            linear_smoothing: choices.linear_smoothing,
        };
        let mut plain = Plain::read(reader, kind)?;
        let mut scales = Scales::read(reader, kind)?;
        // The choice of the model has used it, and it may be a text such as 2.8.0.
        let _ = reader.number(&["version"]);
        reader.ignore(&[
            "level", "lmin", "lmax", "wmin", "wmax", "coiprv", "copprv", "bypass", "byptol",
            "info", "noise", "show", "coerrrep", "corecip", "depvtmp",
        ])?;
        let nominal = reader.or(&["tnom"], 27.0)? + CELSIUS;
        check(reader, &plain, &scales, polarity)?;
        if choices.reciprocal {
            scales.sc2 = Default::default();
            scales.scp2 = Default::default();
            scales.sc4 = Default::default();
        }
        plain.nsubpfac = plain.nsubpfac.clamp(0.2, 1.0);
        plain.nsubpdlt = plain.nsubpdlt.clamp(1e-50, 0.1);
        plain.ndepm = plain.ndepm.clamp(5e15, 2e17);
        plain.tndep = plain.tndep.clamp(1e-7, 1e-6);
        in_metres(&mut plain);
        let gives = |name| card.params.number(name).is_some();
        Ok(Self {
            polarity,
            choices,
            plain,
            scales,
            nominal,
            gives_overlap: [gives("cgso"), gives("cgdo")],
            idle: idle(card, &choices),
        })
    }

    /// Parameters without an effect, and why.
    pub(super) fn idle(&self) -> &[(&'static str, &'static str)] {
        &self.idle
    }

    /// The parameters for a gate of `length` by `width` micrometres.
    pub(super) fn at(&self, [length, width]: [f64; 2]) -> Sized {
        let plain = &self.plain;
        let size = InverseSize::new([length, width], [plain.lbinn, plain.wbinn]);
        let mut sized = self.scales.at(size);
        sized_in_metres(&mut sized);
        sized.vfbc *= 1.0 + plain.vfbcl / length.powf(plain.vfbclp);
        sized
    }
}

/// Refuses values that the equations divide by or take the logarithm of.
fn check(r: &Reader<'_>, plain: &Plain, scales: &Scales, polarity: f64) -> SimResult<()> {
    let positive = [
        ("tox", plain.tox),
        ("kappa", plain.kappa),
        ("bb", plain.bb),
        ("ddltmax", plain.ddltmax),
        ("vzadd0", plain.vzadd0),
        ("pzadd0", plain.pzadd0),
        ("nsubpl", plain.nsubpl),
        ("gleak5", plain.gleak5),
        ("depbb", plain.depbb),
        ("pb", plain.pb),
        ("pbsw", plain.pbsw),
        ("pbswg", plain.pbswg),
        ("njsw", plain.njsw),
        ("nj", scales.nj.base),
        ("vmax", scales.vmax.base),
        ("nsubc", scales.nsubc.base),
        ("nsubp", scales.nsubp.base),
        ("nsti", scales.nsti.base),
        ("muesr1", scales.muesr1.base),
    ];
    for (name, value) in positive {
        if value <= 0.0 {
            return Err(r.error(format!("`{name}` must be greater than zero, but it is {value}")));
        }
    }
    for (name, value) in [("mj", plain.mj), ("mjsw", plain.mjsw), ("mjswg", plain.mjswg)] {
        if !(0.0..1.0).contains(&value) {
            return Err(
                r.error(format!("`{name}` must be at least 0 and below 1, but it is {value}"))
            );
        }
    }
    if plain.vgsmin * polarity >= 0.0 {
        let sign = if polarity > 0.0 { "negative" } else { "positive" };
        let value = plain.vgsmin;
        return Err(r.error(format!("`vgsmin` must be {sign} here, but it is {value}")));
    }
    for (name, value) in [("lp", plain.lp), ("scp21", plain.scp21), ("nover", scales.nover.base)] {
        if value < 0.0 {
            return Err(r.error(format!("`{name}` must be zero or more, but it is {value}")));
        }
    }
    Ok(())
}
