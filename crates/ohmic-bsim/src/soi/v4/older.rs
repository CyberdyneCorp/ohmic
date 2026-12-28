//! Cards of BSIMPD 2.2.3, the predecessor of BSIMSOI 4.4 for partly depleted
//! films, as cards of BSIMSOI 4.4 with `soimod=0`.
//!
//! Most of its equations are those of the newer model with some parameters left
//! out. What differs asks [`super::card::Laws::older`].
//!
//! Names and defaults are those of `b3soipd.c` and `b3soipdset.c` of BSIMPD 2.2.3
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::{ModelCard, ParamValue};
use ohmic_models::kit::Reader;

macro_rules! with_sizes {
    ($($name:literal)*) => { [$( $crate::common::names_of!($name), )*] };
}
pub(super) use with_sizes;

/// What an older model has of the newer one.
pub(super) struct Older {
    /// Parameters that depend on the size, with the names of their dependences,
    /// and the others.
    pub(super) scaled: &'static [[&'static str; 4]],
    pub(super) plain: &'static [&'static str],
    /// Whether the noise of traps is that of BSIMDD.
    pub(super) oldest_noise: bool,
    /// Parameters that stand for a second one too.
    pub(super) copied: &'static [(&'static str, &'static str)],
}

/// Parameters that depend on the size, with the names of their dependences.
const SCALED: [[&str; 4]; 90] = with_sizes!(
    "nch" "nsub" "ngate" "vth0" "vtho" "k1" "k2" "k1w1" "k1w2" "k3" "k3b" "kb1" "w0" "nlx" "dvt0"
    "dvt1" "dvt2" "dvt0w" "dvt1w" "dvt2w" "u0" "ua" "ub" "uc" "vsat" "a0" "ags" "b0" "b1" "keta"
    "ketas" "a1" "a2" "rdsw" "prwb" "prwg" "wr" "nfactor" "dwg" "dwb" "voff" "eta0" "etab" "dsub"
    "cit" "cdsc" "cdscb" "cdscd" "pclm" "pdiblc1" "pdiblc2" "pdiblcb" "drout" "pvag" "delta"
    "alpha0" "fbjtii" "beta0" "beta1" "beta2" "vdsatii0" "lii" "esatii" "sii0" "sii1" "sii2" "siid"
    "agidl" "bgidl" "ngidl" "ntun" "ndiode" "nrecf0" "nrecr0" "isbjt" "isdif" "isrec" "istun"
    "vrec0" "vtun0" "nbjt" "lbjt0" "vabjt" "aely" "ahli" "vsdfb" "vsdth" "delvt" "acde" "moin"
);

/// The other parameters.
const PLAIN: [&str; 110] = [
    "level", "capmod", "mobmod", "noimod", "paramchk", "binunit", "tox", "dtoxcv", "at", "gamma1",
    "gamma2", "vbx", "vbm", "xt", "kt1", "kt1l", "kt2", "ua1", "ub1", "uc1", "ute", "tnom", "cgso",
    "cgdo", "xpart", "rsh", "prt", "shmod", "tbox", "tsi", "xj", "rth0", "cth0", "xbjt", "xdif",
    "xrec", "xtun", "pbswg", "mjswg", "cjswg", "lint", "ll", "llc", "lln", "lw", "lwc", "lwn",
    "lwl", "lwlc", "wint", "wl", "wlc", "wln", "ww", "wwc", "wwn", "wwl", "wwlc", "cgsl", "cgdl",
    "ckappa", "cf", "clc", "cle", "dwc", "dlc", "noia", "noib", "noic", "em", "ef", "af", "kf",
    "noif", "dwbc", "tii", "ln", "ldif0", "rbody", "rbsh", "cgeo", "tt", "ndif", "csdmin", "asd",
    "csdesw", "ntrecf", "ntrecr", "dlcb", "fbody", "tcjswg", "tpbswg", "dlbg", "igmod", "toxqm",
    "wth0", "rhalo", "ntox", "toxref", "ebg", "vevb", "alphagb1", "betagb1", "vgb1", "vecb",
    "alphagb2", "betagb2", "vgb2", "voxh", "deltavox",
];

/// BSIMPD 2.2.3.
pub(super) const PARTLY: Older =
    Older { scaled: &SCALED, plain: &PLAIN, copied: &[], oldest_noise: false };

impl Older {
    /// Tells `reader` all names of the older model.
    pub(super) fn name(&self, reader: &mut Reader<'_>) -> SimResult<()> {
        // `version = 2.2.3` is no number.
        let _ = reader.number(&["version"]);
        reader.ignore(self.plain)?;
        self.scaled.iter().try_for_each(|names| reader.ignore(names))
    }

    fn knows(&self, name: &str) -> bool {
        self.plain.iter().chain(self.scaled.iter().flatten()).any(|known| *known == name)
    }

    /// The same transistor as a card of BSIMSOI 4.4. `noise` is `noimod`
    /// and `mobility` is `mobmod`.
    pub(super) fn translated(&self, card: &ModelCard, noise: i32, mobility: i32) -> ModelCard {
        let mut new = ModelCard { params: ohmic_device::ParamSet::default(), ..card.clone() };
        let is_n = card.kind != "pmos";
        // Defaults that have changed.
        let traps = if is_n { [1e20, 5e4, -1.4e-12] } else { [9.9e18, 2.4e3, 1.4e-12] };
        for (name, value) in [
            ("noia", traps[0]),
            ("noib", traps[1]),
            ("noic", traps[2]),
            ("bgidl", 0.0),
            ("cth0", 0.0),
        ] {
            new.params.set(name, ParamValue::Number(value));
        }
        for (name, value) in card.params.iter().filter(|(name, _)| self.knows(name)) {
            new.params.set(name, value.clone());
        }
        for (name, copy) in self.copied {
            if let Some(value) = card.params.get(name) {
                new.params.set(*copy, value.clone());
            }
        }
        if mobility == 0 {
            // The law of `mobmod=3` with the defaults of the other ones.
            new.params.set("mobmod", ParamValue::Number(3.0));
            for (name, value) in [("uc", -0.0465e-9), ("uc1", -0.056e-9)] {
                if card.params.get(name).is_none() {
                    new.params.set(name, ParamValue::Number(value));
                }
            }
        }
        let by_traps = matches!(noise, 2 | 3);
        let by_charge = matches!(noise, 2 | 4);
        // Laws that the older model has no choice of.
        for (name, value) in [
            ("fnoimod", f64::from(by_traps)),
            ("tnoimod", if by_charge { 0.0 } else { 2.0 }),
            ("vgstcvmod", 0.0),
            ("w0flk", 0.0),
        ] {
            new.params.set(name, ParamValue::Number(value));
        }
        new.params.remove("noimod");
        new
    }
}
