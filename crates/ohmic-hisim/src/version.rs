//! Which model a card asks for.

use ohmic_base::SimResult;
use ohmic_device::{ModelCard, ParamValue};
use ohmic_models::kit::device_error;

/// `level` of HiSIM2 and of HiSIM_HV.
const HISIM2: f64 = 68.0;
const HISIM_HV: f64 = 73.0;

/// The models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Version {
    /// HiSIM2 2.8.0.
    Hisim2,
    /// HiSIM_HV 2.2.0.
    HisimHv,
}

fn has_level(card: &ModelCard, belongs: impl FnOnce(f64) -> bool) -> bool {
    let is_mos = matches!(card.kind.as_str(), "nmos" | "pmos");
    is_mos && card.params.number("level").is_some_and(belongs)
}

/// Whether `card` is for a model of this crate. `level` alone tells it.
#[must_use]
pub fn is_hisim(card: &ModelCard) -> bool {
    has_level(card, is_binned_level)
}

/// Whether `card` is for HiSIM_HV, whose elements may have a node for the
/// substrate and one for the temperature after the usual four.
#[must_use]
pub fn is_high_voltage(card: &ModelCard) -> bool {
    has_level(card, |level| level == HISIM_HV)
}

/// Whether `level` is one of this crate, whose cards may be divided into bins by
/// size.
#[must_use]
pub fn is_binned_level(level: f64) -> bool {
    level == HISIM2 || level == HISIM_HV
}

/// What `version` says, or `None` without it.
fn release(card: &ModelCard) -> Result<Option<String>, String> {
    match card.params.get("version") {
        None => Ok(None),
        Some(ParamValue::Text(text)) => Ok(Some(text.trim().to_owned())),
        Some(ParamValue::Number(number)) => Ok(Some(format!("{number}"))),
        Some(ParamValue::List(_)) => Err("`version` needs one value".to_owned()),
    }
}

impl Version {
    /// The model and release of `card`, or an error that names what is missing.
    pub(crate) fn of(instance: &str, card: &ModelCard) -> SimResult<Self> {
        let refuse =
            |message: String| device_error(instance, format!("model `{}`: {message}", card.name));
        if !is_hisim(card) {
            return Err(refuse("this is not a HiSIM model".to_owned()));
        }
        let release = release(card).map_err(refuse)?;
        let release = release.as_deref();
        if is_high_voltage(card) {
            return match release {
                None | Some("2.2" | "2.20" | "2.2.0") => Ok(Self::HisimHv),
                Some(other) => {
                    let why = if other.starts_with('1') {
                        "; the terms of the older releases differ, so they are left out"
                    } else {
                        ""
                    };
                    Err(refuse(format!(
                        "`version` = {other} is not supported; HiSIM_HV has only 2.2.0 here{why}"
                    )))
                }
            };
        }
        // The original counts in hundredths.
        match release {
            None | Some("2.8" | "2.80" | "2.8.0" | "280") => Ok(Self::Hisim2),
            Some(other) => {
                Err(refuse(format!("`version` = {other} is not supported; HiSIM2 has 2.8.0 here")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::ParamSet;

    use super::*;

    fn card(kind: &str, level: f64, version: Option<ParamValue>) -> ModelCard {
        let mut params = ParamSet::default();
        params.set("level", ParamValue::Number(level));
        if let Some(version) = version {
            params.set("version", version);
        }
        ModelCard { name: "n".to_owned(), kind: kind.to_owned(), params, bin: None }
    }

    #[test]
    fn the_level_tells_the_model() {
        assert!(is_hisim(&card("nmos", 68.0, None)));
        assert!(is_hisim(&card("pmos", 68.0, None)));
        for (kind, level) in [("npn", 68.0), ("nmos", 61.0), ("nmos", 72.0), ("nmos", 54.0)] {
            assert!(!is_hisim(&card(kind, level, None)), "{kind} {level}");
        }
    }

    #[test]
    fn another_release_is_an_error() {
        let text = |text: &str| ParamValue::Text(text.to_owned());
        for version in [ParamValue::Number(280.0), ParamValue::Number(2.8), text("2.8.0")] {
            assert_eq!(
                Version::of("m1", &card("nmos", 68.0, Some(version))).ok(),
                Some(Version::Hisim2)
            );
        }
        for version in
            [ParamValue::Number(270.0), ParamValue::Number(2.7), text("2.7.0"), text("x")]
        {
            let error = Version::of("m1", &card("nmos", 68.0, Some(version))).unwrap_err();
            assert!(error.to_string().contains("HiSIM2 has 2.8.0"), "{error}");
        }
        for version in [ParamValue::Number(2.2), text("2.20"), text("2.2.0")] {
            assert_eq!(
                Version::of("m1", &card("pmos", 73.0, Some(version))).ok(),
                Some(Version::HisimHv)
            );
        }
        for (version, why) in [("1.24", "terms"), ("1.2.4", "terms"), ("2.1.0", "only 2.2.0")] {
            let error = Version::of("m1", &card("nmos", 73.0, Some(text(version)))).unwrap_err();
            assert!(error.to_string().contains(why), "{error}");
        }
    }
}
