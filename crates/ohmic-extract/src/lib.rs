//! Finds the devices and wires in a chip layout and writes them as a netlist.
//!
//! A layout in GDSII is only a set of shapes on numbered layers. [`Rules`] say what they mean:
//! which layers conduct, where they are connected, and what makes a transistor. [`extract`]
//! finds what is there; `ohmic-lvs` can then compare it with the schematic.
//!
//! ```no_run
//! use ohmic_base::SourceId;
//! use ohmic_extract::{Layout, Options, Rules, extract};
//!
//! let layout = Layout::read(&std::fs::read("inverter.gds")?)?;
//! let rules = Rules::read(SourceId(0), Rules::text_of("sky130").unwrap()).unwrap();
//! let found = extract(&layout, &rules, &Options::default()).unwrap();
//! println!("{}", found.netlist("inverter.gds"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod code;
mod flat;
mod gds;
mod grid;
mod links;
mod netlist;
mod parts;
mod problem;
#[cfg(test)]
mod random_tests;
mod rules;
mod sweep;

pub use gds::Layout;
pub use netlist::{Extraction, Found};
pub use problem::Problem;
pub use rules::Rules;

/// What to find in a layout.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The cell, or without a name the only one that no other cell uses.
    pub cell: Option<String>,
    /// Nets whose pieces will be connected outside the cell, such as supplies.
    pub joined: Vec<String>,
}

/// Finds the circuit of a cell, with all cells in it. The errors say why a netlist would be wrong.
pub fn extract(
    layout: &Layout,
    rules: &Rules,
    options: &Options,
) -> Result<Extraction, Vec<Problem>> {
    extract_in_tiles(layout, rules, options, CORNERS_IN_A_TILE)
}

/// How many corners of outlines a tile has on average.
const CORNERS_IN_A_TILE: usize = 1500;

fn extract_in_tiles(
    layout: &Layout,
    rules: &Rules,
    options: &Options,
    corners: usize,
) -> Result<Extraction, Vec<Problem>> {
    let in_micrometres = |problems: Vec<Problem>| -> Vec<Problem> {
        problems.into_iter().map(|problem| problem.in_micrometres(layout.unit)).collect()
    };
    let cell = find(layout, options.cell.as_deref())
        .map_err(|message| vec![Problem::error(message, None)])?;
    let flat = flat::Flat::new(layout, cell, rules).map_err(|error| in_micrometres(vec![error]))?;
    let name = &layout.cells[cell].name;
    let Some(plane) = grid::Plane::new(&flat, rules, corners) else {
        let message = format!("`{name}` has no shape on a layer that the rules name");
        return Err(vec![Problem::error(message, None)]);
    };
    let found = netlist::read(name, &flat, &plane, rules, layout.unit, &options.joined);
    let mut found = found.map_err(in_micrometres)?;
    found.warnings.extend(about(&flat));
    found.warnings = in_micrometres(found.warnings);
    Ok(found)
}

fn find(layout: &Layout, name: Option<&str>) -> Result<usize, String> {
    if let Some(name) = name {
        let same = |cell: &gds::Cell| cell.name.eq_ignore_ascii_case(name);
        let exact = layout.places.get(name).copied();
        return exact
            .or_else(|| layout.cells.iter().position(same))
            .ok_or_else(|| format!("the layout has no cell `{name}`"));
    }
    match layout.tops()[..] {
        [top] => Ok(layout.places[top]),
        [] => Err("the layout has no cell".into()),
        ref tops => {
            let some: Vec<_> = tops.iter().take(5).map(|name| format!("`{name}`")).collect();
            let more = if tops.len() > 5 { ", ..." } else { "" };
            Err(format!("the layout has several cells to choose from: {}{more}", some.join(", ")))
        }
    }
}

/// What the shapes of a layout may hide.
fn about(flat: &flat::Flat) -> Vec<Problem> {
    let mut problems = Vec::new();
    if !flat.unknown.is_empty() {
        let layers: Vec<_> =
            flat.unknown.iter().map(|(layer, kind)| format!("{layer}/{kind}")).collect();
        let message = format!("the rules do not name these layers: {}", layers.join(", "));
        problems.push(Problem::warning(message, None));
    }
    if let Some(at) = flat.any_angle {
        let message = "edges at angles other than 45 and 90 degrees became stairs, so sizes of \
                       devices with such edges are up to 8 % off";
        problems.push(Problem::warning(message, Some(at)));
    }
    problems
}
