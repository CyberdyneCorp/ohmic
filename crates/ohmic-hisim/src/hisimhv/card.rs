//! What a model card of HiSIM_HV says.
//!
//! Units, defaults and which switches exclude each other are derived from
//! `hsmhv2set.c` of HiSIM_HV 2.2.0 of Hiroshima University and STARC, and
//! changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::{CELSIUS, Reader};

use super::parameters::{Kind, Plain, Scales, Sized};
use crate::common::overlap_layer::OverlapSolution;
use crate::common::{InverseSize, Scaled};

/// Square centimetres per square metre, and so on.
const PER_AREA: f64 = 1e4;
const PER_VOLUME: f64 = 1e6;
const PER_LENGTH: f64 = 1e2;

/// Which resistances there are: `corsrd` and `cordrift`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Resistances {
    None,
    /// At nodes of the circuit, by the voltages outside: `corsrd=1`.
    Outer,
    /// In a formula for the current: `corsrd=2`.
    Formula,
    /// Both: `corsrd=3`.
    Both,
    /// That of the drift region, by its own physics: `cordrift=1`.
    Drift,
}

impl Resistances {
    /// Whether the resistances at nodes follow the voltages outside.
    pub(super) fn are_outer(self) -> bool {
        matches!(self, Self::Outer | Self::Both)
    }

    /// Whether the current has a formula with one.
    pub(super) fn are_inside(self) -> bool {
        matches!(self, Self::Formula | Self::Both)
    }
}

/// The switches.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches of the card")]
pub(super) struct Choices {
    pub(super) resistances: Resistances,
    /// The channel is doped like source and drain: `codep`.
    pub(super) depletion: bool,
    /// Source and drain are alike: `cosym`.
    pub(super) symmetric: bool,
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
    /// Overlap charges of source and drain that follow the potential: `coovlps`
    /// and `coovlp`.
    pub(super) overlaps: [bool; 2],
    /// Whether they reach the terminals: `coadov`.
    pub(super) adds_overlap: bool,
    /// Whether the overlap is solved: `coqovsm`.
    pub(super) overlap_solution: OverlapSolution,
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
    /// The transistor heats itself: `coselfheat`.
    pub(super) heats: bool,
    /// The fifth node is the substrate: `cosubnode`.
    pub(super) substrate_node: bool,
    /// What follows the heat of the transistor itself: `cotemp`.
    pub(super) heat_dependence: i32,
}

/// The parameters of the junction of source or drain.
#[derive(Clone, Copy, Debug)]
pub(super) struct JunctionCard {
    /// `js0`, `js0sw`, `nj`, `cisbk` and `vdiffj`.
    pub(super) scaled: [Scaled; 5],
    /// The others, in the order of `junction_names`.
    pub(super) plain: [f64; 16],
}

/// Their names with a suffix: first those that depend on the size.
macro_rules! junction_names {
    ($suffix:literal) => {
        (
            junction_names!(@scaled $suffix; "js0", "js0sw", "nj", "cisbk", "vdiffj"),
            junction_names!(@plain $suffix; "njsw", "xti", "cj", "cjsw", "cjswg", "mj", "mjsw",
                "mjswg", "pb", "pbsw", "pbswg", "xti2", "cisb", "cvb", "ctemp", "divx"),
        )
    };
    (@scaled $suffix:literal; $($name:literal),*) => {
        [$([
            concat!($name, $suffix),
            concat!("l", $name, $suffix),
            concat!("w", $name, $suffix),
            concat!("p", $name, $suffix),
        ]),*]
    };
    (@plain $suffix:literal; $($name:literal),*) => { [$(concat!($name, $suffix)),*] };
}

