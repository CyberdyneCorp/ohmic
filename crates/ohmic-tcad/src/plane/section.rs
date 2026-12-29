//! A device in two dimensions as its cards describe it.

use crate::Problem;
use crate::card::Card;
use crate::description::{Common, Effects, Sorted, read_common};
use crate::doping::Profile;
use crate::local::{Doping, WORK_FUNCTION};
use crate::plane::grid::{Grid, Lines};
use crate::plane::layers::{self, Layer};
use crate::regions::{Medium, read_mediums};

/// Centimetres in a metre.
const PER_METRE: f64 = 100.0;

/// What a rectangle between four nodes consists of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    /// Its place among the materials.
    pub(crate) medium: usize,
    /// The number of its domain, and which card said so.
    pub(crate) domain: u32,
    card: usize,
}

/// Nodes that a wire connects.
#[derive(Clone, Debug, Default)]
pub(crate) struct Contact {
    pub(crate) nodes: Vec<usize>,
    /// The potential of its metal below that of the vacuum, in volts, where it lies on an
    /// insulator.
    pub(crate) work_function: f64,
    /// Whether a card says so.
    is_known: bool,
}

/// What lies between two domains: a fixed charge and traps.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Interface {
    /// The domain that the card is about, and the other one, if it is not any other.
    domain: f64,
    neighbor: Option<f64>,
    lines: Lines,
    /// In C/cm2.
    charge: f64,
    /// Velocities in cm/s at which electrons and holes recombine there.
    velocities: [f64; 2],
}

/// What the interfaces add to a node.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Surface {
    /// Fixed charge in C per cm of the width of the device.
    pub(crate) charge: f64,
    /// Length times recombination velocity, in cm2/s, for electrons and holes.
    pub(crate) traps: [f64; 2],
}

/// A device in two dimensions.
#[derive(Clone, Debug)]
pub(crate) struct Section {
    pub(crate) grid: Grid,
    pub(crate) mediums: Vec<Medium>,
    /// The cells, along x first. Some may be empty.
    pub(crate) cells: Vec<Option<Cell>>,
    /// The material of each node, if any. One between two materials belongs to a semiconductor.
    pub(crate) of_nodes: Vec<Option<usize>>,
    pub(crate) doping: Vec<Doping>,
    pub(crate) surfaces: Vec<Surface>,
    /// Where carriers have the mobility of a surface.
    pub(crate) layers: Vec<Layer>,
    pub(crate) contacts: Vec<Contact>,
    pub(crate) common: Common,
    /// The width of a device of size 1, in cm.
    pub(crate) width: f64,
}

fn whole(message: String) -> Problem {
    Problem { card: None, message }
}

