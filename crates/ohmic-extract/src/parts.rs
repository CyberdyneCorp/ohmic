//! What a place is, from the layers that are drawn there.

use std::collections::HashMap;

use crate::layout::Point;
use crate::links::{Length, Links, Near, Touch, side};
use crate::rules::{Expr, Rules};

/// No node yet.
pub(crate) const NONE: u32 = u32::MAX;

/// A set of wires and of places of devices, by number.
pub(crate) type Parts = u128;

/// What a place means. Bit `n` of `parts` is the wire `n`, or behind them the place of a device.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Sort {
    pub(crate) parts: Parts,
    /// Wires that belong to a net everywhere, with its number.
    pub(crate) grounds: Vec<(u8, u32)>,
    /// Wires that are connected here.
    joined: Vec<[u8; 2]>,
    /// The same between a well and something else, both of a black box alone.
    boxed_wells: Vec<[u8; 2]>,
    /// Devices, and the wires that are their pins here.
    over: Vec<[u8; 2]>,
    pub(crate) forbidden: Option<usize>,
    /// The places of devices here that belong to black boxes.
    pub(crate) boxed: Parts,
    pub(crate) clash: Option<Clash>,
}

/// What shapes of a black box and those outside of it, or of another one, must not do together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Clash {
    /// They make a device that none of them makes alone, or change one.
    Device,
    /// They change what conducts.
    Wire,
    /// One is in the well of the other, where it matters.
    Well,
}

/// Knows what every combination of drawn layers means.
pub(crate) struct Sorter<'a> {
    rules: &'a Rules,
    known: HashMap<u64, u32>,
    /// The same for the layers outside of black boxes, followed by those of each box.
    mixed: HashMap<Vec<u64>, u32>,
    numbers: HashMap<Sort, u32>,
    pub(crate) sorts: Vec<Sort>,
}

impl<'a> Sorter<'a> {
    pub(crate) fn new(rules: &'a Rules) -> Self {
        Self {
            rules,
            known: HashMap::new(),
            mixed: HashMap::new(),
            numbers: HashMap::new(),
            sorts: Vec::new(),
        }
    }

    /// The number of a sort in `sorts`.
    pub(crate) fn sort(&mut self, drawn: u64) -> u32 {
        if let Some(&known) = self.known.get(&drawn) {
            return known;
        }
        let number = self.add(Sort::new(self.rules, drawn));
        self.known.insert(drawn, number);
        number
    }

    /// The same for a place with black boxes. The first layers are those outside of them, and the
    /// others those of each box.
    pub(crate) fn sort_mixed(&mut self, drawn: &[u64]) -> u32 {
        if let Some(&known) = self.mixed.get(drawn) {
            return known;
        }
        let number = self.add(Sort::mixed(self.rules, drawn));
        self.mixed.insert(drawn.to_vec(), number);
        number
    }

    fn add(&mut self, sort: Sort) -> u32 {
        let next = self.sorts.len() as u32;
        let number = *self.numbers.entry(sort.clone()).or_insert(next);
        if number == next {
            self.sorts.push(sort);
        }
        number
    }
}

impl Sort {
    pub(crate) fn new(rules: &Rules, drawn: u64) -> Self {
        let mut parts: Parts = 0;
        let wires = rules.wires.iter().map(|wire| &wire.place);
        for (at, place) in wires.chain(rules.bodies.iter().map(|body| &body.place)).enumerate() {
            parts |= Parts::from(place.holds(drawn)) << at;
        }
        let has = |part: u8| parts >> part & 1 == 1;
        let grounds = rules.grounds.iter().enumerate();
        let grounds = grounds.filter(|(_, ground)| has(ground.wire) && ground.place.holds(drawn));
        let first = rules.wires.len();
        let over = rules
            .bodies
            .iter()
            .enumerate()
            .flat_map(|(at, body)| bits(body.over).map(move |wire| [(first + at) as u8, wire]));
        let is_here = |pair: &[u8; 2]| has(pair[0]) && has(pair[1]);
        let over = over.filter(is_here).collect();
        Self {
            parts,
            grounds: grounds.map(|(at, ground)| (ground.wire, at as u32)).collect(),
            joined: rules.joins.iter().copied().filter(is_here).collect(),
            boxed_wells: Vec::new(),
            over,
            forbidden: rules.forbidden.iter().position(|(place, _)| place.holds(drawn)),
            boxed: 0,
            clash: None,
        }
    }

