//! What a model card of BSIMSOI 4.4 says.
//!
//! Derived from `b4soiset.c` of BSIMSOI 4.4 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::{CELSIUS, Reader};

use super::leakage::WITHOUT_BODY;
use super::older::Older;
use super::parameters::{Plain, Scales};
use crate::common::constants::{CHARGE, OXIDE, SILICON, VACUUM};
use crate::common::{Partition, Scaled};

/// The laws that a card picks.
#[derive(Clone, Copy, Debug)]
pub(super) struct Laws {
    /// Whether the gate insulator and the film are described by `mtrlmod=1`.
    pub(super) material: bool,
    pub(super) mobility: i32,
    pub(super) charge: i32,
    /// `vgstcvmod`.
    pub(super) charge_drive: i32,
    pub(super) impact: i32,
    /// `gidlmod`, or [`WITHOUT_BODY`].
    pub(super) band: i32,
    pub(super) front_coupling: bool,
    /// `igbmod` and `igcmod`.
    pub(super) body_tunnel: bool,
    pub(super) channel_tunnel: bool,
    /// Whether the resistance of the lightly doped regions lies outside: `rdsmod`.
    pub(super) outer_resistance: bool,
    pub(super) flicker: i32,
    pub(super) thermal: i32,
    /// Defaults of the element: `soimod`, `rgatemod` and `rbodymod`.
    pub(super) depletion: i32,
    pub(super) gate: i32,
    pub(super) body: i32,
    pub(super) heats: bool,
    /// Whether the card is of an older model.
    pub(super) older: bool,
    /// Whether its noise of traps is that of BSIMDD.
    pub(super) oldest_noise: bool,
}

/// Which parameters are given that others are worked out from.
#[derive(Clone, Copy, Debug)]
pub(super) struct Given {
    pub(super) body_effect: [bool; 2],
    pub(super) gammas: [bool; 2],
    pub(super) vbx: bool,
    pub(super) nch: bool,
    pub(super) vth0: bool,
    pub(super) vfb: bool,
    pub(super) vsdfb: bool,
    pub(super) vsdth: bool,
    pub(super) csdmin: Option<f64>,
}

/// A parsed model card.
#[derive(Clone, Debug)]
pub(in crate::soi) struct Card {
    /// 1 for `nmos`, -1 for `pmos`.
    pub(super) polarity: f64,
    pub(super) laws: Laws,
    pub(super) plain: Plain,
    pub(super) scales: Scales,
    pub(super) given: Given,
    pub(super) partition: Option<Partition>,
    /// Whether sizes that scale parameters are in micrometres.
    pub(super) micrometres: bool,
    /// Whether more values are replaced that have no meaning: `paramchk`.
    pub(super) thorough: bool,
    /// Temperature of the parameters in kelvin.
    pub(super) nominal: Option<f64>,
    /// Thickness of the gate insulator as silicon dioxide in metres, its relative
    /// permittivity and that of the film in F/m.
    pub(super) thickness: f64,
    pub(super) permittivity: f64,
    pub(super) film: f64,
    /// Capacitance of the gate insulator in F/m².
    pub(super) oxide: f64,
    /// Overlap capacitances in F/m as the card has them: `cgdo` and `cgso`.
    pub(super) overlaps: [f64; 2],
    /// `rth0` and `cth0`, `rbsb` and `rbdb`.
    pub(super) heat: [f64; 2],
    pub(super) body_resistances: [f64; 2],
    pub(super) body_factor: f64,
    /// Field of velocity saturation for the noise.
    pub(super) noise_field: f64,
}

/// Ratings, which are not checked.
const RATINGS: [&str; 11] = [
    "vgs_max", "vgd_max", "vgb_max", "vds_max", "vbs_max", "vbd_max", "vgsr_max", "vgdr_max",
    "vgbr_max", "vbsr_max", "vbdr_max",
];

impl Laws {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let mut on = |name| r.choice(&[name], &[0, 1]).map(|value| value == 1);
        let (material, front_coupling) = (on("mtrlmod")?, on("fdmod")?);
        let (channel_tunnel, outer_resistance) = (on("igcmod")?, on("rdsmod")?);
        let (heats, body) = (on("shmod")?, on("rbodymod")?);
        Ok(Self {
            material,
            mobility: r.choice(&["mobmod"], &[1, 2, 3, 4])?,
            charge: r.choice(&["capmod"], &[2, 3])?,
            charge_drive: r.choice(&["vgstcvmod"], &[1, 0, 2])?,
            impact: r.choice(&["iiimod"], &[0, 1])?,
            band: r.choice(&["gidlmod"], &[0, 1])?,
            front_coupling,
            body_tunnel: r.choice(&["igbmod", "igmod"], &[0, 1])? == 1,
            channel_tunnel,
            outer_resistance,
            flicker: r.choice(&["fnoimod"], &[1, 0])?,
            thermal: r.choice(&["tnoimod"], &[0, 1, 2])?,
            depletion: r.choice(&["soimod"], &[0, 1, 2, 3])?,
            gate: r.choice(&["rgatemod"], &[0, 1, 2, 3])?,
            body: i32::from(body),
            heats,
            older: false,
            oldest_noise: false,
        })
    }
}

