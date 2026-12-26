//! Sizes and resistances of the drain and source regions: `acm` and `geo`.

use super::card::{Card, Diffusion};
use super::instance::Instance;

/// One end of the channel, in square metres and metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Region {
    /// Area and length of the edge that carry the saturation current.
    pub(super) saturation_area: f64,
    pub(super) saturation_edge: f64,
    /// Area, edge and edge at the gate that make up the capacitance.
    pub(super) area: f64,
    pub(super) edge: f64,
    pub(super) gate_edge: f64,
    /// Resistance in ohms.
    pub(super) resistance: f64,
}

/// Drain and source of one transistor, whose effective width is `width`.
pub(super) fn regions(card: &Card, instance: &Instance, width: f64) -> [Region; 2] {
    let j = &instance.junctions;
    let given = [
        (j.drain_area, j.drain_perimeter, j.drain_squares),
        (j.source_area, j.source_perimeter, j.source_squares),
    ];
    given.map(|(area, perimeter, squares)| {
        as_given(&card.diffusion, area, perimeter, squares, width)
    })
}

/// `acm=0`: the element gives all sizes. The edge at the gate is part of the
/// perimeter.
fn as_given(
    card: &Diffusion,
    area: Option<f64>,
    perimeter: Option<f64>,
    squares: Option<f64>,
    width: f64,
) -> Region {
    let (area, perimeter) = (area.unwrap_or(0.0), perimeter.unwrap_or(0.0));
    Region {
        saturation_area: area,
        saturation_edge: perimeter,
        area,
        edge: (perimeter - width).max(0.0),
        gate_edge: perimeter.min(width),
        resistance: card.sheet * squares.unwrap_or(1.0),
    }
}
