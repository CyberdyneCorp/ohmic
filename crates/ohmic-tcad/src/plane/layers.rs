//! The layers below interfaces where carriers move along a surface.
//!
//! The model is that of D. A. Gates, "An inversion-layer mobility model for CODECS",
//! Memorandum UCB/ERL M90/96 (1990), with one field across the layer for each cell, as measured
//! with ngspice 47.

use ohmic_models::kit::CHARGE;

use crate::local::{MICROMETRE, POTENTIAL, Point};
use crate::plane::grid::Lines;
use crate::plane::section::Section;

/// An interface below which a card asks for a layer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layer {
    /// The domains on both sides, of which the second may be any other.
    pub(crate) domain: f64,
    pub(crate) neighbor: Option<f64>,
    pub(crate) lines: Lines,
    /// In um. If it is not above zero, it is the Debye length at the interface.
    pub(crate) depth: f64,
}

/// The fields across a layer at the interface and at a cell, which are the same for the first one.
pub(crate) type Fields = [Across; 2];

/// How four potentials give a field.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Across {
    pub(crate) nodes: [usize; 4],
    /// In 1/cm.
    pub(crate) weights: [f64; 4],
}

impl Across {
    pub(crate) fn of(&self, points: &[Point]) -> f64 {
        self.nodes.iter().zip(self.weights).map(|(node, w)| w * points[*node][POTENTIAL]).sum()
    }
}

/// For each cell of a section how to find the fields across its layer, if it is in one. The first
/// layer counts. `volts` is the thermal voltage.
///
/// Cells at a contact are in none, as in ngspice.
pub(crate) fn find(section: &Section, volts: f64) -> Vec<Option<Fields>> {
    let mut found = vec![None; section.cells.len()];
    let mut is_contact = vec![false; section.grid.count()];
    let of_contacts = section.contacts.iter().flat_map(|contact| &contact.nodes);
    of_contacts.for_each(|node| is_contact[*node] = true);
    for layer in &section.layers {
        for ends in section.ways() {
            let Some(start) = Start::new(section, layer, ends) else { continue };
            let depth = if layer.depth > 0.0 { layer.depth } else { start.debye(section, volts) };
            for (cell, across) in start.cells(section, depth) {
                let corners = section.grid.corners(cell);
                if !corners.iter().any(|node| is_contact[*node]) {
                    found[cell].get_or_insert(across);
                }
            }
        }
    }
    found
}

/// Whether a layer has a place: where a semiconductor meets an insulator.
pub(crate) fn has_place(section: &Section, layer: &Layer) -> bool {
    section.ways().into_iter().any(|ends| Start::new(section, layer, ends).is_some())
}

/// Where an edge of the mesh is at the interface of a layer.
struct Start {
    ends: [usize; 2],
    /// The axis across the interface.
    axis: usize,
    /// The cells in the semiconductor and in the insulator.
    inside: usize,
    outside: usize,
}

impl Start {
    fn new(section: &Section, layer: &Layer, ends: [usize; 2]) -> Option<Self> {
        let is_in_box = ends.iter().all(|node| layer.lines.has_node(&section.grid, *node));
        let [first, second] = section.grid.around(ends);
        let pair = [first?, second?];
        let [a, b] = pair.map(|cell| section.cells[cell]);
        let domains = [f64::from(a?.domain), f64::from(b?.domain)];
        let is_meant = [domains, [domains[1], domains[0]]].iter().any(|[own, other]| {
            *own == layer.domain && layer.neighbor.is_none_or(|neighbor| neighbor == *other)
        });
        let is_insulator =
            [a?, b?].map(|cell| section.mediums[cell.medium].material.is_insulator());
        let [inside, outside] = match is_insulator {
            [false, true] => pair,
            [true, false] => [pair[1], pair[0]],
            _ => return None,
        };
        let axis = usize::from(ends[1] == ends[0] + 1);
        (is_in_box && is_meant).then_some(Self { ends, axis, inside, outside })
    }

    /// The Debye length for the doping at the interface, in um.
    fn debye(&self, section: &Section, volts: f64) -> f64 {
        let doping: f64 = self.ends.iter().map(|node| section.doping[*node].total / 2.0).sum();
        let permittivity = section.permittivity(self.inside);
        (permittivity * volts / (CHARGE * doping)).sqrt() / MICROMETRE
    }

    /// The cells of the semiconductor that begin within `depth` um below the interface.
    fn cells(&self, section: &Section, depth: f64) -> impl Iterator<Item = (usize, Fields)> {
        let (grid, axis, outside) = (&section.grid, self.axis, self.outside);
        let is_later = self.inside > outside;
        let stride = if axis == 0 { 1 } else { grid.size()[0] - 1 };
        let next = move |cell: &usize| {
            let line = grid.line(*cell, axis);
            let is_last = if is_later { line + 2 == grid.lines[axis].len() } else { line == 0 };
            (!is_last).then(|| if is_later { cell + stride } else { cell - stride })
        };
        let surface = grid.place(self.ends[0])[axis];
        let begins = move |cell: usize| {
            let line = grid.line(cell, axis) + usize::from(!is_later);
            (grid.lines[axis][line] - surface).abs()
        };
        std::iter::successors(Some(self.inside), next)
            .take_while(move |cell| section.has_carriers(*cell) && begins(*cell) < depth)
            .map(move |cell| {
                // The field in the insulator is better known, since it is the same throughout.
                let factor = section.permittivity(outside) / section.permittivity(self.inside);
                let surface = across(section, outside, axis, factor);
                let is_first = cell == self.inside;
                (cell, [surface, if is_first { surface } else { across(section, cell, axis, 1.0) }])
            })
    }
}

/// `factor` times the mean field in a cell along an axis.
fn across(section: &Section, cell: usize, axis: usize, factor: f64) -> Across {
    let grid = &section.grid;
    let line = grid.line(cell, axis);
    let length = (grid.lines[axis][line + 1] - grid.lines[axis][line]) * MICROMETRE;
    let weight = factor / (2.0 * length);
    let is_far = if axis == 0 { [false, true, false, true] } else { [false, false, true, true] };
    let weights = is_far.map(|is_far| if is_far { weight } else { -weight });
    Across { nodes: grid.corners(cell), weights }
}