    /// What a place with black boxes means: the layers of all, without the devices of the boxes.
    fn mixed(rules: &Rules, drawn: &[u64]) -> Self {
        let all = drawn.iter().fold(0, |all, own| all | own);
        let (outside, boxes) = drawn.split_first().unwrap_or((&0, &[]));
        let mut sort = Self::new(rules, all);
        let is_boxed = |place: &Expr| boxes.iter().any(|&own| place.holds(own));
        let is_own = |place: &Expr| is_boxed(place) && !place.holds(*outside);
        let mut forbidden = rules.forbidden.iter();
        sort.forbidden = forbidden.position(|(place, _)| place.holds(all) && !is_own(place));
        let alone = drawn.iter().filter(|own| **own != 0).map(|&own| Self::new(rules, own));
        let alone: Vec<Self> = alone.collect();
        sort.clash = sort.clash_of(&alone, rules);
        let bodies = rules.bodies.iter().enumerate();
        let bodies = bodies.filter(|(_, body)| body.is_checked() && is_own(&body.place));
        let bodies = bodies.fold(0, |all, (at, _)| all | 1 << (rules.wires.len() + at));
        sort.boxed = sort.parts & bodies;
        let around = (*outside != 0).then(|| Self::new(rules, *outside));
        let is_around = |pair: &[u8; 2]| around.iter().any(|own| own.joined.contains(pair));
        let is_boxed = |pair: &mut [u8; 2]| {
            has_any(rules.weak, *pair)
                && !is_around(pair)
                && alone.iter().any(|own| own.joined.contains(pair))
        };
        sort.boxed_wells = sort.joined.extract_if(.., is_boxed).collect();
        sort
    }

    /// What is wrong with this place if `alone` are those that each side has without the others.
    fn clash_of(&self, alone: &[Self], rules: &Rules) -> Option<Clash> {
        if alone.len() < 2 {
            return None;
        }
        let devices = rules.device_places();
        let wires = ((1 << rules.wires.len()) - 1) & !rules.weak;
        let (any, twice) = alone
            .iter()
            .fold((0, 0), |(any, twice), own| (any | own.parts, twice | any & own.parts));
        if (self.parts ^ any) & devices != 0 || twice & devices != 0 {
            return Some(Clash::Device);
        }
        if (self.parts ^ any) & wires != 0 {
            return Some(Clash::Wire);
        }
        let is_moved = |own: &Self| {
            own.joined.iter().chain(&own.over).any(|&pair| has_any(rules.weak, pair))
                && ((self.parts ^ own.parts) & rules.weak != 0 || self.grounds != own.grounds)
        };
        alone.iter().any(is_moved).then_some(Clash::Well)
    }

    /// Notes what is connected inside one place.
    pub(crate) fn link(&self, nodes: &[u32], links: &mut Links) {
        let node = |part: u8| nodes[index(self.parts, part)];
        for (pairs, list) in [
            (&self.joined, &mut links.joined),
            (&self.boxed_wells, &mut links.boxed_wells),
            (&self.over, &mut links.over),
        ] {
            for &[one, other] in pairs {
                let pair = [node(one), node(other)];
                if list.last() != Some(&pair) {
                    list.push(pair);
                }
            }
        }
    }
}

/// Whether one of two parts is in a set.
const fn has_any(parts: Parts, [one, other]: [u8; 2]) -> bool {
    (parts >> one | parts >> other) & 1 == 1
}

/// Where the node of a part is among those of a place.
pub(crate) const fn index(parts: Parts, part: u8) -> usize {
    (parts & ((1 << part) - 1)).count_ones() as usize
}

/// The numbers of the bits that are set.
pub(crate) fn bits(mut parts: Parts) -> impl Iterator<Item = u8> {
    std::iter::from_fn(move || {
        let bit = (parts != 0).then(|| parts.trailing_zeros() as u8)?;
        parts &= parts - 1;
        Some(bit)
    })
}

/// What a sweep looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Plain,
    /// Also for what belongs to black boxes.
    AroundBoxes,
    /// The same without what is around them.
    OnlyBoxes,
    /// Also for a place in each piece, in the cell of a black box alone.
    InsideBox,
}

/// How places beside each other are connected.
pub(crate) struct Borders {
    /// The bits of wires.
    wires: Parts,
    /// The parts whose areas and outlines matter.
    pub(crate) measured: Parts,
    /// The places of devices and zones for which it matters what touches them.
    touched: Parts,
    /// For each part the wires whose touching edges matter.
    beside: Vec<Parts>,
    abuts: Vec<[u8; 2]>,
    /// For each wire those that it is connected to where they lie over each other.
    joins: Vec<Parts>,
    /// The places that belong either to a black box or not, if there is any box.
    pub(crate) owned: Parts,
    /// The parts of which a place inside each piece is wanted.
    pub(crate) probed: Parts,
}

