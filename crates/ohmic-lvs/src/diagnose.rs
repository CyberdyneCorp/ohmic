//! Finds out where two circuits differ, once it is known that they do.
//!
//! One wrong wire changes the colour of every corner in the end, so the refinement cannot tell
//! where it is. Here the colours stop after a few rounds: what is far enough from the
//! mistake still looks the same on both sides. From these pairs the search goes on to their
//! neighbours, and what does not fit in the end is near the mistake. The result is a
//! guess for people, and never decides the verdict.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::circuit::Circuit;
use crate::compare::Pins;
use crate::graph::Graph;
use crate::report::{DeviceName, Report, WrongNet, WrongPin};

/// How far a colour looks.
const ROUNDS: usize = 6;
/// A net with more pins than this is like a supply: it says little about the devices at it.
const SUPPLY: usize = 64;
/// How often pairs may lead to other pairs.
const STEPS: usize = 40;

/// Pairs of corners found so far, by side.
struct Pairs<'g, 'c> {
    graphs: [&'g Graph<'c>; 2],
    partners: [Vec<Option<usize>>; 2],
}

impl Pairs<'_, '_> {
    fn add(&mut self, corners: [usize; 2]) -> bool {
        let is_free = (0..2).all(|side| self.partners[side][corners[side]].is_none());
        if is_free {
            self.partners[0][corners[0]] = Some(corners[1]);
            self.partners[1][corners[1]] = Some(corners[0]);
        }
        is_free
    }

    /// The nets at the pins of a device, with the label of each pin.
    fn pins(&self, side: usize, device: usize) -> &[(u32, u32)] {
        self.graphs[side].edges(device)
    }

    /// How many pins of two devices are at nets that are partners, and how many are at nets
    /// that have other partners.
    fn agreement(&self, own: usize, other: usize) -> (usize, usize) {
        let open = self.open_pins(own, other);
        let taken = |side: usize| {
            let has_partner = |pin: &&(u32, u32)| self.partners[side][pin.0 as usize].is_some();
            open[side].iter().filter(has_partner).count()
        };
        (self.pins(0, own).len() - open[0].len(), taken(0) + taken(1))
    }

    /// Pairs corners whose colour only one on each side has.
    fn by_colour(&mut self, colours: &[Vec<u64>; 2]) {
        let mut known: BTreeMap<u64, [Vec<usize>; 2]> = BTreeMap::new();
        for side in [0, 1] {
            for (corner, colour) in colours[side].iter().enumerate() {
                if self.partners[side][corner].is_none() {
                    known.entry(*colour).or_default()[side].push(corner);
                }
            }
        }
        for corners in known.values() {
            if let [[own], [other]] = [&corners[0][..], &corners[1][..]] {
                self.add([*own, *other]);
            }
        }
    }

    /// The pins of a pair of devices whose nets are no partners of each other, by side.
    fn open_pins(&self, own: usize, other: usize) -> [Vec<(u32, u32)>; 2] {
        let mut theirs = self.pins(1, other).to_vec();
        let mut ours = self.pins(0, own).to_vec();
        ours.retain(|&(net, label)| {
            let partner = self.partners[0][net as usize].map(|partner| (partner as u32, label));
            let at = theirs.iter().position(|&pin| Some(pin) == partner);
            at.map(|at| theirs.swap_remove(at)).is_none()
        });
        [ours, theirs]
    }

    /// Pairs two devices of which nothing tells whether they are the right ones, with their nets.
    /// So the devices around them follow the same choice.
    fn add_twins(&mut self, own: usize, other: usize) {
        self.add([own, other]);
        let [ours, theirs] = self.open_pins(own, other);
        for (net, label) in ours {
            let is_free = |&&(partner, own): &&(u32, u32)| {
                own == label && self.partners[1][partner as usize].is_none()
            };
            if let Some(&(partner, _)) = theirs.iter().find(is_free) {
                self.add([net as usize, partner as usize]);
            }
        }
    }

