//! Pairs that carriers make in a strong field.
//!
//! Only the field along a current gives its carriers energy (K. Mayaram, UCB/ERL M88/71, eq.
//! 3.15). In the channel of a transistor the field of the gate is strong, but across the
//! current. No single edge of the mesh tells the direction of a current, so this looks at whole
//! cells.

use crate::field;
use crate::local::{MICROMETRE, POTENTIAL, Point};
use crate::plane::layers::Fields;
use crate::plane::network::{Edge, Flow, Network};
use crate::plane::section::Section;

/// The edges of a cell between its corners: two along x and two along y.
const EDGES: [[usize; 2]; 4] = [[0, 1], [2, 3], [0, 2], [1, 3]];

/// A cell of a semiconductor.
#[derive(Clone, Debug)]
pub(crate) struct Square {
    /// Its nodes.
    pub(crate) corners: [usize; 4],
    /// For each of [`EDGES`] its number, and which of its lanes is in the cell.
    lanes: [[usize; 2]; 4],
    /// The part of its area for each corner, in cm2.
    share: f64,
    /// The fields that its mobility depends on.
    pub(crate) layer: Option<Fields>,
}

/// The pairs that each corner of a cell gets, as a current in A/cm.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pairs {
    pub(crate) value: f64,
    /// The derivatives by the unknowns of the corners.
    pub(crate) by: [Point; 4],
    /// Those by the fields across the layer of the cell.
    pub(crate) by_fields: [f64; 2],
}

/// The cells with carriers of a section, whose nodes have these `numbers` in the network.
pub(crate) fn squares(section: &Section, numbers: &[usize], edges: &[Edge]) -> Vec<Square> {
    let place: std::collections::HashMap<[usize; 2], usize> =
        edges.iter().enumerate().map(|(index, edge)| (edge.ends, index)).collect();
    let square = |cell: usize| {
        let places = section.grid.corners(cell);
        let corners = places.map(|place| numbers[place]);
        let mut lanes = [[0; 2]; 4];
        for (own, ends) in lanes.iter_mut().zip(EDGES) {
            let edge = *place.get(&ends.map(|end| corners[end]))?;
            let mut beside = section.beside(ends.map(|end| places[end]));
            *own = [edge, edges[edge].lane(beside.position(|(other, ..)| other == cell)?)];
        }
        let [low, high] = [places[0], places[3]].map(|place| section.grid.place(place));
        let share = (high[0] - low[0]) * (high[1] - low[1]) * MICROMETRE * MICROMETRE / 4.0;
        let [edge, lane] = lanes[0];
        Some(Square { corners, lanes, share, layer: edges[edge].fields(lane) })
    };
    (0..section.cells.len()).filter(|cell| section.has_carriers(*cell)).filter_map(square).collect()
}

/// The means of what the four edges have, along x and along y.
fn mean(of_edges: [f64; 4]) -> [f64; 2] {
    let [a, b, c, d] = of_edges;
    [f64::midpoint(a, b), f64::midpoint(c, d)]
}

impl Square {
    pub(crate) fn pairs(&self, network: &Network, points: &[Point]) -> Pairs {
        let flows = self.lanes.map(|[edge, lane]| network.flow(edge, lane, points));
        let mut found = Pairs::default();
        for carrier in [0, 1] {
            self.add(carrier, &flows, &mut found);
        }
        found
    }

    /// Adds the pairs that electrons (0) or holes (1) make.
    fn add(&self, carrier: usize, flows: &[Flow; 4], found: &mut Pairs) {
        let current = mean(flows.each_ref().map(|flow| flow.currents.each[carrier].value));
        let field = mean(flows.each_ref().map(|flow| flow.currents.fields[carrier]));
        let size = current[0].hypot(current[1]);
        let direction = current.map(|part| part / size);
        let along = field[0] * direction[0] + field[1] * direction[1];
        // Carriers that diffuse against the field gain no energy from it. Without a current
        // there is no direction, and this is no number.
        if along.is_nan() || along <= 0.0 {
            return;
        }
        let (rate, slope) = field::avalanche(carrier, along);
        found.value += self.share * rate * size;
        for (at, flow) in flows.iter().enumerate() {
            let axis = at / 2;
            // Each edge has one half of the mean.
            let half = self.share / 2.0;
            let turn = slope * (field[axis] - along * direction[axis]);
            let by_current = half * (turn + rate * direction[axis]);
            let by_field = half * slope * current[axis];
            let flux = &flow.currents.each[carrier];
            let by_step = by_current * flux.by_step - by_field / flow.length;
            let [from, to] = EDGES[at];
            found.by[from][POTENTIAL] -= by_step;
            found.by[to][POTENTIAL] += by_step;
            found.by[from][1 + carrier] += by_current * flux.by_left;
            found.by[to][1 + carrier] += by_current * flux.by_right;
            for (by, currents) in found.by_fields.iter_mut().zip(&flow.by_field) {
                *by += by_current * currents.each[carrier].value;
            }
        }
    }
}
