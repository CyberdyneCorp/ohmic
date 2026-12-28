//! Sizes and resistances of the drain and source regions: `acm` and `geo`.
//!
//! The rules were observed in ngspice 47, one parameter at a time; no code of
//! it was used.

use super::card::{Card, Diffusion};
use super::instance::Instance;
use crate::version::Bsim3;

/// Saturation current of a region that has none of its own, in amperes.
const DEFAULT_SATURATION: f64 = 1e-14;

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

impl Region {
    /// Saturation current in amperes, for its densities by area and by edge.
    /// With `acm=0` only a region without a size has the default. With the
    /// others every region has it whose size and densities give no current.
    pub(super) fn saturation(&self, method: i32, [bottom, edge]: [f64; 2]) -> f64 {
        let current = self.saturation_area * bottom + self.saturation_edge * edge;
        let has_size = self.saturation_area > 0.0 || self.saturation_edge > 0.0;
        if has_size && (method == 0 || current > 0.0) { current } else { DEFAULT_SATURATION }
    }
}

/// What the element gives for one end: `ad`, `pd` and `nrd`, or those of the source.
#[derive(Clone, Copy)]
struct Given {
    area: Option<f64>,
    perimeter: Option<f64>,
    squares: Option<f64>,
}

impl Given {
    fn number_of_squares(&self) -> f64 {
        self.squares.unwrap_or(1.0)
    }
}

/// Drain and source of one transistor, whose effective width is `width`.
pub(super) fn regions(card: &Card, instance: &Instance, width: f64) -> [Region; 2] {
    let j = &instance.junctions;
    let given = [
        Given { area: j.drain_area, perimeter: j.drain_perimeter, squares: j.drain_squares },
        Given { area: j.source_area, perimeter: j.source_perimeter, squares: j.source_squares },
    ];
    let law = &card.diffusion;
    // `geo` has one bit for each end that a neighbour shares.
    let is_shared = [instance.sharing & 1 != 0, instance.sharing & 2 != 0];
    let width = if law.method == 0 {
        width
    } else {
        instance.channel.width * law.width_factor + card.mask[1]
    };
    std::array::from_fn(|end| {
        let given = given[end];
        let region = match law.method {
            0 => first(card, given, instance.channel.width, width),
            1 | 11 => strip(law, width),
            2 => folded(law, given, width),
            3 => shared(law, given, width, is_shared[end]),
            12 if law.own_sizes => folded(law, given, width),
            12 => as_given(given, width),
            _ => partly_shared(law, given, width, is_shared[end]),
        };
        let resistance = if law.method == 0 {
            law.sheet * given.number_of_squares()
        } else {
            law.resistance(end, given, width)
        };
        Region { resistance, ..region }
    })
}

impl Diffusion {
    /// Resistance of drain (0) or source (1) for every `acm` but 0.
    fn resistance(&self, end: usize, given: Given, width: f64) -> f64 {
        let doped = match given.squares {
            Some(squares) => squares * self.sheet,
            None if matches!(self.method, 1 | 11) => 0.0,
            None => self.sheet * self.half_length * self.width_factor / width,
        };
        let lightly_doped = (self.under_gate + self.lightly_doped) / width;
        self.contacts[end] + doped + self.resistances[end] * lightly_doped
    }
}

/// `acm=0`, where the sizes of 3.0 and 3.1 differ from those of all others.
fn first(card: &Card, given: Given, drawn: f64, width: f64) -> Region {
    let region = match card.release {
        Bsim3::V3_0 => {
            // The current is that of the area alone.
            return Region { saturation_edge: 0.0, ..as_given(given, width) };
        }
        Bsim3::V3_1 => {
            let half = card.diffusion.half_length;
            let by_width = |size: f64| if half > 0.0 { size } else { 0.0 };
            let area = given.area.unwrap_or(by_width(2.0 * drawn * half));
            let perimeter = given.perimeter.unwrap_or(by_width(2.0 * drawn + 4.0 * half));
            // The edge at the gate always counts.
            Given { area: Some(area), perimeter: Some(perimeter.max(width)), ..given }
        }
        _ => given,
    };
    as_given(region, width)
}

/// `acm=0` and 12: the element gives all sizes. The edge at the gate is part
/// of the perimeter.
fn as_given(given: Given, width: f64) -> Region {
    with_gate_edge(given.area.unwrap_or(0.0), given.perimeter.unwrap_or(0.0), width)
}

/// A region whose `perimeter` includes the edge at the gate.
fn with_gate_edge(area: f64, perimeter: f64, width: f64) -> Region {
    Region {
        saturation_area: area,
        saturation_edge: perimeter,
        area,
        edge: (perimeter - width).max(0.0),
        gate_edge: perimeter.min(width),
        resistance: 0.0,
    }
}

/// `acm=1` and 11: a strip along the gate. The sizes of the element do not count.
fn strip(card: &Diffusion, width: f64) -> Region {
    let area = width * card.width_factor;
    Region {
        saturation_area: area,
        saturation_edge: width,
        area,
        edge: width,
        gate_edge: 0.0,
        resistance: 0.0,
    }
}

/// `acm=2`, and 12 with `calcacm=1`: a region of twice `hdif` where the element
/// gives no size.
fn folded(card: &Diffusion, given: Given, width: f64) -> Region {
    let factor = card.width_factor;
    let half = card.half_length * factor;
    let area = given.area.map_or(2.0 * half * width, |area| area * factor * factor);
    let perimeter =
        given.perimeter.map_or(4.0 * half + 2.0 * width, |perimeter| perimeter * factor);
    with_gate_edge(area, perimeter, width)
}

/// `acm=3`: as 2, but a neighbour may share the region, and the perimeter is
/// without the edge at the gate.
fn shared(card: &Diffusion, given: Given, width: f64, is_shared: bool) -> Region {
    let factor = card.width_factor;
    let half = card.half_length * factor;
    let (own_area, own_edge) = if is_shared {
        (half * width, 2.0 * half)
    } else {
        (2.0 * half * width, 4.0 * half + width)
    };
    let area = given.area.map_or(own_area, |area| area * factor * factor);
    let edge = given.perimeter.map_or(own_edge, |perimeter| perimeter * factor);
    Region {
        saturation_area: area,
        saturation_edge: edge,
        area,
        edge,
        gate_edge: width,
        resistance: 0.0,
    }
}

/// `acm=13`: the current as with 3. The capacitance follows the sizes of the
/// element, with the edge at the gate in the perimeter, and is zero without them.
fn partly_shared(card: &Diffusion, given: Given, width: f64, is_shared: bool) -> Region {
    let factor = card.width_factor;
    let Region { saturation_area, saturation_edge, .. } = shared(card, given, width, is_shared);
    let area = given.area.map_or(0.0, |area| area * factor * factor);
    let perimeter = given.perimeter.map_or(0.0, |perimeter| perimeter * factor);
    Region { saturation_area, saturation_edge, ..with_gate_edge(area, perimeter, width) }
}
