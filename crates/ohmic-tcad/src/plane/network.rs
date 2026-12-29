//! The discretised equations of a device in two dimensions at one temperature.
//!
//! The mesh is a list of nodes and of edges between neighbours. Currents and charges are per cm
//! of the width of the device.

use crate::description::Effects;
use crate::local::{
    Block, Currents, ELECTRONS, HOLES, MICROMETRE, Materials, Medium, Node, POTENTIAL, Point, Way,
};
use crate::plane::avalanche::{self, Pairs, Square};
use crate::plane::layers::{self, Across, Fields, Reached};
use crate::plane::section::Section;
use crate::plane::wells::Well;

/// The most contacts of a device.
pub(crate) const MOST_CONTACTS: usize = 4;
/// A number for each contact, in the order of the terminals. Missing ones are zero.
pub(crate) type Contacts = [f64; MOST_CONTACTS];

/// One of the two materials beside an edge.
#[derive(Clone, Copy, Debug)]
struct Lane {
    medium: usize,
    /// Across the edge, in cm.
    width: f64,
    /// Mobilities without a field in cm2/Vs.
    free: [f64; 2],
    /// If they depend on the field across a layer.
    layer: Option<InLayer>,
}

/// The layer that an edge is in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct InLayer {
    fields: Fields,
    /// Whether the layer reaches so far at this temperature. If not, nothing depends on them.
    is_inside: bool,
    /// The mobilities without a field relative to those at a surface.
    scales: [f64; 2],
    /// Its place in [`Equations::in_layers`].
    number: usize,
}

/// The equations at the two ends of an edge in a layer by the four potentials that each of its
/// two fields depends on.
type ByField = [[[Point; 2]; 4]; 2];

/// The connection of two neighbours.
#[derive(Clone, Debug)]
pub(crate) struct Edge {
    pub(crate) ends: [usize; 2],
    way: Way,
    /// In F/cm.
    capacitance: f64,
    /// The semiconductors beside it.
    lanes: [Option<Lane>; 2],
}

/// Which part of [`Equations`] a derivative is in.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// Of the equations of a node by its own unknowns.
    Own(usize),
    /// Of the equations at one end of an edge by the unknowns at the other.
    Across(usize, usize),
    /// Of the equations at an end of an edge in a layer, which has a number, by one of the
    /// potentials that its fields depend on: number, field, potential and end.
    Layer(usize, usize, usize, usize),
    /// Of the pairs that a cell makes by the unknowns of one of its corners.
    Pairs(usize, usize),
    /// Of the same by one of the potentials that the mobility there depends on: cell, field and
    /// potential.
    PairsByField(usize, usize, usize),
}

/// A derivative that may differ from zero, of an equation of an inner node.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    place: Place,
    /// The node and which of its equations.
    pub(crate) equation: (usize, usize),
    /// The node and which of its unknowns.
    pub(crate) unknown: (usize, usize),
}

/// The equations of all nodes without the rate of change of their charges. Those of the contacts
/// have no meaning.
#[derive(Clone, Debug)]
pub(crate) struct Equations {
    /// In volts, A/cm and A/cm.
    pub(crate) values: Vec<Point>,
    own: Vec<Block>,
    across: Vec<[Block; 2]>,
    in_layers: Vec<ByField>,
    /// By cell.
    pairs: Vec<Pairs>,
}

/// A device at one temperature.
#[derive(Clone, Debug)]
pub(crate) struct Network {
    pub(crate) nodes: Vec<Node>,
    pub(crate) edges: Vec<Edge>,
    /// How many edges are in layers. One between two cells counts for each.
    layers: usize,
    /// The cells where an avalanche may start: none unless the model asks for it.
    squares: Vec<Square>,
    mediums: Vec<Medium>,
    /// Those at a node and along an edge, which the avalanche is none of.
    effects: Effects,
    pub(crate) thermal_voltage: f64,
    /// The sum of the capacitances around each node, in F/cm.
    stiffness: Vec<f64>,
    /// Fixed charge at the interfaces, in C/cm.
    sheets: Vec<f64>,
    /// The contact that a node belongs to.
    pub(crate) contact_of: Vec<Option<usize>>,
    pub(crate) contacts: usize,
}

