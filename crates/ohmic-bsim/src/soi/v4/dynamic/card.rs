//! Cards of BSIMDD 2.1 and BSIMFD 2.1 as cards of BSIMSOI 4.4 and the
//! parameters that only the older models have.
//!
//! Names and defaults are those of `b3soidd.c` and `b3soiddset.c` of BSIMDD 2.1
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::Reader;

use super::super::card::Card as Base;
use super::super::older::{Older, with_sizes};
use super::parameters::{Plain, Scales};
use crate::common::Scaled;
use crate::version::{Family, Soi};

/// The parameters that BSIMSOI 4.4 has too.
pub(super) const SHARED: Older = Older {
    scaled: &with_sizes!(
        "nch" "nsub" "ngate" "vth0" "vtho" "k1" "k2" "k3" "k3b" "w0" "nlx" "dvt0" "dvt1" "dvt2"
        "dvt0w" "dvt1w" "dvt2w" "u0" "ua" "ub" "uc" "vsat" "a0" "ags" "b0" "b1" "keta" "a1" "a2"
        "rdsw" "prwb" "prwg" "wr" "nfactor" "dwg" "dwb" "voff" "eta0" "etab" "dsub" "cit" "cdsc"
        "cdscb" "cdscd" "pclm" "pdiblc1" "pdiblc2" "pdiblcb" "drout" "pvag" "delta" "agidl"
        "bgidl" "ngidl" "vsdfb" "vsdth"
    ),
    plain: &[
        "level", "capmod", "mobmod", "noimod", "paramchk", "binunit", "version", "tox", "at",
        "gamma1", "gamma2", "vbx", "vbm", "xt", "kt1", "kt1l", "kt2", "ua1", "ub1", "uc1", "ute",
        "tnom", "cgso", "cgdo", "cgeo", "xpart", "rsh", "prt", "shmod", "tbox", "tsi", "xj",
        "rth0", "cth0", "rbody", "rbsh", "tt", "csdmin", "asd", "pbswg", "mjswg", "cjswg",
        "csdesw", "lint", "ll", "lln", "lw", "lwn", "lwl", "wint", "wl", "wln", "ww", "wwn", "wwl",
        "cgsl", "cgdl", "ckappa", "cf", "clc", "cle", "dwc", "dlc", "noia", "noib", "noic", "em",
        "ef", "af", "kf", "noif",
    ],
    oldest_noise: true,
    // The charges have the lengths and widths of the currents.
    copied: &[
        ("ll", "llc"),
        ("lw", "lwc"),
        ("lwl", "lwlc"),
        ("wl", "wlc"),
        ("ww", "wwc"),
        ("wwl", "wwlc"),
    ],
};

/// A parsed model card.
#[derive(Clone, Debug)]
pub(in crate::soi) struct Card {
    /// What BSIMSOI 4.4 has too.
    pub(super) base: Base,
    pub(super) plain: Plain,
    pub(super) scales: Scales,
    /// Whether the film is fully depleted: BSIMFD.
    pub(super) is_full: bool,
}

/// Reads the parameters that only these models have.
pub(super) fn own(reader: &mut Reader<'_>) -> SimResult<(Plain, Scales)> {
    let plain = Plain::read(reader)?;
    let mut scales = Scales::read(reader, &plain)?;
    // Unlike those of all others, the dependences of these are 1 where the card
    // does not have them.
    for (names, scaled, base) in [
        (["kb3", "lkb3", "wkb3", "pkb3"], &mut scales.kb3, 1.0),
        (["dvbd0", "ldvbd0", "wdvbd0", "pdvbd0"], &mut scales.dvbd0, 0.0),
        (["dvbd1", "ldvbd1", "wdvbd1", "pdvbd1"], &mut scales.dvbd1, 0.0),
    ] {
        *scaled = Scaled::read_like(reader, names, Scaled::with_dependences(base, 1.0))?;
    }
    Ok((plain, scales))
}

impl Card {
    pub(super) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        let (plain, scales) = own(&mut Reader::model(instance, card))?;
        Ok(Self {
            base: Base::read_older(instance, card, &SHARED)?,
            plain,
            scales,
            is_full: Family::of(card) == Some(Family::Soi(Soi::Fully)),
        })
    }
}