    /// Pairs devices without a partner that are at the same nets. `takes_any` allows a choice
    /// between devices that fit equally well.
    fn devices(&mut self, takes_any: bool) -> bool {
        let mut is_new = false;
        for own in 0..self.graphs[0].devices {
            if self.partners[0][own].is_some() {
                continue;
            }
            let class = self.graphs[0].circuit.devices[own].class;
            let mut others = BTreeSet::new();
            for &(net, _) in self.pins(0, own) {
                let Some(net) = self.partners[0][net as usize] else { continue };
                let edges = self.graphs[1].edges(net);
                if edges.len() <= SUPPLY {
                    others.extend(edges.iter().map(|&(device, _)| device as usize));
                }
            }
            let is_free = |&other: &usize| {
                self.partners[1][other].is_none()
                    && self.graphs[1].circuit.devices[other].class == class
            };
            let rated = others.into_iter().filter(is_free).map(|other| {
                let (good, bad) = self.agreement(own, other);
                ((good, std::cmp::Reverse(bad)), other)
            });
            let mut rated: Vec<_> = rated.filter(|((good, bad), _)| *good > bad.0).collect();
            rated.sort_by_key(|&(rating, other)| (std::cmp::Reverse(rating), other));
            let Some(&((_, std::cmp::Reverse(bad)), other)) = rated.first() else { continue };
            if rated.len() < 2 || rated[0].0 != rated[1].0 {
                is_new |= self.add([own, other]);
            } else if takes_any && bad == 0 {
                self.add_twins(own, other);
                is_new = true;
            }
        }
        is_new
    }

    /// Pairs nets without a partner by the devices at them, and by their names.
    fn nets(&mut self) -> bool {
        let mut votes: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for own in 0..self.graphs[0].devices {
            let Some(other) = self.partners[0][own] else { continue };
            // Pins that can be exchanged are told apart by those that already agree.
            let [ours, theirs] = self.open_pins(own, other);
            for &(net, label) in &ours {
                let is_alone = ours.iter().filter(|(_, own)| *own == label).count() == 1;
                let mut same = theirs.iter().filter(|(_, own)| *own == label);
                if let (true, Some(&(partner, _)), None) = (is_alone, same.next(), same.next()) {
                    *votes.entry((net as usize, partner as usize)).or_default() += 2;
                }
            }
        }
        let names: [HashMap<&str, usize>; 2] = self.graphs.map(|graph| {
            let named = graph.nets.iter().enumerate();
            named.map(|(at, &n)| (&graph.circuit.nets[n].name[..], graph.devices + at)).collect()
        });
        for (name, &own) in &names[0] {
            if let Some(&other) = names[1].get(name) {
                *votes.entry((own, other)).or_default() += 1;
            }
        }
        let mut votes: Vec<_> = votes.into_iter().collect();
        votes.sort_by_key(|&(pair, count)| (std::cmp::Reverse(count), pair));
        let mut is_new = false;
        for ((own, other), _) in votes {
            is_new |= self.add([own, other]);
        }
        is_new
    }
}

