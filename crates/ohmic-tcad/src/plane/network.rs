//! The discretised equations of a device in two dimensions at one temperature.
//!
//! The mesh is a list of nodes and of edges between neighbours. Currents and charges are per cm
//! of the width of the device.

use crate::description::Effects;
use crate::local::{
    Block, Currents, ELECTRONS, HOLES, MICROMETRE, Materials, Medium, Node, POTENTIAL, Point, Way,
};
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
}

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
}

/// A device at one temperature.
#[derive(Clone, Debug)]
pub(crate) struct Network {
    pub(crate) nodes: Vec<Node>,
    pub(crate) edges: Vec<Edge>,
    mediums: Vec<Medium>,
    effects: Effects,
    pub(crate) thermal_voltage: f64,
    /// The sum of the capacitances around each node, in F/cm.
    stiffness: Vec<f64>,
    /// Fixed charge at the interfaces, in C/cm.
    sheets: Vec<f64>,
    /// The contact that a node belongs to.
    pub(crate) contact_of: Vec<Option<usize>>,
    /// Where the nodes are in the mesh of the cards.
    pub(crate) places: Vec<usize>,
    pub(crate) contacts: usize,
}

/// What flows through one edge from its first to its second end.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Total {
    /// In A/cm.
    pub(crate) current: f64,
    pub(crate) current_by: [Point; 2],
    /// Charge in C/cm whose rate of change is the displacement current, and its derivative by
    /// the potential of the first end; that by the second is the opposite.
    pub(crate) charge: f64,
    pub(crate) charge_slope: f64,
}

/// Which ends of an edge are in a well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    First,
    Second,
    Both,
}

/// The nodes and edges of a well.
#[derive(Clone, Debug)]
pub(crate) struct WellEdges {
    carrier: usize,
    pub(crate) nodes: Vec<usize>,
    edges: Vec<(usize, Side)>,
}

