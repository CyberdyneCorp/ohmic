//! The parameters of an element, for the check of a netlist.

use ohmic_device::ModelCard;

use crate::version::{Bsim4, Family, Soi, Version};

/// The parameters that an element may give, in lower case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceNames {
    /// Those that take one number.
    pub numbers: &'static [&'static str],
    /// Those that take a list of numbers.
    pub lists: &'static [&'static str],
    /// Words without a value.
    pub flags: &'static [&'static str],
}

static BSIM3: [&str; 19] = [
    "l", "w", "ad", "as", "pd", "ps", "nrd", "nrs", "m", "nqsmod", "acnqsmod", "geo", "delvto",
    "mulu0", "icvds", "icvgs", "icvbs", "temp", "dtemp",
];

static EARLY: [&str; 14] = [
    "l", "w", "m", "ad", "as", "pd", "ps", "nrd", "nrs", "icvds", "icvgs", "icvbs", "temp", "dtemp",
];

/// Those of BSIM4 up to 4.6 come first, then the one that 4.7 added, then those of 4.8.
static BSIM4: [&str; 43] = [
    "l", "w", "nf", "ad", "as", "pd", "ps", "nrd", "nrs", "m", "min", "sa", "sb", "sd", "sca",
    "scb", "scc", "sc", "rbdb", "rbsb", "rbpb", "rbps", "rbpd", "delvto", "delvt0", "mulu0", "xgw",
    "ngcon", "trnqsmod", "acnqsmod", "rbodymod", "rgatemod", "geomod", "rgeomod", "icvds", "icvgs",
    "icvbs", "temp", "dtemp", "wnflag", "mult_i", "mult_q", "mult_fn",
];

/// Those of the older models on an insulator come first, then those that BSIMSOI 4
/// added.
static SOI4: [&str; 42] = [
    "l", "w", "m", "ad", "as", "pd", "ps", "nrd", "nrs", "nrb", "frbody", "nbc", "nseg", "pdbcp",
    "psbcp", "agbcp", "aebcp", "rth0", "cth0", "bjtoff", "debug", "vbsusr", "icvds", "icvgs",
    "icvbs", "icves", "icvps", "temp", "dtemp", "nf", "sa", "sb", "sd", "agbcp2", "agbcpd",
    "soimod", "rgatemod", "rbodymod", "rbsb", "rbdb", "delvto", "delvt0",
];
/// How many the older ones have.
const SOI3: usize = 29;

/// What an element with this card may give, or `None` when the card is not for
/// a model of this crate.
///
/// `temp` and `dtemp` work for every release. In ngspice 47 no BSIM model has
/// `temp`, and BSIM4 accepts `dtemp` without using it.
#[must_use]
pub fn instance_names(card: &ModelCard) -> Option<InstanceNames> {
    let numbers = match (Family::of(card)?, Version::of("", card)) {
        (Family::Early(_), _) => &EARLY[..],
        (Family::Bsim3, _) => &BSIM3[..],
        (Family::Soi(model), _) => {
            let flags = &["off", "tnodeout"];
            let numbers = if model == Soi::V4 { &SOI4[..] } else { &SOI4[..SOI3] };
            return Some(InstanceNames { numbers, lists: &["ic"], flags });
        }
        (_, Ok(Version::Bsim4(Bsim4::V4_5 | Bsim4::V4_6))) => &BSIM4[..39],
        (_, Ok(Version::Bsim4(Bsim4::V4_7))) => &BSIM4[..40],
        // A wrong version is reported when the element is built.
        _ => &BSIM4[..],
    };
    Some(InstanceNames { numbers, lists: &["ic"], flags: &["off"] })
}

#[cfg(test)]
mod tests {
    use ohmic_device::{ParamSet, ParamValue};

    use super::*;

    fn names(level: f64, version: f64) -> Option<InstanceNames> {
        let mut params = ParamSet::default();
        params.set("level", ParamValue::Number(level));
        params.set("version", ParamValue::Number(version));
        let card = ModelCard { name: "n".to_owned(), kind: "pmos".to_owned(), params, bin: None };
        instance_names(&card)
    }

    #[test]
    fn newer_releases_have_more_parameters() {
        let has = |level, version, name| names(level, version).unwrap().numbers.contains(&name);
        for version in [4.5, 4.6, 4.7, 4.8] {
            assert!(has(54.0, version, "dtemp") && has(54.0, version, "sca"));
            assert_eq!(has(54.0, version, "wnflag"), version >= 4.7);
            assert_eq!(has(54.0, version, "mult_i"), version >= 4.8);
        }
        assert!(has(8.0, 3.3, "geo") && !has(8.0, 3.3, "nf"));
        assert_eq!(names(1.0, 1.0), None);
    }
}