fn hashed(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// The colours of all corners after each round, those that look the least far first.
fn colours(graph: &Graph<'_>, pins: &HashMap<usize, &str>) -> Vec<Vec<u64>> {
    let devices = graph.circuit.devices.iter().map(|device| hashed((0, device.class)));
    let nets = graph.nets.iter().map(|net| hashed((1, pins.get(net))));
    let mut rounds: Vec<Vec<u64>> = vec![devices.chain(nets).collect()];
    for round in 0..ROUNDS {
        let last = &rounds[round];
        let next = (0..graph.len()).map(|corner| {
            // A mistake must not reach the whole circuit through a supply.
            let net = graph.net(corner);
            let is_pin = net.is_some_and(|net| pins.contains_key(&net));
            if is_pin || net.is_some() && graph.edges(corner).len() > SUPPLY {
                return last[corner];
            }
            let edges = graph.edges(corner).iter();
            let sum = edges.fold(0_u64, |sum, &(other, label)| {
                sum.wrapping_add(hashed((label, last[other as usize])))
            });
            hashed((last[corner], sum))
        });
        rounds.push(next.collect());
    }
    rounds
}

/// Adds the likely reasons to a report.
pub(crate) fn diagnose(circuits: [&Circuit; 2], pins: &Pins, report: &mut Report) {
    let graphs = circuits.map(|circuit| Graph::new(circuit, |_| false));
    let graphs = [&graphs[0], &graphs[1]];
    let mut rounds = [0, 1].map(|side: usize| {
        let named = pins.common.iter().map(|(name, nets)| (nets[side], name.as_str()));
        colours(graphs[side], &named.collect())
    });
    let partners = graphs.map(|graph| vec![None; graph.len()]);
    let mut pairs = Pairs { graphs, partners };
    while let (Some(own), Some(other)) = (rounds[0].pop(), rounds[1].pop()) {
        pairs.by_colour(&[own, other]);
    }
    for _ in 0..STEPS {
        let nets = pairs.nets();
        if !pairs.devices(false) && !nets && !pairs.devices(true) {
            break;
        }
    }
    let explained = joined_nets(&pairs, report);
    wrong_pins(&pairs, &explained, report);
    for side in [0, 1] {
        let alone = (0..graphs[side].devices).filter(|&at| pairs.partners[side][at].is_none());
        report.lonely[side] = alone.map(|at| DeviceName::new(circuits[side], at)).collect();
    }
}

/// Pairs of nets, layout first, that belong together by a short or an open.
type Explained = BTreeSet<(usize, usize)>;

/// Finds nets of one side that are several on the other. The extra ones have no partner,
/// though devices with a partner are at them.
fn joined_nets(pairs: &Pairs<'_, '_>, report: &mut Report) -> Explained {
    let mut touches: Explained = BTreeSet::new();
    for own in 0..pairs.graphs[0].devices {
        let Some(other) = pairs.partners[0][own] else { continue };
        for (net, partner, _) in unlike_pins(pairs, own, other) {
            touches.insert((net, partner));
        }
    }
    let name = |side: usize, corner: usize| {
        let graph = pairs.graphs[side];
        graph.net(corner).map_or_else(String::new, |net| graph.circuit.nets[net].name.clone())
    };
    let mut explained = Explained::new();
    // By side of the single net.
    let mut found: [BTreeMap<usize, BTreeSet<usize>>; 2] = Default::default();
    for &(net, partner) in &touches {
        for (side, [single, extra]) in [(0, [net, partner]), (1, [partner, net])] {
            let Some(main) = pairs.partners[side][single] else { continue };
            if pairs.partners[1 - side][extra].is_none() {
                found[side].entry(single).or_insert_with(|| [main].into()).insert(extra);
                explained.insert((net, partner));
            }
        }
    }
    for (side, nets) in found.iter().enumerate() {
        let list = if side == 0 { &mut report.shorts } else { &mut report.opens };
        list.extend(nets.iter().map(|(&single, parts)| WrongNet {
            net: name(side, single),
            parts: parts.iter().map(|&part| name(1 - side, part)).collect(),
        }));
    }
    explained
}

/// The pins of two devices whose nets are no partners: the nets as corners, and the pin of the
/// layout.
fn unlike_pins(pairs: &Pairs<'_, '_>, own: usize, other: usize) -> Vec<(usize, usize, usize)> {
    let [first, second] = [pairs.pins(0, own), pairs.pins(1, other)];
    let circuit = pairs.graphs[0].circuit;
    let class = &circuit.classes[circuit.devices[own].class];
    let is_pair = |pin: usize, to: usize| {
        pairs.partners[0][first[pin].0 as usize] == Some(second[to].0 as usize)
    };
    // Which pin of the schematic belongs to each of the layout.
    let mut order: Vec<usize> = (0..first.len().min(second.len())).collect();
    for group in &class.groups {
        exchange(group, &mut order, is_pair);
    }
    let pins = order.into_iter().enumerate();
    pins.filter(|&(pin, to)| !is_pair(pin, to))
        .map(|(pin, to)| (first[pin].0 as usize, second[to].0 as usize, pin))
        .collect()
}

/// Puts the pins of a group that fit together, and leaves the others where they can stay.
fn exchange(group: &[usize], order: &mut [usize], is_pair: impl Fn(usize, usize) -> bool) {
    let mut left = group.to_vec();
    let mut open = Vec::new();
    for &pin in group {
        match left.iter().position(|&to| is_pair(pin, to)) {
            Some(at) => order[pin] = left.remove(at),
            None => open.push(pin),
        }
    }
    let moved = open.iter().filter(|pin| !left.contains(pin));
    let free = left.iter().filter(|to| !open.contains(to));
    moved.zip(free).for_each(|(&pin, &to)| order[pin] = to);
}

fn wrong_pins(pairs: &Pairs<'_, '_>, explained: &Explained, report: &mut Report) {
    let circuits = pairs.graphs.map(|graph| graph.circuit);
    for own in 0..pairs.graphs[0].devices {
        let Some(other) = pairs.partners[0][own] else { continue };
        for (net, partner, pin) in unlike_pins(pairs, own, other) {
            if explained.contains(&(net, partner)) {
                continue;
            }
            let name = |side: usize, corner: usize| {
                let net = pairs.graphs[side].net(corner);
                net.map_or_else(String::new, |net| circuits[side].nets[net].name.clone())
            };
            report.wrong_pins.push(WrongPin {
                devices: [DeviceName::new(circuits[0], own), DeviceName::new(circuits[1], other)],
                pin: circuits[0].classes[circuits[0].devices[own].class].pin(pin),
                nets: [name(0, net), name(1, partner)],
            });
        }
    }
}
