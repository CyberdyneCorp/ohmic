//! The programs whose netlists differ in the meaning of the same text.

use std::fmt;
use std::str::FromStr;

/// The program that a netlist was written for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dialect {
    /// ngspice, whose language is that of Ohmic itself.
    #[default]
    Ngspice,
    /// HSPICE.
    Hspice,
    /// `PSpice`.
    Pspice,
    /// `LTspice`.
    Ltspice,
}

impl Dialect {
    /// Every dialect.
    pub const ALL: [Self; 4] = [Self::Ngspice, Self::Hspice, Self::Pspice, Self::Ltspice];

    /// The name that selects it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ngspice => "ngspice",
            Self::Hspice => "hspice",
            Self::Pspice => "pspice",
            Self::Ltspice => "ltspice",
        }
    }

    /// Whether libraries for `PSpice` can be read as they are. `LTspice` takes
    /// over much of that program, such as `ako` and the smooth switches.
    #[must_use]
    pub const fn reads_pspice_models(self) -> bool {
        matches!(self, Self::Pspice | Self::Ltspice)
    }

    /// The dialect that a value of the ngspice variable `ngbehavior` asks for.
    /// `None` means that it asks for something else, such as KiCad.
    ///
    /// ngspice can mix programs, as in `ltpsa`, and there both follow the
    /// models of `PSpice`, which decide here.
    #[must_use]
    pub fn from_behavior(value: &str) -> Option<Self> {
        let value = value.to_ascii_lowercase();
        let value = value.strip_suffix('a').unwrap_or(&value);
        match value {
            "" | "all" | "default" => Some(Self::Ngspice),
            "hs" => Some(Self::Hspice),
            "ps" | "ltps" | "pslt" => Some(Self::Pspice),
            "lt" => Some(Self::Ltspice),
            _ => None,
        }
    }
}

impl fmt::Display for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Dialect {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let known = Self::ALL.into_iter().find(|known| known.name().eq_ignore_ascii_case(text));
        known.ok_or_else(|| {
            format!("`{text}` is not a dialect; use ngspice, hspice, pspice or ltspice")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_ngbehavior() {
        for dialect in Dialect::ALL {
            assert_eq!(dialect.name().parse(), Ok(dialect));
        }
        assert_eq!("PSpice".parse(), Ok(Dialect::Pspice));
        assert!("spice".parse::<Dialect>().is_err());
        for (value, expected) in [
            ("hsa", Some(Dialect::Hspice)),
            ("ps", Some(Dialect::Pspice)),
            ("ltpsa", Some(Dialect::Pspice)),
            ("LTA", Some(Dialect::Ltspice)),
            ("a", Some(Dialect::Ngspice)),
            ("kiltpsa", None),
            ("eg", None),
        ] {
            assert_eq!(Dialect::from_behavior(value), expected, "{value}");
        }
    }
}
