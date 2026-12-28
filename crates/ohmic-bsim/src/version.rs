//! Which model and release a card asks for.
//!
//! The mapping was observed in ngspice 47: `level` picks the model, and the
//! first three characters of `version` its release.

use ohmic_base::SimResult;
use ohmic_device::{ModelCard, ParamValue};
use ohmic_models::kit::device_error;

/// A release of BSIM3 whose equations differ from the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Bsim3 {
    V3_0,
    V3_1,
    /// 3.2 and 3.2.1.
    V3_2,
    V3_2_2,
    V3_2_3,
    V3_2_4,
    /// 3.3.0.
    V3_3,
}

/// A release of BSIM4 whose equations differ from the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Bsim4 {
    /// 4.0 to 4.5, all simulated as 4.5.0.
    V4_5,
    /// 4.6.5.
    V4_6,
    /// 4.7.0.
    V4_7,
    /// 4.8.3.
    V4_8,
}

/// One of the first two models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Early {
    Bsim1,
    Bsim2,
}

/// A model of a transistor on an insulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Soi {
    /// BSIMSOI 4.4.
    V4,
    /// BSIMPD 2.2.3, for partly depleted films.
    Partly,
    /// BSIMDD 2.1, for films that are fully depleted at some bias.
    Dynamic,
    /// BSIMFD 2.1, for films that always are.
    Fully,
}

/// The model of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Version {
    Early(Early),
    Bsim3(Bsim3),
    Bsim4(Bsim4),
    Soi(Soi),
}

/// The models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    Early(Early),
    Bsim3,
    Bsim4,
    Soi(Soi),
}

impl Family {
    /// What `card` has to be told about its `version` when the model has one release only.
    pub(crate) fn other_release(self, card: &ModelCard) -> Option<String> {
        let release = match self {
            Self::Bsim3 | Self::Bsim4 => return None,
            Self::Early(_) => "",
            Self::Soi(Soi::V4) => "4.4",
            Self::Soi(Soi::Partly) => "2.2",
            Self::Soi(Soi::Dynamic | Soi::Fully) => "2.1",
        };
        let given = match card.params.get("version")? {
            ParamValue::Text(text) => text.trim().to_owned(),
            ParamValue::Number(number) => format!("{number:?}"),
            ParamValue::List(_) => String::new(),
        };
        if release.is_empty() {
            return Some("`version` has no effect: this model has none".to_owned());
        }
        (!given.starts_with(release)).then(|| {
            format!("`version` = {given} has no effect: the equations are those of {release}")
        })
    }

    fn of_level(level: f64) -> Option<Self> {
        if level == 8.0 || level == 49.0 {
            Some(Self::Bsim3)
        } else if level == 14.0 || level == 54.0 {
            Some(Self::Bsim4)
        } else if level == 4.0 {
            Some(Self::Early(Early::Bsim1))
        } else if level == 5.0 {
            Some(Self::Early(Early::Bsim2))
        } else if level == 10.0 || level == 58.0 {
            Some(Self::Soi(Soi::V4))
        } else if level == 57.0 {
            Some(Self::Soi(Soi::Partly))
        } else if level == 56.0 {
            Some(Self::Soi(Soi::Dynamic))
        } else if level == 55.0 {
            Some(Self::Soi(Soi::Fully))
        } else {
            None
        }
    }

    /// The model of `card`, unless it is another one.
    pub(crate) fn of(card: &ModelCard) -> Option<Self> {
        let is_mos = matches!(card.kind.as_str(), "nmos" | "pmos");
        card.params.number("level").filter(|_| is_mos).and_then(Self::of_level)
    }
}

/// Whether `level` of an `nmos` or `pmos` card means a model of this crate whose
/// cards may be divided into bins by size. In ngspice those of BSIM1 and BSIM2
/// are not.
#[must_use]
pub fn is_binned_level(level: f64) -> bool {
    Family::of_level(level).is_some_and(|family| !matches!(family, Family::Early(_)))
}