impl JunctionCard {
    const DEFAULT: ([f64; 5], [f64; 16]) = (
        [0.5e-6, 0.0, 1.0, 0.0, 0.6e-3],
        [1.0, 2.0, 5e-4, 5e-10, 5e-10, 0.5, 0.33, 0.33, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    );

    fn read(
        r: &mut Reader<'_>,
        (scaled, plain): ([[&'static str; 4]; 5], [&'static str; 16]),
        other: &Self,
    ) -> SimResult<Self> {
        let mut found = *other;
        for (value, names) in found.scaled.iter_mut().zip(scaled) {
            *value = Scaled::read_or(r, names, *value)?;
        }
        for (value, name) in found.plain.iter_mut().zip(plain) {
            *value = r.or(&[name], *value)?;
        }
        Ok(found)
    }

    /// Those of source and drain.
    fn both(r: &mut Reader<'_>) -> SimResult<[Self; 2]> {
        let (scaled, plain) = Self::DEFAULT;
        let default = Self { scaled: scaled.map(Scaled::fixed), plain };
        let common = Self::read(r, junction_names!(""), &default)?;
        let drain = Self::read(r, junction_names!("d"), &common)?;
        let source = Self::read(r, junction_names!("s"), &drain)?;
        for end in [&source, &drain] {
            end.check(r)?;
        }
        Ok([source, drain])
    }

    fn check(&self, r: &Reader<'_>) -> SimResult<()> {
        let [njsw, _, _, _, _, mj, mjsw, mjswg, pb, pbsw, pbswg, ..] = self.plain;
        if [njsw, pb, pbsw, pbswg, self.scaled[2].base].iter().any(|value| *value <= 0.0) {
            let message = "the emission coefficients and potentials of the junctions must be \
                           greater than zero: `nj`, `njsw`, `pb`, `pbsw` and `pbswg` with `d` \
                           and `s`";
            return Err(r.error(message));
        }
        if [mj, mjsw, mjswg].iter().any(|value| !(0.0..1.0).contains(value)) {
            let message = "the grading coefficients of the junctions must be at least 0 and below \
                           1: `mj`, `mjsw` and `mjswg` with `d` and `s`";
            return Err(r.error(message));
        }
        Ok(())
    }
}

/// A card.
#[derive(Clone, Debug)]
pub(super) struct Card {
    /// 1 for `nmos`, -1 for `pmos`.
    pub(super) polarity: f64,
    pub(super) choices: Choices,
    pub(super) plain: Plain,
    scales: Scales,
    /// Of source and drain.
    pub(super) junctions: [JunctionCard; 2],
    /// `tnom` in kelvin.
    pub(super) nominal: f64,
    /// Whether the card gives `cgso` and `cgdo`.
    pub(super) gives_overlap: [bool; 2],
    /// Whether it gives `lover` or `lovers`, `ldrift1s` and `ldrift2s`.
    pub(super) gives_source: [bool; 4],
    /// Parameters that the card gives and that have no effect with its switches.
    idle: Vec<(&'static str, &'static str)>,
}

impl Choices {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let on = |r: &mut Reader<'_>, name| r.choice(&[name], &[0, 1]).map(|value| value == 1);
        let off = |r: &mut Reader<'_>, name| r.choice(&[name], &[1, 0]).map(|value| value == 1);
        let depletion = on(r, "codep")?;
        let outside = r.choice(&["corsrd"], &[3, 0, 1, 2, -1])?;
        let resistances = match outside {
            _ if off(r, "cordrift")? => Resistances::Drift,
            1 => Resistances::Outer,
            2 => Resistances::Formula,
            3 => Resistances::Both,
            _ => Resistances::None,
        };
        let symmetric = on(r, "cosym")?;
        let at_drain = off(r, "coovlp")?;
        let at_source = match r.number(&["coovlps"])? {
            None => symmetric && at_drain,
            Some(_) => on(r, "coovlps")?,
        };
        Ok(Self {
            resistances,
            depletion,
            symmetric,
            linear_smoothing: off(r, "coddlt")?,
            impact: on(r, "coisub")?,
            tunnelling: on(r, "coiigs")?,
            surface_leakage: on(r, "cogidl")?,
            isolation: on(r, "coisti")? && !depletion,
            overlaps: [at_source, at_drain],
            adds_overlap: off(r, "coadov")?,
            overlap_solution: match r.choice(&["coqovsm"], &[1, 0, 2])? {
                0 => OverlapSolution::WithoutInversion,
                2 => OverlapSolution::Formula,
                _ => OverlapSolution::Exact,
            },
            lags: on(r, "conqs")?,
            flicker: on(r, "coflick")?,
            thermal: on(r, "cothrml")?,
            induced: on(r, "coign")? && !depletion,
            variation: on(r, "codfm")?,
            gate_resistance: on(r, "corg")?,
            substrate_resistance: on(r, "corbnet")?,
            heats: on(r, "coselfheat")?,
            substrate_node: on(r, "cosubnode")?,
            heat_dependence: r.choice(&["cotemp"], &[0, 1, 2, 3])?,
        })
    }
}

/// Brings the parameters that do not depend on the size to metres.
fn in_metres(plain: &mut Plain) {
    let p = plain;
    for density in [&mut p.nsubsub, &mut p.ndepm] {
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
        (&mut p.rdtemp1, 1.0),
        (&mut p.rdtemp2, 1.0),
        (&mut p.rdvdtemp1, 1.0),
        (&mut p.rdvdtemp2, 1.0),
        (&mut p.rdrmue, 2.0),
        (&mut p.rdrvmax, 1.0),
        (&mut p.depvmax, 1.0),
    ] {
        *length /= PER_LENGTH.powf(power);
    }
    p.cit *= PER_AREA;
    for field in [&mut p.glksd3, &mut p.gleak4, &mut p.gleak5, &mut p.subld2, &mut p.cth0] {
        *field *= PER_LENGTH;
    }
}

/// Brings the parameters for one size to metres.
fn sized_in_metres(p: &mut Sized) {
    for density in
        [&mut p.nsubc, &mut p.nsubp, &mut p.nsti, &mut p.nover, &mut p.novers, &mut p.npext]
    {
        *density *= PER_VOLUME;
    }
    for length in [
        &mut p.nsubpsti1,
        &mut p.muesti1,
        &mut p.ndep,
        &mut p.ninv,
        &mut p.vmax,
        &mut p.glksd1,
        &mut p.nfalp,
        &mut p.rd22,
        &mut p.rd23,
        &mut p.rd24,
        &mut p.rdvd,
        &mut p.rth0,
    ] {
        *length /= PER_LENGTH;
    }
    for field in [&mut p.glksd2, &mut p.gleak2, &mut p.glkb2, &mut p.gidl2, &mut p.fn2] {
        *field *= PER_LENGTH;
    }
    p.wfc *= PER_AREA;
    p.nftrp *= PER_AREA;
    p.gidl1 /= PER_LENGTH.sqrt();
}

/// Parameters that the original reads and does not use.
const UNUSED: [&str; 27] = [
    "scp21",
    "scp22",
    "coiprv",
    "copprv",
    "coldrift",
    "coerrrep",
    "info",
    "noise",
    "show",
    "qdftvd",
    "isbreak",
    "rwell",
    "rth0r",
    "dlyov",
    "pthrou",
    "qovsm",
    "pgd3",
    "cvbk",
    "cvbkd",
    "cvbks",
    "vbsmin",
    "rdrvmaxt1",
    "rdrvmaxt2",
    "rbdb",
    "rbsb",
    "bypass",
    "byptol",
];

/// What has no effect with these switches, and why.
fn idle(card: &ModelCard, choices: &Choices) -> Vec<(&'static str, &'static str)> {
    let given = |name: &str| card.params.number(name).is_some_and(|value| value != 0.0);
    let mut idle = Vec::new();
    let mut add = |applies: bool, names: &[&'static str], why: &'static str| {
        if applies {
            idle.extend(names.iter().filter(|name| given(name)).map(|name| (*name, why)));
        }
    };
    add(true, &UNUSED, "the results do not depend on it");
    add(
        choices.resistances == Resistances::Drift,
        &["corsrd", "rd", "rs", "rdvd", "rdvg11", "rdvb", "rd20", "rd22", "rd23", "rd24"],
        "it only counts with `cordrift` = 0",
    );
    add(choices.depletion, &["coisti", "coign", "ibpc1"], "it only counts with `codep` = 0");
    add(
        !choices.depletion,
        &["ndepm", "tndep", "depmue0", "depmueph1", "depvmax", "depleak", "depeta"],
        "it only counts with `codep` = 1",
    );
    add(!choices.heats, &["rth0", "cth0"], "it only counts with `coselfheat` = 1");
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
        let kind = Kind { polarity, depletion: choices.depletion };
        let mut plain = Plain::read(reader, kind)?;
        let mut scales = Scales::read(reader, kind)?;
        if let Some(length) = reader.number(&["ldrift"])? {
            plain.ldrift2 = length;
        }
        // The choice of the model has used it, and it may be a text such as 2.2.0.
        let _ = reader.number(&["version"]);
        reader.ignore(&["level", "lmin", "lmax", "wmin", "wmax"])?;
        reader.ignore(&UNUSED)?;
        let nominal = reader.or(&["tnom"], 27.0)? + CELSIUS;
        let gives = |name: &str| card.params.number(name).is_some();
        fill(&mut plain, &mut scales, choices.symmetric, gives);
        let junctions = JunctionCard::both(reader)?;
        check(reader, &plain, &scales, polarity)?;
        plain.rdrcx = plain.rdrcx.clamp(0.0, 1.0);
        plain.ndepm = plain.ndepm.clamp(5e15, 2e17);
        plain.tndep = plain.tndep.clamp(1e-7, 1e-6);
        plain.depmue0 = plain.depmue0.clamp(1.0, 1e5);
        plain.xpdv = plain.xpdv.min(1.0 / plain.xldld);
        in_metres(&mut plain);
        Ok(Self {
            polarity,
            choices,
            plain,
            scales,
            junctions,
            nominal,
            gives_overlap: [gives("cgso") || choices.symmetric && gives("cgdo"), gives("cgdo")],
            gives_source: ["lover", "lovers", "ldrift1s", "ldrift2s"].map(gives),
            idle: idle(card, &choices),
        })
    }

    /// Parameters without an effect, and why.
    pub(super) fn idle(&self) -> &[(&'static str, &'static str)] {
        &self.idle
    }

    /// The inverses for a gate of `length` by `width` micrometres.
    pub(super) fn inverse_size(&self, [length, width]: [f64; 2]) -> InverseSize {
        InverseSize::new([length, width], [self.plain.lbinn, self.plain.wbinn])
    }

    /// The parameters for that gate.
    pub(super) fn at(&self, size: InverseSize) -> Sized {
        let mut sized = self.scales.at(size);
        sized_in_metres(&mut sized);
        sized
    }
}

/// Fills in what the card leaves out with other parameters of it.
fn fill(plain: &mut Plain, scales: &mut Scales, symmetric: bool, gives: impl Fn(&str) -> bool) {
    if !gives("xwdc") {
        plain.xwdc = plain.xwd;
    }
    if !gives("xwdld") {
        plain.xwdld = plain.xwd;
    }
    if symmetric {
        let pairs = [
            ("lover", &mut plain.lover, plain.loverld),
            ("ldrift1s", &mut plain.ldrift1s, plain.ldrift1),
            ("ldrift2s", &mut plain.ldrift2s, plain.ldrift2),
        ];
        for (name, value, drain) in pairs {
            if !gives(name) {
                *value = drain;
            }
        }
        let pairs = [
            ("rs", &mut scales.rs, scales.rd.base),
            ("novers", &mut scales.novers, scales.nover.base),
            ("cgso", &mut scales.cgso, scales.cgdo.base),
        ];
        for (name, value, drain) in pairs {
            if !gives(name) {
                value.base = drain;
            }
        }
    }
    if !gives("lovers") {
        plain.lovers = plain.lover;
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
        ("gleak5", plain.gleak5),
        ("depbb", plain.depbb),
        ("rdrbb", plain.rdrbb),
        ("rdrmue", plain.rdrmue),
        ("rdrvmax", plain.rdrvmax),
        ("rdrdjunc", plain.rdrdjunc),
        ("xldld", plain.xldld),
        ("shemax", plain.shemax),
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
    if plain.vgsmin * polarity >= 0.0 {
        let sign = if polarity > 0.0 { "negative" } else { "positive" };
        let value = plain.vgsmin;
        return Err(r.error(format!("`vgsmin` must be {sign} here, but it is {value}")));
    }
    let not_negative = [
        ("lp", plain.lp),
        ("ddrift", plain.ddrift),
        ("nover", scales.nover.base),
        ("novers", scales.novers.base),
        ("rth0", scales.rth0.base),
        ("cth0", plain.cth0),
    ];
    for (name, value) in not_negative {
        if value < 0.0 {
            return Err(r.error(format!("`{name}` must be zero or more, but it is {value}")));
        }
    }
    Ok(())
}
