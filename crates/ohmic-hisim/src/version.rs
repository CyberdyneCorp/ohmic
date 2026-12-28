//! Which model a card asks for.

use ohmic_base::SimResult;
use ohmic_device::{ModelCard, ParamValue};
use ohmic_models::kit::device_error;

/// `level` of HiSIM2.
const HISIM2: f64 = 68.0;

/// The models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Version {
    /// HiSIM2 2.8.0.
    Hisim2,
}

/// Whether `card` is for a model of this crate. `level` alone tells it.
#[must_use]
pub fn is_hisim(card: &ModelCard) -> bool {
    let is_mos = matches!(card.kind.as_str(), "nmos" | "pmos");
    is_mos && card.params.number("level").is_some_and(is_binned_level)
}

/// Whether `level` is one of this crate, whose cards may be divided into bins by
/// size.
#[must_use]
pub fn is_binned_level(level: f64) -> bool {
    level == HISIM2
}

impl Version {
    /// The model and release of `card`, or an error that names what is missing.
    pub(crate) fn of(instance: &str, card: &ModelCard) -> SimResult<Self> {
        let refuse = |message: String| {
            Err(device_error(instance, format!("model `{}`: {message}", card.name)))
        };
        if !is_hisim(card) {
            return refuse("this is not a HiSIM model".to_owned());
        }
        let release = match card.params.get("version") {
            None => return Ok(Self::Hisim2),
            Some(ParamValue::Text(text)) => text.trim().to_owned(),
            Some(ParamValue::Number(number)) => format!("{number}"),
            Some(ParamValue::List(_)) => return refuse("`version` needs one value".to_owned()),
        };
        // The original counts in hundredths.
        match release.as_str() {
            "2.8" | "2.80" | "2.8.0" | "280" => Ok(Self::Hisim2),
            _ => refuse(format!("`version` = {release} is not supported; HiSIM2 has 2.8.0 here")),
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
        for (kind, level) in [("npn", 68.0), ("nmos", 61.0), ("nmos", 73.0), ("nmos", 54.0)] {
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
    }
}