impl Section {
    /// Reads cards for a device with so many contacts. Returns also what has no effect.
    pub(crate) fn read<'a>(
        contacts: usize,
        texts: impl Iterator<Item = &'a str>,
    ) -> Result<(Self, Vec<Problem>), Problem> {
        let mut cards = Sorted::new(texts)?;
        let width = read_width(&mut cards)?;
        let common = read_common(&mut cards)?;
        let grid = Grid::read(&mut cards)?;
        let (mediums, cells) = read_cells(&mut cards, &grid, common.effects.mobility_at_surfaces)?;
        let owners = find_owners(&grid, &mediums, &cells);
        let of_nodes: Vec<Option<usize>> =
            owners.iter().map(|owner| owner.map(|cell| cell.medium)).collect();
        let doping = read_doping(&mut cards, &grid, &mediums, &owners)?;
        let (surfaces, layers) = read_surfaces(&mut cards, &grid, &cells, common.effects)?;
        let contacts = read_contacts(&mut cards, &grid, &of_nodes, contacts)?;
        let mut remarks = cards.finish()?;
        let section = Self {
            grid,
            mediums,
            cells,
            of_nodes,
            doping,
            surfaces,
            layers,
            contacts,
            common,
            width,
        };
        section.check_contacts()?;
        remarks.extend(section.idle().into_iter().map(whole));
        Ok((section, remarks))
    }

    /// What the cards say about surfaces that are not there.
    fn idle(&self) -> Vec<String> {
        let mut found = Vec::new();
        for (at, contact) in self.contacts.iter().enumerate() {
            if contact.is_known && contact.nodes.iter().all(|node| self.conducts(*node)) {
                found.push(format!(
                    "`workfunction` of the contact {} has no effect, because it touches only a \
                     semiconductor, where every contact is ohmic",
                    at + 1
                ));
            }
        }
        for layer in self.layers.iter().filter(|layer| !layers::has_place(self, layer)) {
            found.push(format!(
                "`layer.width` of an interface of the domain {} has no effect, because no \
                 semiconductor meets an insulator there",
                layer.domain
            ));
        }
        if self.common.effects.mobility_at_surfaces && self.layers.is_empty() {
            found.push("`surfmob` has no effect without an interface with `layer.width`".into());
        }
        found
    }

    /// Whether a node is within or at the edge of a semiconductor.
    pub(crate) fn conducts(&self, node: usize) -> bool {
        self.of_nodes[node].is_some_and(|medium| !self.mediums[medium].material.is_insulator())
    }

    /// The cells on both sides of a way between neighbours, with half the length of each across
    /// it in um.
    pub(crate) fn beside(&self, ends: [usize; 2]) -> impl Iterator<Item = (usize, Cell, f64)> {
        beside(&self.grid, &self.cells, ends)
    }

    /// Whether a cell is in a semiconductor.
    pub(crate) fn has_carriers(&self, cell: usize) -> bool {
        self.cells[cell].is_some_and(|cell| !self.mediums[cell.medium].material.is_insulator())
    }

    /// In F/cm. A void has none.
    pub(crate) fn permittivity(&self, cell: usize) -> f64 {
        self.cells[cell].map_or(0.0, |cell| self.mediums[cell.medium].material.permittivity)
    }

    /// The mean doping of a cell, whatever its sign.
    pub(crate) fn mean_doping(&self, cell: usize) -> f64 {
        self.grid.corners(cell).iter().map(|node| self.doping[*node].total).sum::<f64>() / 4.0
    }

    /// The pairs of neighbours, first those along x.
    pub(crate) fn ways(&self) -> Vec<[usize; 2]> {
        ways(&self.grid)
    }

    /// Checks that carriers can reach every semiconductor from a contact, and that each
    /// insulator touches one or a semiconductor.
    fn check_contacts(&self) -> Result<(), Problem> {
        for only_conducting in [true, false] {
            let mut is_reached = vec![false; self.grid.count()];
            for contact in &self.contacts {
                contact.nodes.iter().for_each(|node| is_reached[*node] = true);
            }
            let is_way = |ends: &[usize; 2]| {
                self.beside(*ends).any(|(_, cell, _)| {
                    !(only_conducting && self.mediums[cell.medium].material.is_insulator())
                })
            };
            let ways: Vec<[usize; 2]> = self.ways().into_iter().filter(is_way).collect();
            spread(&ways, &mut is_reached);
            let is_missed = |node: &usize| {
                let counts = if only_conducting {
                    self.conducts(*node)
                } else {
                    self.of_nodes[*node].is_some()
                };
                counts && !is_reached[*node]
            };
            if let Some(node) = (0..self.grid.count()).find(is_missed) {
                let [x, y] = self.grid.place(node);
                let what = if only_conducting { "semiconductor" } else { "insulator" };
                return Err(whole(format!(
                    "the {what} at x = {x}, y = {y} um is not connected with any electrode, which \
                     is not supported"
                )));
            }
        }
        Ok(())
    }
}

/// Marks everything that ways connect with what is marked.
fn spread(ways: &[[usize; 2]], is_reached: &mut [bool]) {
    loop {
        let mut has_grown = false;
        // To and fro, so that few rounds are enough.
        for [a, b] in ways.iter().chain(ways.iter().rev()) {
            if is_reached[*a] != is_reached[*b] {
                (is_reached[*a], is_reached[*b], has_grown) = (true, true, true);
            }
        }
        if !has_grown {
            return;
        }
    }
}