/// Whether `card` is for a model of this crate, whatever its `version`.
#[must_use]
pub fn is_bsim(card: &ModelCard) -> bool {
    Family::of(card).is_some()
}

/// Whether `card` is for a transistor on an insulator, which has four to seven
/// nodes.
#[must_use]
pub fn is_on_insulator(card: &ModelCard) -> bool {
    matches!(Family::of(card), Some(Family::Soi(_)))
}

impl Version {
    /// The model that `card` asks for on behalf of the element `instance`.
    pub(crate) fn of(instance: &str, card: &ModelCard) -> SimResult<Self> {
        let refuse = |message: String| {
            Err(device_error(instance, format!("model `{}`: {message}", card.name)))
        };
        let Some(family) = Family::of(card) else {
            return refuse("this is not a BSIM model".to_owned());
        };
        let text = match card.params.get("version") {
            None => None,
            Some(ParamValue::Text(text)) => Some(text.trim().to_owned()),
            // Written this way 4 is `4.0`, as a release is.
            Some(ParamValue::Number(number)) => Some(format!("{number:?}")),
            Some(ParamValue::List(_)) => return refuse("`version` needs one value".to_owned()),
        };
        let release = text.as_deref();
        let (version, supported) = match family {
            // Each has one release, and `version` is not used, as in ngspice.
            Family::Early(model) => return Ok(Self::Early(model)),
            Family::Soi(model) => return Ok(Self::Soi(model)),
            Family::Bsim3 => (bsim3(release).map(Self::Bsim3), "BSIM3 has 3.0 to 3.2.4 and 3.3"),
            Family::Bsim4 => (bsim4(release).map(Self::Bsim4), "BSIM4 has 4.0 to 4.8"),
        };
        match version {
            Some(version) => Ok(version),
            None => refuse(format!(
                "`version` = {} is not supported; {supported} here",
                release.unwrap_or_default()
            )),
        }
    }
}

fn bsim3(release: Option<&str>) -> Option<Bsim3> {
    let Some(release) = release else { return Some(Bsim3::V3_3) };
    // The first that fits: 3.2 stands for any other patch level.
    let releases = [
        ("3.3", Bsim3::V3_3),
        ("3.2.4", Bsim3::V3_2_4),
        ("3.24", Bsim3::V3_2_4),
        ("3.2.3", Bsim3::V3_2_3),
        ("3.23", Bsim3::V3_2_3),
        ("3.2.2", Bsim3::V3_2_2),
        ("3.22", Bsim3::V3_2_2),
        ("3.2", Bsim3::V3_2),
        ("3.1", Bsim3::V3_1),
        ("3.0", Bsim3::V3_0),
    ];
    releases.iter().find(|(start, _)| release.starts_with(start)).map(|(_, version)| *version)
}

