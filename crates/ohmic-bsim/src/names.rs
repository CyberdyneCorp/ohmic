//! The parameters of an element, for the check of a netlist.

use ohmic_device::ModelCard;

use crate::version::{Bsim4, Family, Version};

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

/// Those of BSIM4 up to 4.6 come first, then the one that 4.7 added, then those of 4.8.
static BSIM4: [&str; 43] = [
    "l", "w", "nf", "ad", "as", "pd", "ps", "nrd", "nrs", "m", "min", "sa", "sb", "sd", "sca",
    "scb", "scc", "sc", "rbdb", "rbsb", "rbpb", "rbps", "rbpd", "delvto", "delvt0", "mulu0", "xgw",
    "ngcon", "trnqsmod", "acnqsmod", "rbodymod", "rgatemod", "geomod", "rgeomod", "icvds", "icvgs",
    "icvbs", "temp", "dtemp", "wnflag", "mult_i", "mult_q", "mult_fn",
];

/// Those of BSIMSOI 4.
static SOI4: [&str; 42] = [
    "l", "w", "nf", "m", "sa", "sb", "sd", "ad", "as", "pd", "ps", "nrd", "nrs", "nrb", "frbody",
    "nbc", "nseg", "pdbcp", "psbcp", "agbcp", "agbcp2", "agbcpd", "aebcp", "rth0", "cth0",
    "bjtoff", "debug", "soimod", "rgatemod", "rbodymod", "rbsb", "rbdb", "delvto", "delvt0",
    "vbsusr", "icvds", "icvgs", "icvbs", "icves", "icvps", "temp", "dtemp",
];

/// What an element with this card may give, or `None` when the card is not for
/// a model of this crate.
///
/// `temp` and `dtemp` work for every release. In ngspice 47 no BSIM model has
/// `temp`, and BSIM4 accepts `dtemp` without using it.
#[must_use]
pub fn instance_names(card: &ModelCard) -> Option<InstanceNames> {
    let numbers = match (Family::of(card)?, Version::of("", card)) {
        (Family::Bsim3, _) => &BSIM3[..],
        (Family::Soi(_), _) => {
            let flags = &["off", "tnodeout"];
            return Some(InstanceNames { numbers: &SOI4, lists: &["ic"], flags });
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
