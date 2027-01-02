//! What kinds of devices there are, and how several of them act as one.

/// A kind of device. It decides which pins can be exchanged, which sizes count, and how
/// devices in parallel and in series are joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A MOSFET with drain, gate, source and bulk. Drain and source can be exchanged.
    Transistor,
    /// A resistor, whose first two pins can be exchanged.
    Resistor,
    /// A capacitor. Its plates differ, as they do on a chip.
    Capacitor,
    /// An inductor, whose first two pins can be exchanged.
    Inductor,
    /// A diode.
    Diode,
    /// A bipolar transistor.
    Bipolar,
    /// Anything else, such as a memory block: pins and sizes must agree as they are.
    Cell,
}

/// What becomes of a size when two devices are joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    /// The sizes add up.
    Sum,
    /// Their reciprocals add up, as those of resistors in parallel.
    Reciprocal,
    /// The devices can only be joined if this size is the same.
    Same,
}

/// The name of the resistance, capacitance or inductance of an element.
pub(crate) const VALUE: &str = "value";

/// Parameters that follow from how a layout is drawn. A schematic can only guess them, so they
/// are not compared.
const DRAWN: [&str; 26] = [
    "ad",
    "as",
    "pd",
    "ps",
    "nrd",
    "nrs",
    "sa",
    "sb",
    "sd",
    "sc",
    "sca",
    "scb",
    "scc",
    "nf",
    "ng",
    "mult",
    "mf",
    "area",
    "perim",
    "pj",
    "topography",
    "off",
    "ic",
    "temp",
    "dtemp",
    "geomod",
];

impl Kind {
    /// The kind with this name in a file with rules.
    pub(crate) fn of_name(name: &str) -> Option<Self> {
        Some(match name {
            "transistor" => Self::Transistor,
            "resistor" => Self::Resistor,
            "capacitor" => Self::Capacitor,
            "inductor" => Self::Inductor,
            "diode" => Self::Diode,
            "bipolar" => Self::Bipolar,
            "cell" => Self::Cell,
            _ => return None,
        })
    }

    /// The kind of an element of SPICE by its first letter.
    pub(crate) const fn of_letter(letter: char) -> Option<Self> {
        Some(match letter {
            'm' => Self::Transistor,
            'r' => Self::Resistor,
            'c' => Self::Capacitor,
            'l' => Self::Inductor,
            'd' => Self::Diode,
            'q' => Self::Bipolar,
            'j' | 'z' => Self::Cell,
            _ => return None,
        })
    }

    /// What its pins are called.
    pub(crate) const fn pins(self) -> &'static [&'static str] {
        match self {
            Self::Transistor => &["drain", "gate", "source", "bulk"],
            Self::Diode => &["anode", "cathode"],
            Self::Bipolar => &["collector", "base", "emitter", "substrate"],
            _ => &[],
        }
    }

    /// The pins that a rule lets change places.
    pub(crate) const fn pair(self) -> Option<[usize; 2]> {
        match self {
            Self::Transistor => Some([0, 2]),
            Self::Resistor | Self::Capacitor | Self::Inductor => Some([0, 1]),
            Self::Diode | Self::Bipolar | Self::Cell => None,
        }
    }

    /// Whether these pins change places unless a rule says otherwise.
    pub(crate) const fn swaps(self) -> bool {
        matches!(self, Self::Transistor | Self::Resistor | Self::Inductor)
    }

    /// Whether devices in series are joined unless a rule says otherwise.
    pub(crate) const fn joins_series(self) -> bool {
        matches!(self, Self::Resistor | Self::Capacitor | Self::Inductor)
    }

    /// Whether a size counts unless a rule says otherwise.
    pub(crate) fn compares(self, size: &str) -> bool {
        match self {
            Self::Transistor => matches!(size, "w" | "l"),
            Self::Resistor => matches!(size, VALUE | "w" | "l"),
            Self::Capacitor => matches!(size, VALUE | "w" | "l" | "area"),
            Self::Inductor => size == VALUE,
            Self::Diode => matches!(size, "area" | "pj" | "w" | "l"),
            Self::Bipolar => matches!(size, "area" | "w" | "l" | "we" | "le" | "nx" | "ny"),
            Self::Cell => !DRAWN.contains(&size),
        }
    }

    /// What becomes of a size of devices in parallel.
    pub(crate) fn parallel(self, size: &str) -> Join {
        match (self, size) {
            (Self::Transistor | Self::Resistor, "w")
            | (Self::Capacitor, VALUE)
            | (Self::Diode | Self::Bipolar | Self::Capacitor, "area")
            | (Self::Diode, "pj") => Join::Sum,
            (Self::Resistor | Self::Inductor, VALUE) => Join::Reciprocal,
            _ => Join::Same,
        }
    }

    /// What becomes of a size of devices in series.
    pub(crate) fn series(self, size: &str) -> Join {
        match (self, size) {
            (Self::Resistor | Self::Inductor, VALUE) | (Self::Resistor | Self::Transistor, "l") => {
                Join::Sum
            }
            (Self::Capacitor, VALUE) => Join::Reciprocal,
            _ => Join::Same,
        }
    }
}