fn ways(grid: &Grid) -> Vec<[usize; 2]> {
    let [width, height] = grid.size();
    let along_x =
        (0..height).flat_map(|y| (1..width).map(move |x| [grid.node(x - 1, y), grid.node(x, y)]));
    let along_y =
        (1..height).flat_map(|y| (0..width).map(move |x| [grid.node(x, y - 1), grid.node(x, y)]));
    along_x.chain(along_y).collect()
}

fn beside(
    grid: &Grid,
    cells: &[Option<Cell>],
    ends: [usize; 2],
) -> impl Iterator<Item = (usize, Cell, f64)> {
    let across = usize::from(ends[1] == ends[0] + 1);
    grid.around(ends).into_iter().flatten().filter_map(move |cell| {
        let line = grid.line(cell, across);
        let half = (grid.lines[across][line + 1] - grid.lines[across][line]) / 2.0;
        cells[cell].map(|own| (cell, own, half))
    })
}

/// The width of a device from the `options` cards, in cm.
fn read_width(cards: &mut Sorted) -> Result<f64, Problem> {
    let (mut width, mut area, mut length) = (None, None, None);
    cards.peek("options", |card| {
        width = card.positive("defw")?.or(width);
        area = card.positive("defa")?.or(area);
        length = card.positive("defl")?.or(length);
        Ok(())
    })?;
    if width.is_some() && area.or(length).is_some() {
        cards.remark("`defa` and `defl` have no effect beside `defw`".to_owned());
    } else if length.is_some() && area.is_none() {
        cards.remark("`defl` has no effect without `defa`".to_owned());
    }
    // As in ngspice, a length alone has no effect.
    let of_area = area.map(|area| area / length.unwrap_or(1.0));
    Ok(width.or(of_area).unwrap_or(1.0) * PER_METRE)
}

type Filled = (Vec<Medium>, Vec<Option<Cell>>);

/// Fills the cells with the materials of the domains. The last card counts.
fn read_cells(cards: &mut Sorted, grid: &Grid, has_surfaces: bool) -> Result<Filled, Problem> {
    let mut domains: Vec<(u32, u32, Lines)> = Vec::new();
    cards.each("domain", |card| {
        let material = card.count("material")?.ok_or("a domain needs a `material`")?;
        let number = card.count("number")?.unwrap_or(domains.len() as u32 + 1);
        domains.push((number, material, grid.read_box(card)?));
        Ok(Vec::new())
    })?;
    if domains.is_empty() {
        return Err(whole("a description needs a `domain` card".to_owned()));
    }
    let mediums = read_mediums(cards, has_surfaces)?;
    let [width, height] = grid.size();
    let mut cells = vec![None; (width - 1) * (height - 1)];
    for (card, (domain, material, lines)) in domains.into_iter().enumerate() {
        let medium = mediums.iter().position(|(number, _)| *number == material);
        let medium =
            medium.ok_or_else(|| whole(format!("no `material` card has the number {material}")))?;
        for (at, cell) in cells.iter_mut().enumerate() {
            if lines.has_cell(at % (width - 1), at / (width - 1)) {
                *cell = Some(Cell { medium, domain, card });
            }
        }
        if lines.0.iter().any(|[low, high]| low == high) {
            cards.remark(format!("the domain {domain} covers no part of the mesh"));
        }
    }
    Ok((mediums.into_iter().map(|(_, medium)| medium).collect(), cells))
}

/// The cell that each node belongs to: of those around it the one of the last domain, but of
/// semiconductors first.
fn find_owners(grid: &Grid, mediums: &[Medium], cells: &[Option<Cell>]) -> Vec<Option<Cell>> {
    let mut owners: Vec<Option<Cell>> = vec![None; grid.count()];
    let rank = |cell: &Cell| (!mediums[cell.medium].material.is_insulator(), cell.card);
    for (at, cell) in cells.iter().enumerate() {
        let Some(cell) = cell else { continue };
        for node in grid.corners(at) {
            if owners[node].is_none_or(|owner| rank(&owner) < rank(cell)) {
                owners[node] = Some(*cell);
            }
        }
    }
    owners
}