/// A place seen from the side: its parts and their nodes.
#[derive(Clone, Copy)]
pub(crate) struct Face<'a> {
    pub(crate) parts: Parts,
    pub(crate) nodes: &'a [u32],
}

impl Face<'_> {
    pub(crate) fn node(&self, part: u8) -> u32 {
        self.nodes[index(self.parts, part)]
    }
}

impl Borders {
    pub(crate) fn new(rules: &Rules, look: Look) -> Self {
        let mut beside: Vec<Parts> = vec![0; rules.wires.len()];
        for &[rim, of] in &rules.rims {
            bits(rim).for_each(|part| beside[usize::from(part)] |= of);
        }
        beside.extend(rules.bodies.iter().map(|body| body.beside));
        let touched = beside.iter().enumerate();
        let touched = touched.fold(0, |all, (at, wires)| all | Parts::from(*wires != 0) << at);
        let mut joins: Vec<Parts> = vec![0; rules.wires.len()];
        for &[a, b] in &rules.joins {
            joins[usize::from(a)] |= 1 << b;
            joins[usize::from(b)] |= 1 << a;
        }
        for &[a, b] in &rules.abuts {
            joins[usize::from(a)] &= !(1 << b);
            joins[usize::from(b)] &= !(1 << a);
        }
        let wires = (1 << rules.wires.len()) - 1;
        let (measured, abuts) = (rules.measured(), rules.abuts.clone());
        let bodies = rules.bodies.iter().enumerate().filter(|(_, body)| body.is_checked());
        let bodies = bodies.fold(0, |all, (at, _)| all | 1 << (rules.wires.len() + at));
        let owned = if look == Look::AroundBoxes { bodies } else { 0 };
        let probed = if look == Look::InsideBox { wires | rules.device_places() } else { 0 };
        Self { wires, measured, touched, beside, abuts, joins, owned, probed }
    }

    /// Notes wires of two places that have a point in common and would be connected if one lay
    /// over the other.
    pub(crate) fn touch(&self, faces: [Face; 2], place: Point, links: &mut Links) {
        let [one, other] = faces;
        for part in bits(one.parts & self.wires) {
            for wire in bits((self.joins[usize::from(part)] | 1 << part) & other.parts) {
                let nodes = [one.node(part), other.node(wire)];
                if nodes[0] != nodes[1] {
                    links.near.push(Near { nodes, place });
                }
            }
        }
    }

    /// Notes what an edge between two places connects, other than parts that go on behind it.
    /// `sides` is where the second lies from the first, and the other way round, and `place` is
    /// the lower end of the edge.
    pub(crate) fn meet(
        &self,
        faces: [Face; 2],
        (length, place): (Length, Point),
        sides: [u8; 2],
        links: &mut Links,
    ) {
        let [one, other] = faces;
        for part in bits(one.parts & !other.parts & self.wires) {
            let beside = self.joins[usize::from(part)] & other.parts & !one.parts;
            for wire in bits(beside) {
                links.near.push(Near { nodes: [one.node(part), other.node(wire)], place });
            }
        }
        let noted = self.measured | self.touched;
        if (one.parts | other.parts) & noted == 0 && self.abuts.is_empty() {
            return;
        }
        for (own, there, side) in [(one, other, sides[0]), (other, one, sides[1])] {
            for part in bits(own.parts & self.measured & !there.parts) {
                links.outlines.push((own.node(part), length));
            }
            for part in bits(own.parts & self.touched & !there.parts) {
                let body = own.node(part);
                let beside = self.beside[usize::from(part)];
                for wire in bits(beside & there.parts & !own.parts) {
                    let wire = there.node(wire);
                    links.touches.push(Touch { body, wire, length, sides: side });
                }
            }
            for &[a, b] in &self.abuts {
                if own.parts >> a & 1 == 1 && there.parts >> b & 1 == 1 {
                    links.joined.push([own.node(a), there.node(b)]);
                }
            }
        }
    }
}

/// The sides of two places, of which the second lies to the right of the first.
pub(crate) const TO_THE_RIGHT: [u8; 2] = [side::RIGHT, side::LEFT];
/// The sides of two places, of which the second lies above the first.
pub(crate) const ABOVE: [u8; 2] = [side::ABOVE, side::BELOW];