/// What flows through one edge from its first to its second end.
#[derive(Clone, Debug, Default)]
pub(crate) struct Total {
    /// In A/cm.
    pub(crate) current: f64,
    pub(crate) current_by: [Point; 2],
    /// Charge in C/cm whose rate of change is the displacement current, and its derivative by
    /// the potential of the first end; that by the second is the opposite.
    pub(crate) charge: f64,
    pub(crate) charge_slope: f64,
    /// In layers, the fields that the current depends on, with its derivatives.
    pub(crate) by_fields: Vec<(Across, f64)>,
}

/// What flows through a lane of an edge, per cm2.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Flow {
    pub(crate) currents: Currents,
    /// The length of the edge in cm.
    pub(crate) length: f64,
    /// In a layer, the derivatives by the two fields across it.
    pub(crate) by_field: [Currents; 2],
}

/// Which end of an edge is in a well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    First,
    Second,
}

/// The nodes and edges of a well.
#[derive(Clone, Debug)]
pub(crate) struct WellEdges {
    carrier: usize,
    pub(crate) nodes: Vec<usize>,
    /// The ways out.
    edges: Vec<(usize, Side)>,
    /// The cells whose pairs the well gets, and how many corners of each are inside.
    squares: Vec<(usize, f64)>,
}

impl WellEdges {
    pub(crate) fn new(network: &Network, well: &Well) -> Self {
        let mut is_inside = vec![false; network.len()];
        well.nodes.iter().for_each(|node| is_inside[*node] = true);
        let side = |(index, edge): (usize, &Edge)| {
            let side = match edge.ends.map(|end| is_inside[end]) {
                [true, false] => Side::First,
                [false, true] => Side::Second,
                _ => return None,
            };
            edge.conducts().then_some((index, side))
        };
        let edges = network.edges.iter().enumerate().filter_map(side).collect();
        let squares = network.squares.iter().enumerate().filter_map(|(index, square)| {
            let inside = square.corners.iter().filter(|node| is_inside[**node]).count();
            (inside > 0).then_some((index, inside as f64))
        });
        let squares = squares.collect();
        Self { carrier: well.carrier, nodes: well.nodes.clone(), edges, squares }
    }
}