/// The doping at each node.
fn read_doping(
    cards: &mut Sorted,
    grid: &Grid,
    mediums: &[Medium],
    owners: &[Option<Cell>],
) -> Result<Vec<Doping>, Problem> {
    let ends = grid.ends();
    let known: Vec<u32> = owners.iter().flatten().map(|cell| cell.domain).collect();
    let mut doping = vec![Doping { net: 0.0, total: 0.0 }; grid.count()];
    cards.each("doping", |card| {
        let (profile, idle) = Profile::read_plane(card)?;
        let wanted = profile.domains.as_deref();
        let is_known = |wanted: &&f64| known.iter().any(|known| f64::from(*known) == **wanted);
        if let Some(missing) = wanted.unwrap_or_default().iter().find(|wanted| !is_known(wanted)) {
            return Err(format!("no `domain` in the mesh has the number {missing}"));
        }
        for (node, owner) in owners.iter().enumerate() {
            let Some(cell) = owner else { continue };
            let is_meant = wanted.is_none_or(|wanted| wanted.contains(&f64::from(cell.domain)));
            if is_meant && !mediums[cell.medium].material.is_insulator() {
                let concentration = profile.at_point(grid.place(node), ends);
                doping[node].net += concentration;
                doping[node].total += concentration.abs();
            }
        }
        Ok(idle)
    })?;
    Ok(doping)
}

fn read_interface(card: &mut Card, grid: &Grid) -> Result<Interface, String> {
    let domain = card.count("domain")?.ok_or("an interface needs its `domain`")?;
    let velocity = |card: &mut Card, name| match card.number(name) {
        Some(value) if value < 0.0 => Err(format!("`{name}` = {value} must not be below zero")),
        value => Ok(value.unwrap_or(0.0)),
    };
    Ok(Interface {
        domain: f64::from(domain),
        neighbor: card.count("neighbor")?.map(f64::from),
        lines: grid.read_box(card)?,
        charge: card.number("qf").unwrap_or(0.0),
        velocities: [velocity(card, "sn")?, velocity(card, "sp")?],
    })
}

/// What the interfaces add to each node.
fn read_surfaces(
    cards: &mut Sorted,
    grid: &Grid,
    cells: &[Option<Cell>],
    effects: Effects,
) -> Result<(Vec<Surface>, Vec<Layer>), Problem> {
    let (mut interfaces, mut layers) = (Vec::new(), Vec::new());
    cards.each("boundary", |card| {
        let mut interface = read_interface(card, grid)?;
        let mut idle = Vec::new();
        // They shorten the lifetimes, which only `srh` uses. So it is in ngspice.
        if !effects.traps && interface.velocities != [0.0; 2] {
            idle.extend(card.without_effect(&["sn", "sp"]));
            interface.velocities = [0.0; 2];
        }
        interfaces.push(interface);
        if !effects.mobility_at_surfaces {
            idle.extend(card.without_effect(&["layer.width"]));
        } else if let Some(depth) = card.number("layer.width") {
            let Interface { domain, neighbor, lines, .. } = interface;
            layers.push(Layer { domain, neighbor, lines, depth });
        }
        Ok(idle)
    })?;
    let mut surfaces = vec![Surface::default(); grid.count()];
    let mut is_found = vec![false; interfaces.len()];
    for ends in ways(grid) {
        let across = usize::from(ends[1] == ends[0] + 1);
        let place = |node: usize| grid.place(node)[1 - across];
        let half = (place(ends[1]) - place(ends[0])) / 2.0 * crate::local::MICROMETRE;
        let sides: Vec<f64> =
            beside(grid, cells, ends).map(|(_, cell, _)| f64::from(cell.domain)).collect();
        for (interface, is_found) in interfaces.iter().zip(&mut is_found) {
            let Interface { domain, neighbor, lines, charge, velocities } = *interface;
            let is_other = |side: &f64| match neighbor {
                Some(neighbor) => *side == neighbor && neighbor != domain,
                None => *side != domain,
            };
            let has_other = sides.iter().any(is_other) || (neighbor.is_none() && sides.len() == 1);
            let is_inside = ends.iter().all(|node| lines.has_node(grid, *node));
            if !is_inside || !sides.contains(&domain) || !has_other {
                continue;
            }
            *is_found = true;
            for node in ends {
                surfaces[node].charge += charge * half;
                for (traps, velocity) in surfaces[node].traps.iter_mut().zip(velocities) {
                    *traps += velocity * half;
                }
            }
        }
    }
    for (Interface { domain, neighbor, charge, velocities, .. }, _) in
        interfaces.iter().zip(is_found).filter(|(_, is_found)| !is_found)
    {
        if *charge != 0.0 || *velocities != [0.0; 2] {
            let other = neighbor.map_or("any other".to_owned(), |other| other.to_string());
            cards.remark(format!(
                "an interface between the domains {domain} and {other} has no effect, because \
                 they do not meet in its box"
            ));
        }
    }
    Ok((surfaces, layers))
}

