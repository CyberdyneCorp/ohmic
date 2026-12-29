//! What a mesh in one dimension consists of, from place to place.

use crate::Problem;
use crate::description::Sorted;
use crate::material::{Material, Substance};
use crate::mobility::Mobility;

/// A material with the mobilities of its carriers.
#[derive(Clone, Debug)]
pub(crate) struct Medium {
    pub(crate) material: Material,
    pub(crate) mobility: Mobility,
}

/// One `domain` card: its number, its material and its ends in um.
#[derive(Clone, Copy, Debug)]
struct Domain {
    number: u32,
    material: u32,
    low: f64,
    high: f64,
}

/// The domains of a mesh and their materials.
#[derive(Clone, Debug)]
pub(crate) struct Regions {
    pub(crate) mediums: Vec<Medium>,
    /// For the space between each node and the next its place in `mediums`.
    pub(crate) of_edges: Vec<usize>,
    /// The same for each node. One between two materials belongs to a semiconductor.
    pub(crate) of_nodes: Vec<usize>,
    /// The number of the domain that each node belongs to.
    numbers: Vec<u32>,
    known: Vec<u32>,
}

fn whole(message: String) -> Problem {
    Problem { card: None, message }
}

fn read_domains(cards: &mut Sorted) -> Result<Vec<Domain>, Problem> {
    let mut domains: Vec<Domain> = Vec::new();
    cards.each("domain", |card| {
        let material = card.count("material")?.ok_or("a domain needs a `material`")?;
        let number = card.count("number")?.unwrap_or(domains.len() as u32 + 1);
        let low = card.number("x.low").unwrap_or(f64::NEG_INFINITY);
        let high = card.number("x.high").unwrap_or(f64::INFINITY);
        if low > high {
            return Err(format!("`x.low` = {low} is above `x.high` = {high}"));
        }
        domains.push(Domain { number, material, low, high });
        Ok(Vec::new())
    })?;
    if domains.is_empty() {
        return Err(whole("a description needs a `domain` card".to_owned()));
    }
    Ok(domains)
}

/// Reads the materials with their numbers.
///
/// Carriers have another mobility at surfaces if `has_surfaces`.
pub(crate) fn read_mediums(
    cards: &mut Sorted,
    has_surfaces: bool,
) -> Result<Vec<(u32, Medium)>, Problem> {
    let mut mediums: Vec<(u32, Medium)> = Vec::new();
    cards.each("material", |card| {
        let number = card.count("number")?.ok_or("a material needs its `number`")?;
        if mediums.iter().any(|(known, _)| *known == number) {
            return Err(format!("two `material` cards have the number {number}"));
        }
        let material = Material::read(card)?;
        let mut idle = card.without_effect(&["arichn", "arichp"]);
        if material.is_insulator() {
            idle.extend(card.without_effect(&["affinity", "eg"]));
        }
        let mobility = Mobility::of(material.substance);
        mediums.push((number, Medium { material, mobility }));
        Ok(idle)
    })?;
    cards.each("mobility", |card| {
        let number = card.count("material")?.ok_or("a mobility needs its `material`")?;
        let medium = mediums.iter_mut().find(|(known, _)| *known == number);
        let (_, medium) =
            medium.ok_or_else(|| format!("no `material` card has the number {number}"))?;
        if medium.material.substance == Substance::Insulator {
            return Err(format!("the material {number} is an insulator without a mobility"));
        }
        if has_surfaces {
            medium.mobility.change_surface(card)?;
        }
        let mut idle = medium.mobility.change(card)?;
        if !has_surfaces {
            idle.extend(card.without_effect(&["mus", "ec.a", "ec.b"]));
        }
        Ok(idle)
    })?;
    Ok(mediums)
}

impl Regions {
    /// Reads the cards about domains and materials for a mesh with these nodes in um.
    pub(crate) fn read(cards: &mut Sorted, nodes: &[f64]) -> Result<Self, Problem> {
        let domains = read_domains(cards)?;
        let mediums = read_mediums(cards, false)?;
        // The last card counts.
        let at = |x: f64| {
            let holds = |domain: &&Domain| (domain.low..=domain.high).contains(&x);
            let domain = domains.iter().rev().find(holds);
            let domain =
                domain.ok_or_else(|| whole(format!("no `domain` covers the mesh at {x} um")))?;
            let medium = mediums.iter().position(|(number, _)| *number == domain.material);
            let medium = medium.ok_or_else(|| {
                whole(format!("no `material` card has the number {}", domain.material))
            })?;
            Ok((medium, domain.number))
        };
        let edges = nodes.windows(2).map(|ends| at(f64::midpoint(ends[0], ends[1])));
        let edges = edges.collect::<Result<Vec<_>, _>>()?;
        let mut of_nodes = Vec::with_capacity(nodes.len());
        let mut numbers = Vec::with_capacity(nodes.len());
        for (index, x) in nodes.iter().enumerate() {
            let own = at(*x)?;
            let beside = [index.checked_sub(1), Some(index)];
            let beside = beside.into_iter().flatten().filter_map(|edge| edges.get(edge).copied());
            let is_beside = |medium: usize| beside.clone().any(|(other, _)| other == medium);
            let mut choices = [own].into_iter().chain(beside.clone());
            let conducts = |(medium, _): &(usize, u32)| {
                !mediums[*medium].1.material.is_insulator() && is_beside(*medium)
            };
            let (medium, number) = choices.find(conducts).unwrap_or(own);
            of_nodes.push(medium);
            numbers.push(number);
        }
        Ok(Self {
            mediums: mediums.into_iter().map(|(_, medium)| medium).collect(),
            of_edges: edges.into_iter().map(|(medium, _)| medium).collect(),
            of_nodes,
            numbers,
            known: domains.iter().map(|domain| domain.number).collect(),
        })
    }

    pub(crate) fn is_insulating(&self, edge: usize) -> bool {
        self.mediums[self.of_edges[edge]].material.is_insulator()
    }

    /// Whether a node is within or at the edge of a semiconductor.
    pub(crate) fn conducts(&self, node: usize) -> bool {
        !self.mediums[self.of_nodes[node]].material.is_insulator()
    }

    /// Whether every node is among the domains with these numbers, which must exist.
    pub(crate) fn are_among(&self, wanted: Option<&[f64]>) -> Result<Vec<bool>, String> {
        let Some(wanted) = wanted else { return Ok(vec![true; self.numbers.len()]) };
        let is_known =
            |wanted: &&f64| !self.known.iter().any(|known| f64::from(*known) == **wanted);
        if let Some(missing) = wanted.iter().find(is_known) {
            return Err(format!("no `domain` card has the number {missing}"));
        }
        Ok(self.numbers.iter().map(|number| wanted.contains(&f64::from(*number))).collect())
    }

    /// Checks that carriers can reach every semiconductor from a contact.
    pub(crate) fn check_contacts(&self) -> Result<(), Problem> {
        let conducting: Vec<bool> =
            (0..self.of_edges.len()).map(|edge| !self.is_insulating(edge)).collect();
        let mut runs = conducting.chunk_by(|a, b| a == b);
        let ends = [runs.next(), runs.next_back()];
        if runs.any(|run| run[0]) && ends[0].is_some() {
            return Err(whole(
                "a semiconductor between two insulators has no contact, which is not supported"
                    .to_owned(),
            ));
        }
        Ok(())
    }
}
