//! The resistors and capacitors of the wires of a layout.
//!
//! [`read`] understands DSPF, the comments and elements of SPICE that tools for extraction
//! write, and SPEF, the exchange format of IEEE 1481. Both become a [`Network`]. [`reduce()`]
//! makes a network smaller, with an error that has a bound.
//!
//! The files are untrusted: memory grows in proportion to them, and whatever they contain is
//! reported and never panics.

mod dspf;
mod network;
pub mod reduce;
mod spef;
mod text;

use ohmic_base::{Diagnostic, SourceId};

pub use network::{Branch, Net, Network, NodeId, Pin, PinKind};
pub use reduce::{Limits, Mesh, Part, Reduced, reduce};

/// A file that does not have the form it should have.
pub const MALFORMED: &str = "E1301";
/// Something in a file that is known, but cannot be used.
pub const UNSUPPORTED: &str = "E1302";
/// A file is too large, or repeats its names too often.
pub const TOO_LARGE: &str = "E1303";
/// Something in a file was left out.
pub const LEFT_OUT: &str = "W1301";

/// Which of three values to take where a file has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corner {
    /// The first one.
    Minimum,
    /// The one in the middle.
    #[default]
    Typical,
    /// The last one.
    Maximum,
}

impl std::str::FromStr for Corner {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, ()> {
        match name {
            "min" => Ok(Self::Minimum),
            "typ" => Ok(Self::Typical),
            "max" => Ok(Self::Maximum),
            _ => Err(()),
        }
    }
}

/// Reads a DSPF or SPEF file. Its messages are about places in `source`. With an error among
/// them, the network is not complete.
///
/// ```
/// use ohmic_base::SourceId;
/// use ohmic_parasitics::{Corner, read};
///
/// let text = "*|DSPF 1.0\n*|NET a 2e-15\n*|P (a I 0 0 0)\n*|I (M1:g M1 g I 0 1 0)\n\
///             R1 a M1:g 20\nC1 a 0 1f\nC2 M1:g 0 1f\n";
/// let (network, messages) = read(text, SourceId(0), Corner::Typical);
/// assert!(messages.is_empty());
/// assert_eq!(network.resistors[0].value, 20.0);
/// assert_eq!(network.capacitance(0), 2e-15);
/// ```
#[must_use]
pub fn read(text: &str, source: SourceId, corner: Corner) -> (Network, Vec<Diagnostic>) {
    let first = text.trim_start_matches('\u{feff}').split_whitespace().find(|word| *word != "*");
    if first.is_some_and(|word| word.eq_ignore_ascii_case("*spef")) || !has_dspf_mark(text) {
        spef::read(text, source, corner)
    } else {
        dspf::read(text, source)
    }
}

/// Whether a line begins with the mark of the comments of DSPF.
fn has_dspf_mark(text: &str) -> bool {
    text.lines().any(|line| line.trim_start().starts_with("*|"))
}