impl Network {
    pub(crate) fn new(section: &Section, kelvin: f64, nominal: f64) -> Self {
        let effects = section.common.effects;
        let places: Vec<usize> =
            (0..section.of_nodes.len()).filter(|at| section.of_nodes[*at].is_some()).collect();
        let first = places.iter().find(|at| section.conducts(**at));
        let first = first.and_then(|at| section.of_nodes[*at]);
        let materials = Materials::new(&section.mediums, effects, first, kelvin, nominal);
        let sizes = conducting_sizes(section);
        let node = |at: &usize| {
            let medium = section.of_nodes[*at].unwrap_or(0);
            let mut node = materials.node(medium, sizes[*at], section.doping[*at]);
            node.add_traps(section.surfaces[*at].traps);
            node
        };
        let mut nodes: Vec<Node> = places.iter().map(node).collect();
        let mut numbers = vec![usize::MAX; section.of_nodes.len()];
        places.iter().enumerate().for_each(|(number, at)| numbers[*at] = number);
        let mut contact_of = vec![None; nodes.len()];
        for (index, contact) in section.contacts.iter().enumerate() {
            for number in contact.nodes.iter().map(|at| numbers[*at]) {
                contact_of[number] = Some(index);
                if nodes[number].is_insulator {
                    nodes[number].shift += contact.work_function - crate::local::WORK_FUNCTION;
                }
            }
        }
        let mut layers = layers::find(section, kelvin);
        let of_layers = layers.iter_mut().flatten();
        let of_layers =
            of_layers.flat_map(|layer| &mut layer.fields).flat_map(|field| &mut field.nodes);
        of_layers.for_each(|node| *node = numbers[*node]);
        let mut edges: Vec<Edge> = section
            .ways()
            .into_iter()
            .filter(|ends| section.beside(*ends).next().is_some())
            .map(|ends| {
                let numbered = ends.map(|at| numbers[at]);
                let nodes = numbered.map(|at| &nodes[at]);
                Edge::new(section, &materials, &layers, ends, numbered, nodes)
            })
            .collect();
        let lanes = edges.iter_mut().flat_map(|edge| edge.lanes.iter_mut().flatten());
        let in_layers = lanes.filter_map(|lane| lane.layer.as_mut()).enumerate();
        let in_layers = in_layers.map(|(number, layer)| layer.number = number).count();
        let has_avalanche = effects.avalanche;
        let squares =
            if has_avalanche { avalanche::squares(section, &numbers, &edges) } else { Vec::new() };
        let mut stiffness = vec![0.0; nodes.len()];
        for edge in &edges {
            edge.ends.iter().for_each(|end| stiffness[*end] += edge.capacitance);
        }
        Self {
            mediums: materials.mediums(),
            effects: Effects { avalanche: false, ..effects },
            squares,
            thermal_voltage: materials.thermal_voltage,
            stiffness,
            sheets: places.iter().map(|at| section.surfaces[*at].charge).collect(),
            contact_of,
            contacts: section.contacts.len(),
            nodes,
            edges,
            layers: in_layers,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// How many unknowns a node has.
    pub(crate) fn unknowns(&self, node: usize) -> usize {
        match self.contact_of[node] {
            Some(_) => 0,
            None if self.nodes[node].is_insulator => 1,
            None => 3,
        }
    }

    pub(crate) fn at_equilibrium(&self, node: usize, potential: f64) -> Point {
        self.nodes[node].at_equilibrium(potential, self.thermal_voltage)
    }

    pub(crate) fn neutral(&self, node: usize) -> Point {
        self.nodes[node].neutral(self.thermal_voltage)
    }

    /// The derivatives that may differ from zero.
    pub(crate) fn entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut add = |place: Place, [row, column]: [usize; 2]| {
            let is_own = row == column;
            // The carriers at a contact are constant.
            let columns = if self.contact_of[column].is_some() { 1 } else { self.unknowns(column) };
            for equation in 0..self.unknowns(row) {
                for unknown in 0..columns {
                    let is_used = match (equation, unknown) {
                        (_, POTENTIAL) => true,
                        (POTENTIAL, _) => is_own,
                        _ => is_own || equation == unknown,
                    };
                    if is_used {
                        entries.push(Entry {
                            place,
                            equation: (row, equation),
                            unknown: (column, unknown),
                        });
                    }
                }
            }
        };
        for node in 0..self.len() {
            add(Place::Own(node), [node, node]);
        }
        for (index, edge) in self.edges.iter().enumerate() {
            let [a, b] = edge.ends;
            add(Place::Across(index, 0), [a, b]);
            add(Place::Across(index, 1), [b, a]);
        }
        self.add_layers(&mut entries);
        self.add_squares(&mut entries);
        entries
    }

    /// Adds the derivatives of the pairs, which every corner of a cell gets.
    fn add_squares(&self, entries: &mut Vec<Entry>) {
        for (index, square) in self.squares.iter().enumerate() {
            let mut add = |place: Place, unknown: (usize, usize)| {
                for node in square.corners {
                    let rows = (1..self.unknowns(node)).map(|equation| (node, equation));
                    entries.extend(rows.map(|equation| Entry { place, equation, unknown }));
                }
            };
            for (corner, node) in square.corners.into_iter().enumerate() {
                // The carriers at a contact are constant.
                let count = self.unknowns(node).max(1);
                (0..count).for_each(|unknown| add(Place::Pairs(index, corner), (node, unknown)));
            }
            for (field, across) in square.layer.iter().flatten().enumerate() {
                for (at, node) in across.nodes.into_iter().enumerate() {
                    add(Place::PairsByField(index, field, at), (node, POTENTIAL));
                }
            }
        }
    }

    /// Adds the derivatives by the fields across layers.
    fn add_layers(&self, entries: &mut Vec<Entry>) {
        for edge in &self.edges {
            for layer in edge.lanes.iter().flatten().filter_map(|lane| lane.layer) {
                let nodes = layer.fields.map(|field| field.nodes).concat();
                for (at, node) in nodes.into_iter().enumerate() {
                    for (side, end) in edge.ends.into_iter().enumerate() {
                        let place = Place::Layer(layer.number, at / 4, at % 4, side);
                        let unknown = (node, POTENTIAL);
                        let rows = (1..self.unknowns(end)).map(|equation| (end, equation));
                        entries.extend(rows.map(|equation| Entry { place, equation, unknown }));
                    }
                }
            }
        }
    }

    /// What flows through a lane that an edge has.
    pub(crate) fn flow(&self, edge: usize, lane: usize, points: &[Point]) -> Flow {
        let edge = &self.edges[edge];
        let length = edge.way.length;
        match &edge.lanes[lane] {
            Some(lane) => self.through_lane(edge, lane, points),
            None => Flow { currents: Currents::default(), length, by_field: Default::default() },
        }
    }

    fn through_lane(&self, edge: &Edge, lane: &Lane, points: &[Point]) -> Flow {
        let ends = edge.ends.map(|end| &points[end]);
        let medium = &self.mediums[lane.medium];
        let length = edge.way.length;
        let currents =
            |free| medium.currents(&edge.way, free, ends, self.effects, self.thermal_voltage);
        let Some(layer) = lane.layer.filter(|layer| layer.is_inside) else {
            return Flow { currents: currents(lane.free), length, by_field: Default::default() };
        };
        let fields = layer.fields.map(|field| field.of(points));
        let mobilities = [0, 1].map(|carrier| {
            let (value, slopes) = medium.at_surface[carrier].at(fields.map(f64::abs));
            let scale = layer.scales[carrier];
            (scale * value, slopes.map(|slope| scale * slope))
        });
        let currents = currents(mobilities.map(|(value, _)| value));
        let by_field = [0, 1].map(|which| {
            let slope = |(_, slopes): (f64, [f64; 2])| slopes[which] * fields[which].signum();
            currents.by(mobilities.map(slope))
        });
        Flow { currents, length, by_field }
    }

    /// Hands the currents through every lane of an edge, per cm2, with its width to `each`. If the
    /// lane is in a layer, their derivatives by the two fields across it come, too.
    fn through(
        &self,
        edge: &Edge,
        points: &[Point],
        mut each: impl FnMut(&Currents, f64, Option<(InLayer, [Currents; 2])>),
    ) {
        for lane in edge.lanes.iter().flatten() {
            let Flow { currents, by_field, .. } = self.through_lane(edge, lane, points);
            each(&currents, lane.width, lane.layer.map(|layer| (layer, by_field)));
        }
    }

    /// The potential equation of every node in volts, with its derivative by a positive carrier.
    pub(crate) fn poisson(&self, points: &[Point]) -> (Vec<f64>, Vec<f64>) {
        let mut values = vec![0.0; self.len()];
        for edge in &self.edges {
            let [a, b] = edge.ends;
            let charge = edge.capacitance * (points[a][POTENTIAL] - points[b][POTENTIAL]);
            values[a] += charge;
            values[b] -= charge;
        }
        let mut by_charge = Vec::with_capacity(self.len());
        for (at, value) in values.iter_mut().enumerate() {
            let (node, stiffness) = (&self.nodes[at], self.stiffness[at]);
            let weight = node.unit_charge() / stiffness;
            let [_, electrons, holes] = points[at];
            let sheet = self.sheets[at] / stiffness;
            *value = *value / stiffness - weight * (holes - electrons + node.net) - sheet;
            by_charge.push(-weight);
        }
        (values, by_charge)
    }

    /// The derivatives of the potential equations at the two ends of an edge by the potential at
    /// the other.
    pub(crate) fn couplings(&self, edge: &Edge) -> [f64; 2] {
        edge.ends.map(|end| -edge.capacitance / self.stiffness[end])
    }

    pub(crate) fn equations(&self, points: &[Point]) -> Equations {
        let (potentials, by_charge) = self.poisson(points);
        let mut found = Equations {
            values: potentials.into_iter().map(|value| [value, 0.0, 0.0]).collect(),
            own: vec![Block::default(); self.len()],
            across: vec![[Block::default(); 2]; self.edges.len()],
            in_layers: vec![ByField::default(); self.layers],
            pairs: self.squares.iter().map(|square| square.pairs(self, points)).collect(),
        };
        for (square, pairs) in self.squares.iter().zip(&found.pairs) {
            for node in square.corners {
                found.values[node][ELECTRONS] -= pairs.value;
                found.values[node][HOLES] -= pairs.value;
            }
        }
        for (at, own) in found.own.iter_mut().enumerate() {
            own[POTENTIAL] = [1.0, -by_charge[at], by_charge[at]];
            let node = &self.nodes[at];
            if node.is_insulator {
                continue;
            }
            let (rate, slopes) = node.recombination(&points[at], self.effects);
            let scale = node.unit_charge();
            for equation in [ELECTRONS, HOLES] {
                found.values[at][equation] += scale * rate;
                own[equation] = [0.0, scale * slopes[0], scale * slopes[1]];
            }
        }
        for (edge, across) in self.edges.iter().zip(&mut found.across) {
            for (block, coupling) in across.iter_mut().zip(self.couplings(edge)) {
                block[POTENTIAL][POTENTIAL] = coupling;
            }
            let [a, b] = edge.ends;
            let [from_a, from_b] = across;
            self.through(edge, points, |currents, width, layer| {
                currents.leave(width, &mut found.values[a], [&mut found.own[a], from_a]);
                currents.enter(width, &mut found.values[b], [from_b, &mut found.own[b]]);
                if let Some((layer, by_field)) = layer {
                    let own = found.in_layers[layer.number].iter_mut();
                    for ((corners, field), currents) in own.zip(layer.fields).zip(by_field) {
                        let slopes = currents.at_ends(width);
                        *corners = field
                            .weights
                            .map(|weight| slopes.map(|end| end.map(|slope| weight * slope)));
                    }
                }
            });
        }
        found
    }

    /// The sum of the equations of a well. Currents between its nodes are left out, since they
    /// cancel. `each` gets the derivatives, by node and unknown, always in the same order.
    pub(crate) fn sum_of_well(
        &self,
        well: &WellEdges,
        points: &[Point],
        mut each: impl FnMut((usize, usize), f64),
    ) -> f64 {
        let equation = well.carrier;
        let mut sum = 0.0;
        for &at in &well.nodes {
            let node = &self.nodes[at];
            let (rate, slopes) = node.recombination(&points[at], self.effects);
            let scale = node.unit_charge();
            sum += scale * rate;
            each((at, ELECTRONS), scale * slopes[0]);
            each((at, HOLES), scale * slopes[1]);
        }
        for &(index, side) in &well.edges {
            let edge = &self.edges[index];
            let (mut value, mut left, mut right) =
                (Point::default(), Block::default(), Block::default());
            self.through(edge, points, |currents, width, layer| {
                let add =
                    |currents: &Currents, value: &mut Point, slopes: [&mut Block; 2]| match side {
                        Side::First => currents.leave(width, value, slopes),
                        Side::Second => currents.enter(width, value, slopes),
                    };
                add(currents, &mut value, [&mut left, &mut right]);
                let Some((layer, by_field)) = layer else { return };
                for (field, currents) in layer.fields.into_iter().zip(by_field) {
                    let mut slope = Point::default();
                    let [mut first, mut second] = [Block::default(); 2];
                    add(&currents, &mut slope, [&mut first, &mut second]);
                    for (node, weight) in field.nodes.into_iter().zip(field.weights) {
                        each((node, POTENTIAL), weight * slope[equation]);
                    }
                }
            });
            sum += value[equation];
            for (end, slopes) in edge.ends.into_iter().zip([left, right]) {
                for (unknown, slope) in slopes[equation].into_iter().enumerate() {
                    each((end, unknown), slope);
                }
            }
        }
        for &(index, corners) in &well.squares {
            let square = &self.squares[index];
            let pairs = square.pairs(self, points);
            sum -= corners * pairs.value;
            for (node, slopes) in square.corners.into_iter().zip(pairs.by) {
                for (unknown, slope) in slopes.into_iter().enumerate() {
                    each((node, unknown), -corners * slope);
                }
            }
            for (field, slope) in square.layer.iter().flatten().zip(pairs.by_fields) {
                for (node, weight) in field.nodes.into_iter().zip(field.weights) {
                    each((node, POTENTIAL), -corners * weight * slope);
                }
            }
        }
        sum
    }

    /// Everything that flows through an edge.
    pub(crate) fn total(&self, edge: usize, points: &[Point]) -> Total {
        let edge = &self.edges[edge];
        let [a, b] = edge.ends;
        let mut total = Total {
            charge: edge.capacitance * (points[a][POTENTIAL] - points[b][POTENTIAL]),
            charge_slope: edge.capacitance,
            ..Total::default()
        };
        self.through(edge, points, |currents, width, layer| {
            for (field, currents) in
                layer.iter().flat_map(|(layer, by)| layer.fields.iter().zip(by))
            {
                let slope: f64 = currents.each.iter().map(|flux| flux.value).sum();
                total.by_fields.push((*field, width * slope));
            }
            for (carrier, flux) in currents.each.iter().enumerate() {
                total.current += width * flux.value;
                total.current_by[0][POTENTIAL] -= width * flux.by_step;
                total.current_by[1][POTENTIAL] += width * flux.by_step;
                total.current_by[0][1 + carrier] += width * flux.by_left;
                total.current_by[1][1 + carrier] += width * flux.by_right;
            }
        });
        total
    }

    /// How well an edge conducts for its carriers at some points.
    pub(crate) fn conductance(&self, edge: &Edge, points: &[Point]) -> f64 {
        let carriers = |end: usize| points[end][ELECTRONS] + points[end][HOLES];
        let width: f64 = edge.lanes.iter().flatten().map(|lane| lane.width).sum();
        width / edge.way.length * (carriers(edge.ends[0]) + carriers(edge.ends[1]))
    }
}

impl Edge {
    fn new(
        section: &Section,
        materials: &Materials<'_>,
        layers: &[Option<Reached>],
        ends: [usize; 2],
        numbered: [usize; 2],
        [left, right]: [&Node; 2],
    ) -> Self {
        let places = ends.map(|end| section.grid.place(end));
        let length = places[1][0] - places[0][0] + places[1][1] - places[0][1];
        let mut lanes = [None; 2];
        let mut capacitance = 0.0;
        for ((at, cell, width), lane) in section.beside(ends).zip(&mut lanes) {
            let material = &section.mediums[cell.medium].material;
            // Both lengths are in um.
            capacitance += material.permittivity * width / length;
            if !material.is_insulator() {
                let bulk = materials.free(cell.medium, section.mean_doping(at));
                let is_inside = layers[at].is_some_and(|layer| layer.is_inside);
                let is_bulk = !is_inside || materials.effects.mobility_matched;
                let at_surface = materials.at_surface(cell.medium);
                let free = if is_bulk { bulk } else { at_surface };
                let scales = [0, 1].map(|carrier| free[carrier] / at_surface[carrier]);
                let layer = layers[at].filter(|_| materials.effects.mobility_across_layers);
                let layer = layer.map(|Reached { fields, is_inside, .. }| InLayer {
                    fields,
                    is_inside,
                    scales,
                    number: 0,
                });
                let width = width * MICROMETRE;
                *lane = Some(Lane { medium: cell.medium, width, free, layer });
            }
        }
        // If both are alike there is one lane, which saves half of the work.
        if let [Some(a), Some(b)] = &mut lanes
            && a.medium == b.medium
            && a.free == b.free
            && a.layer.is_none()
            && b.layer.is_none()
        {
            a.width += b.width;
            lanes[1] = None;
        }
        let way = materials.way(left, right, length * MICROMETRE);
        Self { ends: numbered, way, capacitance, lanes }
    }