fn bsim4(release: Option<&str>) -> Option<Bsim4> {
    match release.map_or(Some("4.8"), |release| release.get(..3))? {
        "4.8" => Some(Bsim4::V4_8),
        "4.7" => Some(Bsim4::V4_7),
        "4.6" => Some(Bsim4::V4_6),
        "4.0" | "4.1" | "4.2" | "4.3" | "4.4" | "4.5" => Some(Bsim4::V4_5),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::ParamSet;

    use super::*;

    fn card(level: f64, version: Option<ParamValue>) -> ModelCard {
        let mut params = ParamSet::default();
        params.set("level", ParamValue::Number(level));
        if let Some(version) = version {
            params.set("version", version);
        }
        ModelCard { name: "n".to_owned(), kind: "nmos".to_owned(), params, bin: None }
    }

    /// The model that ngspice 47 takes for each, shown by its own name for it.
    #[test]
    fn versions_follow_ngspice() {
        use Bsim3::*;
        use Bsim4::*;
        for (text, expected) in [
            ("3.0", V3_0),
            ("3.01", V3_0),
            ("3.1", V3_1),
            ("3.1.1", V3_1),
            ("3.2", V3_2),
            ("3.2.0", V3_2),
            ("3.20", V3_2),
            ("3.2.1", V3_2),
            ("3.2.2", V3_2_2),
            ("3.22", V3_2_2),
            ("3.23", V3_2_3),
            ("3.2.4", V3_2_4),
            ("3.24", V3_2_4),
            ("3.3", V3_3),
            ("3.3.0", V3_3),
            ("3.30", V3_3),
        ] {
            let version = Version::of("m1", &card(8.0, Some(ParamValue::Text(text.to_owned()))));
            assert_eq!(version.unwrap(), Version::Bsim3(expected), "{text}");
        }
        for (text, expected) in [
            ("4.0", V4_5),
            ("4.2.1", V4_5),
            ("4.21", V4_5),
            ("4.5.0", V4_5),
            ("4.6.5", V4_6),
            ("4.61", V4_6),
            ("4.7", V4_7),
            ("4.8.0", V4_8),
            ("4.83", V4_8),
        ] {
            let version = Version::of("m1", &card(54.0, Some(ParamValue::Text(text.to_owned()))));
            assert_eq!(version.unwrap(), Version::Bsim4(expected), "{text}");
        }
    }

    #[test]
    fn levels_of_transistors_on_an_insulator_follow_ngspice() {
        for (level, model) in [
            (10.0, Soi::V4),
            (58.0, Soi::V4),
            (57.0, Soi::Partly),
            (56.0, Soi::Dynamic),
            (55.0, Soi::Fully),
        ] {
            // What `version` says has no effect there.
            let version = Some(ParamValue::Text("9.9".to_owned()));
            assert_eq!(Version::of("m1", &card(level, version)).unwrap(), Version::Soi(model));
        }
    }

    #[test]
    fn the_first_models_have_one_release_and_no_bins() {
        for (level, model) in [(4.0, Early::Bsim1), (5.0, Early::Bsim2)] {
            let version = Some(ParamValue::Number(9.9));
            assert_eq!(Version::of("m1", &card(level, version)).unwrap(), Version::Early(model));
            assert!(!is_binned_level(level));
        }
    }

    #[test]
    fn a_number_or_nothing_is_a_version_too() {
        let of = |level, version| Version::of("m1", &card(level, version)).unwrap();
        assert_eq!(of(49.0, None), Version::Bsim3(Bsim3::V3_3));
        assert_eq!(of(14.0, None), Version::Bsim4(Bsim4::V4_8));
        assert_eq!(of(8.0, Some(ParamValue::Number(3.24))), Version::Bsim3(Bsim3::V3_2_4));
        assert_eq!(of(54.0, Some(ParamValue::Number(4.5))), Version::Bsim4(Bsim4::V4_5));
    }

    #[test]
    fn other_versions_and_levels_are_refused() {
        for (level, text) in
            [(8.0, "2.9"), (8.0, "2"), (8.0, "3.4"), (8.0, "3"), (8.0, "4.5"), (8.0, "33")]
        {
            let version = Some(ParamValue::Text(text.to_owned()));
            let error = Version::of("m1", &card(level, version)).unwrap_err().to_string();
            assert!(error.contains(&format!("`version` = {text}")), "{error}");
            assert!(error.contains("3.0 to 3.2.4"), "{error}");
        }
        for text in ["4.9", "4", "5", "3.3", "45", ""] {
            let version = Some(ParamValue::Text(text.to_owned()));
            assert!(Version::of("m1", &card(54.0, version)).is_err(), "{text}");
        }
        for level in [1.0, 7.0, 8.5, 53.0, 15.0] {
            assert!(!is_binned_level(level));
            assert!(Version::of("m1", &card(level, None)).is_err());
        }
    }
}