/// The `count` contacts and their nodes.
fn read_contacts(
    cards: &mut Sorted,
    grid: &Grid,
    of_nodes: &[Option<usize>],
    count: usize,
) -> Result<Vec<Contact>, Problem> {
    let mut contacts =
        vec![Contact { nodes: Vec::new(), work_function: WORK_FUNCTION, is_known: false }; count];
    let place = |number: u32| {
        (number as usize)
            .checked_sub(1)
            .filter(|place| *place < count)
            .ok_or_else(|| format!("there is no electrode {number}, since this device has {count}"))
    };
    let mut last = 0;
    cards.each("electrode", |card| {
        last = card.count("number")?.unwrap_or(last + 1);
        let place = place(last)?;
        let nodes: Vec<usize> =
            grid.read_box(card)?.nodes(grid).filter(|node| of_nodes[*node].is_some()).collect();
        if nodes.is_empty() {
            return Err(format!("the electrode {last} touches no material"));
        }
        let is_taken = |node: &usize| {
            contacts
                .iter()
                .position(|contact| contact.nodes.contains(node))
                .filter(|at| *at != place)
        };
        if let Some(other) = nodes.iter().find_map(is_taken) {
            return Err(format!("the electrodes {last} and {} share a node", other + 1));
        }
        let own = &mut contacts[place].nodes;
        own.extend(nodes);
        own.sort_unstable();
        own.dedup();
        Ok(Vec::new())
    })?;
    if let Some(missing) = contacts.iter().position(|contact| contact.nodes.is_empty()) {
        return Err(whole(format!("the electrode {} of {count} is missing", missing + 1)));
    }
    cards.each("contact", |card| {
        let number = card.count("number")?.ok_or("a contact needs its `number`")?;
        let contact = &mut contacts[place(number)?];
        if let Some(work_function) = card.number("workfunction") {
            (contact.work_function, contact.is_known) = (work_function, true);
        }
        Ok(Vec::new())
    })?;
    Ok(contacts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_is_that_of_the_card_or_the_area_over_the_length() {
        for (options, expected) in [
            ("defw=3e-6", 3e-4),
            ("defa=2e-12 defl=1e-6", 2e-4),
            ("defa=1 defl=2", 50.0),
            ("defa=2", 200.0),
            ("tnom=27", 100.0),
        ] {
            let card = format!("options {options}");
            let mut cards = Sorted::new([card.as_str()].into_iter()).unwrap();
            let width = read_width(&mut cards).unwrap();
            assert!((width / expected - 1.0).abs() < 1e-12, "{options}: {width}");
        }
    }
}
