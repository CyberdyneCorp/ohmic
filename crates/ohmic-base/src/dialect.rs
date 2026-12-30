//! The programs whose netlists differ in the meaning of the same text.

use std::fmt;
use std::str::FromStr;

/// The program that a netlist was written for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dialect {
    /// ngspice, whose language is that of Ohmic itself.
    #[default]
    Ngspice,
    /// ngspice after `set ngbehavior=hsa`, as the open design kits ask for it: other powers of
    /// negative numbers, and bins by the width of one finger.
    NgspiceHs,
    /// HSPICE.
    Hspice,
    /// `PSpice`.
    Pspice,
    /// `LTspice`.
    Ltspice,
}

impl Dialect {
    /// Every dialect.
    pub const ALL: [Self; 5] =
        [Self::Ngspice, Self::NgspiceHs, Self::Hspice, Self::Pspice, Self::Ltspice];

    /// The name that selects it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ngspice => "ngspice",
            Self::NgspiceHs => "ngspice-hs",
            Self::Hspice => "hspice",
            Self::Pspice => "pspice",
            Self::Ltspice => "ltspice",
        }
    }

    /// Whether the statements mean what they mean in ngspice.
    #[must_use]
    pub const fn is_ngspice(self) -> bool {
        matches!(self, Self::Ngspice | Self::NgspiceHs)
    }

    /// Whether libraries for `PSpice` can be read as they are. `LTspice` takes
    /// over much of that program, such as `ako` and the smooth switches.
    #[must_use]
    pub const fn reads_pspice_models(self) -> bool {
        matches!(self, Self::Pspice | Self::Ltspice)
    }

    /// The dialect that a value of the ngspice variable `ngbehavior` asks for.
    /// `None` means that it asks for something else, such as Eagle.
    ///
    /// ngspice can mix programs, as in `ltpsa`, and there both follow the
    /// models of `PSpice`, which decide here.
    #[must_use]
    pub fn from_behavior(value: &str) -> Option<Self> {
        let value = value.to_ascii_lowercase();
        let value = value.strip_suffix('a').unwrap_or(&value);
        // With `ki`, `/gnd` is the ground, which it is in every netlist of KiCad here.
        let value = value.strip_prefix("ki").unwrap_or(value);
        match value {
            "" | "all" | "default" => Some(Self::Ngspice),
            "hs" => Some(Self::NgspiceHs),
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
            format!("`{text}` is not a dialect; use ngspice, ngspice-hs, hspice, pspice or ltspice")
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
            ("hsa", Some(Dialect::NgspiceHs)),
            ("ps", Some(Dialect::Pspice)),
            ("ltpsa", Some(Dialect::Pspice)),
            ("LTA", Some(Dialect::Ltspice)),
            ("a", Some(Dialect::Ngspice)),
            ("kiltpsa", Some(Dialect::Pspice)),
            ("ki", Some(Dialect::Ngspice)),
            ("eg", None),
        ] {
            assert_eq!(Dialect::from_behavior(value), expected, "{value}");
        }
    }
}