/// A parameter with its dependences on the size by the older name `names`.
fn older(r: &mut Reader<'_>, names: [&'static str; 4], base: f64) -> SimResult<Scaled> {
    Scaled::read_like(r, names, Scaled::from(base))
}

impl Card {
    pub(super) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        Self::parse(&mut Reader::model(instance, card), &card.kind)
    }

    /// Reads the part of a card of an older model that this one has too.
    pub(super) fn read_older(instance: &str, card: &ModelCard, model: &Older) -> SimResult<Self> {
        let mut reader = Reader::model(instance, card);
        let noise = reader.choice(&["noimod"], &[1, 2, 3, 4])?;
        let mobility = reader.choice(&["mobmod"], &[1, 2, 3, 0])?;
        let mut card = Self::read(instance, &model.translated(card, noise, mobility))?;
        card.laws.older = true;
        card.laws.oldest_noise = model.oldest_noise;
        card.laws.band = WITHOUT_BODY;
        Ok(card)
    }

    /// Reads all parameters, of which `r` then knows the names.
    pub(super) fn parse(r: &mut Reader<'_>, kind: &str) -> SimResult<Self> {
        r.ignore(&["level"])?;
        r.ignore(&RATINGS)?;
        // It may be a word, and has no effect.
        let _is_known = r.flag("version");
        let polarity = if kind == "pmos" { -1.0 } else { 1.0 };
        let laws = Laws::read(r)?;
        let given = Given::read(r)?;
        let plain = Plain::read(r, polarity, laws.mobility, [Scaled::default(); 2])?;
        let older = [
            older(r, ["nlx", "lnlx", "wnlx", "pnlx"], 1.74e-7)?,
            older(r, ["ngidl", "lngidl", "wngidl", "pngidl"], 1.2)?,
        ];
        let mut scales = Scales::read(r, polarity, laws.mobility, older, &plain)?;
        // Two parameters have a second name.
        for (names, scaled) in [
            (["vtho", "lvtho", "wvtho", "pvtho"], &mut scales.vth0),
            (["xrcrg2", "lxrcrg2", "wxrcrg2", "pxrcrg2"], &mut scales.xrcrg2),
        ] {
            *scaled = Scaled::read_like(r, names, *scaled)?;
        }
        let highest = most_doping(&laws, &plain);
        if laws.depletion == 2 && scales.nch.base > highest {
            scales.nch.base = highest;
        }
        let (thickness, permittivity, film, oxide) = if laws.material {
            (plain.eot, 3.9, VACUUM * plain.epsrsub, 3.9 * VACUUM / plain.eot)
        } else {
            (plain.tox, plain.epsrox, SILICON, OXIDE / plain.tox)
        };
        let reach = r.number(&["dlc"])?.filter(|reach| *reach > 0.0);
        let overlap = |given: Option<f64>, lightly_doped: Scaled| {
            given.unwrap_or(match reach {
                Some(reach) => reach * oxide - lightly_doped.base,
                None => 0.6 * scales.xj.base * oxide,
            })
        };
        let overlaps = [r.number(&["cgdo"])?, r.number(&["cgso"])?];
        Ok(Self {
            polarity,
            laws,
            given,
            partition: Partition::of(plain.xpart),
            micrometres: r.or(&["binunit"], 1.0)? == 1.0,
            thorough: r.choice(&["paramchk"], &[0, 1])? == 1,
            nominal: r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS),
            thickness,
            permittivity,
            film,
            oxide,
            overlaps: [overlap(overlaps[0], scales.cgdl), overlap(overlaps[1], scales.cgsl)],
            heat: [r.or(&["rth0"], 0.0)?, r.or(&["cth0"], 1e-5)?],
            body_resistances: [r.or(&["rbsb"], 50.0)?, r.or(&["rbdb"], 50.0)?],
            body_factor: r.or(&["frbody"], 1.0)?,
            noise_field: r.or(&["em"], 4.1e7)?,
            plain,
            scales,
        })
    }
}

impl Card {
    /// A capacitance between two electrodes, which `paramchk=1` keeps above zero.
    pub(super) fn checked(&self, farads: f64) -> f64 {
        if self.thorough { farads.max(0.0) } else { farads }
    }
}

/// The highest doping in 1/cm³ of a film that `soimod=2` can deplete.
pub(super) fn most_doping(laws: &Laws, plain: &Plain) -> f64 {
    let [gap, permittivity, thickness] = if laws.material {
        [plain.bg0sub, VACUUM * plain.epsrsub, plain.etsi]
    } else {
        [1.12, SILICON, plain.tsi]
    };
    (gap - 0.1) / CHARGE * 2e-6 * permittivity / (thickness * thickness)
}

impl Given {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let mut has = |names: &[&'static str]| r.number(names).map(|value| value.is_some());
        Ok(Self {
            body_effect: [has(&["k1"])?, has(&["k2"])?],
            gammas: [has(&["gamma1"])?, has(&["gamma2"])?],
            vbx: has(&["vbx"])?,
            nch: has(&["nch"])?,
            vth0: has(&["vth0", "vtho"])?,
            vfb: has(&["vfb"])?,
            vsdfb: has(&["vsdfb"])?,
            vsdth: has(&["vsdth"])?,
            csdmin: r.number(&["csdmin"])?,
        })
    }
}
