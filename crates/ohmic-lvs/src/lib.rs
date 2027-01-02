//! Compares the netlist of a layout with that of its schematic (LVS).
//!
//! [`compare`] makes both circuits flat, joins devices in parallel and in series, and looks for
//! a way to lay one onto the other. "They match" always comes with such a way, which a
//! second and simpler function has checked pin by pin. In doubt the answer is no.
//!
//! Cells that both netlists call many times are compared once, which [`compare_cells`] tells more
//! about. The report is that of the flat circuits, which [`compare_flat`] always makes.
//!
//! ```
//! use ohmic_circuit::{Changes, LoadContext, Parsed};
//! use ohmic_lvs::{Netlist, Rules, Verdict, compare};
//!
//! let read = |text: &str| {
//!     let (changes, context) = (Changes::default(), LoadContext::default());
//!     Parsed::read("inverter.spice".into(), text.to_owned(), &changes, &context)
//! };
//! // The layout has two fingers, one with its drain on the left.
//! let layout = read("* layout
//! .subckt inv a y vdd vss
//! M0 y a vss vss nch w=1u l=0.15u
//! M1 vss a y vss nch w=1u l=0.15u
//! M2 y a vdd vdd pch w=4u l=0.15u
//! .ends");
//! let schematic = read("* schematic
//! .subckt inv a y vdd vss
//! Mn y a vss vss nch w=2u l=0.15u
//! Mp y a vdd vdd pch w=4u l=0.15u
//! .ends");
//! let netlists = [&layout, &schematic].map(|parsed| Netlist::new(parsed, None));
//! let report = compare(netlists, &Rules::default()).unwrap();
//! assert_eq!(report.verdict, Verdict::Match);
//! ```

#[cfg(test)]
mod cell_tests;
mod circuit;
pub mod code;
mod compare;
mod diagnose;
mod graph;
mod hierarchy;
mod kind;
mod partition;
mod pins;
#[cfg(test)]
mod random_tests;
mod read;
mod reduce;
mod report;
mod rules;
mod saving;
mod search;
mod verilog;

use ohmic_base::Diagnostic;

pub use circuit::Size;
pub use kind::Kind;
pub use ohmic_circuit::Parsed;
pub use report::{
    ClassReport, DeviceName, PinDifference, RepeatedCell, Report, SizeDifference, Verdict,
    WrongNet, WrongPin,
};
pub use rules::Rules;
pub use verilog::{Drawn, Mistakes, Origin, is_verilog, read_verilog};

/// The two netlists of a comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    /// What was extracted from the layout.
    Layout,
    /// What the layout should be.
    Schematic,
}

impl std::fmt::Display for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Layout => "layout",
            Self::Schematic => "schematic",
        })
    }
}

/// A netlist, and what to compare of it.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Netlist<'a> {
    /// The statements.
    pub parsed: &'a Parsed,
    /// The subcircuit to compare. Without a name it is the main circuit, or if that is empty
    /// the only subcircuit that no other one uses.
    pub cell: Option<&'a str>,
    /// What the netlist itself cannot say, if it was made from something else.
    pub origin: Option<&'a Origin>,
}

impl<'a> Netlist<'a> {
    /// A netlist with the name of the subcircuit to compare.
    #[must_use]
    pub const fn new(parsed: &'a Parsed, cell: Option<&'a str>) -> Self {
        Self { parsed, cell, origin: None }
    }

    /// Adds what [`read_verilog`] says about the netlist.
    #[must_use]
    pub const fn with_origin(self, origin: &'a Origin) -> Self {
        Self { origin: Some(origin), ..self }
    }
}

/// Why two netlists cannot be compared.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The errors of one netlist.
    Netlist(Side, Vec<Diagnostic>),
    /// The netlists do not agree on what a device is, or a rule does not fit one.
    Devices(String),
}

/// Compares a layout with its schematic, in this order.
pub fn compare(netlists: [Netlist<'_>; 2], rules: &Rules) -> Result<Report, Refusal> {
    compare_cells(netlists, rules).map(|(report, _)| report)
}

/// The same as [`compare`], and the cells that were compared once for all their calls. There are
/// none if the circuits were made flat: because that is as fast, or because something differs.
pub fn compare_cells(
    netlists: [Netlist<'_>; 2],
    rules: &Rules,
) -> Result<(Report, Vec<RepeatedCell>), Refusal> {
    let found =
        saving::room(netlists, rules).and_then(|room| hierarchy::compare(netlists, rules, room));
    let Some((report, once)) = found else {
        return Ok((compare_flat(netlists, rules)?, Vec::new()));
    };
    Ok((with_used_boxes(report, rules)?, once))
}

/// The same as [`compare`], but always with flat circuits. It can take much longer and much more
/// memory.
pub fn compare_flat(netlists: [Netlist<'_>; 2], rules: &Rules) -> Result<Report, Refusal> {
    let [layout, schematic] = netlists;
    let read = |netlist, side| {
        read::read(netlist, side, rules).map_err(|found| Refusal::Netlist(side, found))
    };
    let mut layout = read(layout, Side::Layout)?;
    let mut schematic = read(schematic, Side::Schematic)?;
    circuit::Circuit::align(&mut layout, &mut schematic).map_err(Refusal::Devices)?;
    with_used_boxes(with_gaps(compare::compare([layout, schematic]), netlists), rules)
}

/// Refuses a name for black boxes that no cell has, which is a mistake in the name.
fn with_used_boxes(report: Report, rules: &Rules) -> Result<Report, Refusal> {
    let is_cell = |class: &&ClassReport| class.kind == Kind::Cell;
    let cells = report.classes.iter().filter(is_cell).map(|class| &class.name[..]);
    match rules.unused_black_box(cells) {
        Some(name) => {
            Err(Refusal::Devices(format!("no cell of both netlists fits the black box `{name}`")))
        }
        None => Ok(report),
    }
}

/// Adds what the verdict does not cover.
fn with_gaps(mut report: Report, netlists: [Netlist<'_>; 2]) -> Report {
    // What is least expected comes first, as a line with the verdict has no room for all.
    let origins = netlists.iter().filter_map(|netlist| netlist.origin);
    let mut gaps: Vec<String> = origins.flat_map(|origin| origin.guesses.iter().cloned()).collect();
    if report.named == 0 {
        gaps.push("the names of the pins".to_owned());
    }
    let is_box = |class: &&ClassReport| class.kind == Kind::Cell && class.drawn != [0, 0];
    let boxes = report.classes.iter().filter(is_box);
    gaps.extend(boxes.map(|class| format!("the inside of `{}`", class.name)));
    let left_out = report.classes.iter().filter(|class| class.left_out != [0, 0]);
    gaps.extend(left_out.map(|class| format!("`{}`, left out by a rule", class.name)));
    report.not_checked = gaps;
    report
}