    /// The lane that a cell beside it has: the first or the second, if there are still two.
    pub(crate) fn lane(&self, cell: usize) -> usize {
        if self.lanes[cell].is_some() { cell } else { 0 }
    }

    /// The fields that the mobility in a lane depends on.
    pub(crate) fn fields(&self, lane: usize) -> Option<Fields> {
        Some(self.lanes[lane]?.layer?.fields)
    }

    /// The fields that [`Total::by_fields`] of it are about, in the same order.
    pub(crate) fn all_fields(&self) -> impl Iterator<Item = Across> {
        self.lanes.iter().flatten().filter_map(|lane| lane.layer).flat_map(|layer| layer.fields)
    }

    /// Whether carriers can move along it.
    pub(crate) fn conducts(&self) -> bool {
        self.lanes.iter().any(Option::is_some)
    }
}

/// The part of the box of each node where there are carriers, in cm2.
fn conducting_sizes(section: &Section) -> Vec<f64> {
    let mut sizes = vec![0.0; section.of_nodes.len()];
    for cell in (0..section.cells.len()).filter(|cell| section.has_carriers(*cell)) {
        let corners = section.grid.corners(cell);
        let [low, high] = [corners[0], corners[3]].map(|node| section.grid.place(node));
        let half = |axis: usize| (high[axis] - low[axis]) * MICROMETRE / 2.0;
        corners.iter().for_each(|node| sizes[*node] += half(0) * half(1));
    }
    sizes
}

impl Equations {
    /// `network` is the one that they belong to.
    pub(crate) fn slope(&self, network: &Network, entry: &Entry) -> f64 {
        let block = match entry.place {
            Place::Own(node) => &self.own[node],
            Place::Across(edge, side) => &self.across[edge][side],
            Place::Layer(number, field, corner, side) => {
                return self.in_layers[number][field][corner][side][entry.equation.1];
            }
            Place::Pairs(cell, corner) => return -self.pairs[cell].by[corner][entry.unknown.1],
            Place::PairsByField(cell, field, at) => {
                let weight = network.squares[cell].layer.map_or(0.0, |own| own[field].weights[at]);
                return -weight * self.pairs[cell].by_fields[field];
            }
        };
        block[entry.equation.1][entry.unknown.1]
    }
}