impl WellEdges {
    pub(crate) fn new(network: &Network, well: &Well) -> Self {
        let mut is_inside = vec![false; network.len()];
        well.nodes.iter().for_each(|node| is_inside[*node] = true);
        let side = |(index, edge): (usize, &Edge)| {
            let side = match edge.ends.map(|end| is_inside[end]) {
                [true, true] if network.effects.avalanche => Side::Both,
                [true, false] => Side::First,
                [false, true] => Side::Second,
                _ => return None,
            };
            edge.conducts().then_some((index, side))
        };
        let edges = network.edges.iter().enumerate().filter_map(side).collect();
        Self { carrier: well.carrier, nodes: well.nodes.clone(), edges }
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
        let edges: Vec<Edge> = section
            .ways()
            .into_iter()
            .filter(|ends| section.beside(*ends).next().is_some())
            .map(|ends| {
                let numbered = ends.map(|at| numbers[at]);
                Edge::new(section, &materials, ends, numbered, numbered.map(|at| &nodes[at]))
            })
            .collect();
        let mut stiffness = vec![0.0; nodes.len()];
        for edge in &edges {
            edge.ends.iter().for_each(|end| stiffness[*end] += edge.capacitance);
        }
        Self {
            mediums: materials.mediums(),
            effects,
            thermal_voltage: materials.thermal_voltage,
            stiffness,
            sheets: places.iter().map(|at| section.surfaces[*at].charge).collect(),
            contact_of,
            places,
            contacts: section.contacts.len(),
            nodes,
            edges,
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
                    // Only the avalanche joins electrons with the holes of a neighbour.
                    let is_used = match (equation, unknown) {
                        (_, POTENTIAL) => true,
                        (POTENTIAL, _) => is_own,
                        _ => is_own || equation == unknown || self.effects.avalanche,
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
        entries
    }

    /// Hands the currents through every lane of an edge, per cm2, with its width to `each`.
    fn through(&self, edge: &Edge, points: &[Point], mut each: impl FnMut(&Currents, f64)) {
        let ends = edge.ends.map(|end| &points[end]);
        for lane in edge.lanes.iter().flatten() {
            let medium = &self.mediums[lane.medium];
            let currents =
                medium.currents(&edge.way, lane.free, ends, self.effects, self.thermal_voltage);
            each(&currents, lane.width);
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
        };
        for (at, own) in found.own.iter_mut().enumerate() {
            own[POTENTIAL] = [1.0, -by_charge[at], by_charge[at]];
            let node = &self.nodes[at];
            if node.is_insulator {
                continue;
            }
            let (rate, slopes) = node.recombination(&points[at], self.effects);
            let scale = node.unit_charge();
            for equation in [ELECTRONS, HOLES] {
                found.values[at][equation] = scale * rate;
                own[equation] = [0.0, scale * slopes[0], scale * slopes[1]];
            }
        }
        for (edge, across) in self.edges.iter().zip(&mut found.across) {
            for (block, coupling) in across.iter_mut().zip(self.couplings(edge)) {
                block[POTENTIAL][POTENTIAL] = coupling;
            }
            let [a, b] = edge.ends;
            let [from_a, from_b] = across;
            self.through(edge, points, |currents, width| {
                currents.leave(width, &mut found.values[a], [&mut found.own[a], from_a]);
                currents.enter(width, &mut found.values[b], [from_b, &mut found.own[b]]);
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
            self.through(edge, points, |currents, width| {
                let slopes = [&mut left, &mut right];
                match side {
                    Side::First => currents.leave(width, &mut value, slopes),
                    Side::Second => currents.enter(width, &mut value, slopes),
                    // Twice one half of the pairs, without what comes and goes.
                    Side::Both => currents.only_pairs().leave(2.0 * width, &mut value, slopes),
                }
            });
            sum += value[equation];
            for (end, slopes) in edge.ends.into_iter().zip([left, right]) {
                for (unknown, slope) in slopes[equation].into_iter().enumerate() {
                    each((end, unknown), slope);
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
        self.through(edge, points, |currents, width| {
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
        ends: [usize; 2],
        numbered: [usize; 2],
        [left, right]: [&Node; 2],
    ) -> Self {
        let places = ends.map(|end| section.grid.place(end));
        let length = places[1][0] - places[0][0] + places[1][1] - places[0][1];
        let doping = f64::midpoint(section.doping[ends[0]].total, section.doping[ends[1]].total);
        let mut lanes = [None; 2];
        let mut capacitance = 0.0;
        for ((cell, width), lane) in section.beside(ends).zip(&mut lanes) {
            let material = &section.mediums[cell.medium].material;
            // Both lengths are in um.
            capacitance += material.permittivity * width / length;
            if !material.is_insulator() {
                let free = materials.free(cell.medium, doping);
                *lane = Some(Lane { medium: cell.medium, width: width * MICROMETRE, free });
            }
        }
        // Of the same material there is one lane, which saves half of the work.
        if let [Some(a), Some(b)] = &mut lanes
            && a.medium == b.medium
        {
            a.width += b.width;
            lanes[1] = None;
        }
        let way = materials.way(left, right, length * MICROMETRE);
        Self { ends: numbered, way, capacitance, lanes }
    }

    /// Whether carriers can move along it.
    pub(crate) fn conducts(&self) -> bool {
        self.lanes.iter().any(Option::is_some)
    }
}

/// The part of the box of each node where there are carriers, in cm2.
fn conducting_sizes(section: &Section) -> Vec<f64> {
    let [x, y] = &section.grid.lines;
    let mut sizes = vec![0.0; section.of_nodes.len()];
    for (at, cell) in section.cells.iter().enumerate() {
        let is_conducting =
            cell.is_some_and(|cell| !section.mediums[cell.medium].material.is_insulator());
        if !is_conducting {
            continue;
        }
        let (column, row) = (at % (x.len() - 1), at / (x.len() - 1));
        let quarter = (x[column + 1] - x[column]) * MICROMETRE / 2.0
            * ((y[row + 1] - y[row]) * MICROMETRE / 2.0);
        let corner = section.grid.node(column, row);
        for node in [corner, corner + 1, corner + x.len(), corner + x.len() + 1] {
            sizes[node] += quarter;
        }
    }
    sizes
}

impl Equations {
    pub(crate) fn slope(&self, entry: &Entry) -> f64 {
        let block = match entry.place {
            Place::Own(node) => &self.own[node],
            Place::Across(edge, side) => &self.across[edge][side],
        };
        block[entry.equation.1][entry.unknown.1]
    }
}
