//! How the black boxes of a layout are connected to each other and to what is around them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::{BoxCell, Boxes, Piece, touches};
use crate::flat::{Flat, Use};
use crate::grid::Plane;
use crate::layout::Point;
use crate::links::{Box2, Sets};
use crate::parts::Clash;
use crate::problem::Problem;
use crate::rules::Rules;

/// Who uses a net: the first net of a black box, and whether there is anything else.
pub(super) struct User {
    first: (usize, u32),
    is_shared: bool,
}

/// The places of all pieces in the whole plane.
pub(crate) struct Places {
    /// The region of each piece.
    regions: Vec<u32>,
}

/// What the whole plane says about its regions.
pub(crate) struct Found<'a> {
    pub(crate) plane: &'a Plane,
    /// The net of each region, and its part of it that holds together without wells.
    pub(crate) nets: &'a [u32],
    pub(crate) firm: &'a [u32],
    /// The regions at pins of devices and at texts of the whole cell.
    pub(crate) used: &'a HashSet<u32>,
    pub(crate) rules: &'a Rules,
}

impl Found<'_> {
    pub(super) fn is_weak(&self, piece: &Piece) -> bool {
        self.rules.weak >> piece.part & 1 == 1
    }
}

/// How the black boxes are connected.
#[derive(Default)]
pub(crate) struct Connected {
    /// For each box a region at each of its pins.
    pub(crate) pins: Vec<Vec<u32>>,
    pub(crate) problems: Vec<Problem>,
    /// What the pins do not tell, and nothing compares.
    pub(crate) unchecked: Vec<String>,
}

/// The users of the nets of one sort, which hold together with or without wells.
pub(super) struct Users {
    found: HashMap<u32, User>,
    outside: HashSet<u32>,
}

impl Users {
    fn new(
        pieces: impl Iterator<Item = ((usize, u32), u32)>,
        nets: &[u32],
        used: &HashSet<u32>,
    ) -> Self {
        let mut found: HashMap<u32, User> = HashMap::new();
        for (own, region) in pieces {
            let user = found.entry(nets[region as usize]);
            user.and_modify(|user| user.is_shared |= user.first != own)
                .or_insert(User { first: own, is_shared: false });
        }
        Self { found, outside: used.iter().map(|&region| nets[region as usize]).collect() }
    }

    /// Whether something around the boxes uses a net.
    pub(super) fn is_outside(&self, net: u32) -> bool {
        self.outside.contains(&net)
    }

    /// Whether a net is that of more than one net of a black box alone.
    pub(super) fn reaches_out(&self, net: u32) -> bool {
        self.outside.contains(&net) || self.found.get(&net).is_some_and(|user| user.is_shared)
    }
}

impl Boxes {
    /// Finds the nets at the pins of all boxes, and what reaches a box where it has no pin.
    pub(crate) fn connect(&self, flat: &Flat, found: &Found, places: &Places) -> Connected {
        let mut out = Connected::default();
        let regions = &places.regions;
        let of_wires = || {
            let wires = found.rules.wires.len();
            let pieces = self.pieces(places);
            pieces
                .filter(move |(.., piece, _)| usize::from(piece.part) < wires)
                .map(|(at, _, piece, region)| ((at, piece.net), region))
        };
        // A contact to a well connects what it reaches, too.
        let contacts = found.plane.weak.iter().flatten().copied();
        let contacts = contacts
            .filter(|&at| found.rules.weak >> found.plane.regions[at as usize].part & 1 == 0);
        let touched = found.used.iter().copied().chain(contacts).collect();
        let users = [(found.firm, &touched), (found.nets, found.used)]
            .map(|(nets, used)| Users::new(of_wires(), nets, used));
        self.report_hidden(flat, found, &users, places, &mut out);
        self.report_clashes(flat, found.plane, &mut out.problems);
        self.report_devices(flat, found.plane, regions, &mut out.problems);
        for at in 0..self.placed.len() {
            let pins = self.pins(at, flat, found, &users[1], regions, &mut out);
            out.pins.push(pins);
        }
        let lost = self.cells.values().filter(|cell| cell.has_lost);
        out.unchecked
            .extend(lost.map(|cell| format!("what reaches tiny pieces of `{}`", cell.name)));
        out
    }

    /// Finds all pieces again.
    pub(crate) fn places(
        &self,
        flat: &Flat,
        plane: &Plane,
        rules: &Rules,
    ) -> Result<Places, Vec<Problem>> {
        let mut regions = vec![None; self.count as usize];
        for &(label, region) in &plane.labels {
            if let Use::Piece(piece) = flat.labels[label].use_of {
                regions[piece as usize] = Some(region);
            }
        }
        // A well of the outside may cover the place where a box has only the substrate.
        let substrate = |cell: &BoxCell, piece: &Piece| {
            let mut grounds = (0..).zip(&rules.grounds);
            let ground = grounds.find(|(_, ground)| ground.wire == piece.part);
            ground.filter(|_| cell.grounds.contains(&piece.net)).map(|(region, _)| region)
        };
        let mut problems = Vec::new();
        for (at, (cell, first)) in self.placed.iter().enumerate() {
            let cell = &self.cells[cell];
            for (number, piece) in (*first as usize..).zip(&cell.pieces) {
                regions[number] = regions[number].or_else(|| substrate(cell, piece));
                if regions[number].is_none() {
                    let message = format!(
                        "shapes outside of the black box `{}` cover a piece of it",
                        cell.name
                    );
                    let place = halved(flat.boxes[at].place(piece.at));
                    problems.push(Problem::error(message, Some(place)));
                }
            }
        }
        if let Some(regions) = regions.into_iter().collect() {
            return Ok(Places { regions });
        }
        problems.truncate(1);
        self.report_clashes(flat, plane, &mut problems);
        Err(problems)
    }

    /// All pieces with the number of their box, their own one and their region.
    pub(super) fn pieces<'a>(
        &'a self,
        places: &'a Places,
    ) -> impl Iterator<Item = (usize, u32, &'a Piece, u32)> {
        self.placed.iter().enumerate().flat_map(move |(at, (cell, first))| {
            let pieces = (*first..).zip(&self.cells[cell].pieces);
            pieces.map(move |(number, piece)| (at, number, piece, places.regions[number as usize]))
        })
    }

    /// The pieces that are pins, as the number of the box, the name of the pin and a region.
    fn pieces_of_pins<'a>(
        &'a self,
        places: &'a Places,
    ) -> impl Iterator<Item = (usize, &'a str, u32)> {
        self.placed.iter().enumerate().flat_map(move |(at, (cell, first))| {
            let pins = self.cells[cell].pins.iter();
            pins.flat_map(move |(pin, pieces)| {
                let region = move |piece: &u32| places.regions[(first + piece) as usize];
                pieces.iter().map(move |piece| (at, &pin[..], region(piece)))
            })
        })
    }

    /// The contacts to wells inside of black boxes that connect wires to them. Where a well or the
    /// substrate is all that connects several wires that matter, these contacts do not count: a
    /// circuit has the grounds of its pads apart, which the substrate connects with a high
    /// resistance. Gives the names of such pins, too.
    pub(crate) fn contacts(
        &self,
        places: &Places,
        plane: &Plane,
        rules: &Rules,
        (sets, firm, used): (&Sets, &[u32], &HashSet<u32>),
    ) -> (Vec<[u32; 2]>, Vec<String>) {
        let is_weak = |region: u32| rules.weak >> plane.regions[region as usize].part & 1 == 1;
        let (wells, contacts): (Vec<_>, Vec<_>) = plane
            .boxed_wells
            .iter()
            .copied()
            .partition(|pair| pair.iter().all(|&region| is_weak(region)));
        let mut sets = sets.clone();
        let outside = plane.weak.iter().copied();
        let (more, others): (Vec<_>, Vec<_>) =
            outside.partition(|pair| pair.iter().all(|&region| is_weak(region)));
        wells.iter().chain(&more).for_each(|&pair| sets.join(pair));
        let wells_of = sets.all();
        let sides = |[one, other]: [u32; 2]| if is_weak(one) { [one, other] } else { [other, one] };
        let firm_of = |region: u32| firm[region as usize];
        let mut names: HashMap<u32, BTreeSet<&str>> = HashMap::new();
        for (_, pin, region) in self.pieces_of_pins(places).filter(|(.., at)| !is_weak(*at)) {
            names.entry(firm_of(region)).or_default().insert(pin);
        }
        let used: HashSet<u32> = used.iter().map(|&region| firm_of(region)).collect();
        // For each well the wires that matter.
        let mut held: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for &pair in contacts.iter().chain(&others) {
            let [well, wire] = sides(pair);
            if used.contains(&firm_of(wire)) || names.contains_key(&firm_of(wire)) {
                held.entry(wells_of[well as usize]).or_default().insert(firm_of(wire));
            }
        }
        held.retain(|_, wires| wires.len() > 1);
        let is_loose = |pair: [u32; 2]| {
            let [well, wire] = sides(pair);
            let wires = held.get(&wells_of[well as usize]);
            wires.is_some_and(|wires| wires.contains(&firm_of(wire)))
        };
        let mut apart: BTreeSet<(&str, String)> = BTreeSet::new();
        for &pair in contacts.iter().filter(|pair| is_loose(**pair)) {
            let [well, wire] = sides(pair);
            if let Some(names) = names.get(&firm_of(wire)) {
                let part = usize::from(plane.regions[well as usize].part);
                let names: Vec<_> = names.iter().map(|name| format!("`{name}`")).collect();
                apart.insert((&rules.wires[part].name, names.join(" and ")));
            }
        }
        let apart = apart
            .into_iter()
            .map(|(well, pins)| format!("that the `{well}` in black boxes is connected to {pins}"));
        let apart = apart.collect();
        let kept = contacts.into_iter().filter(|&pair| !is_loose(pair));
        (wells.into_iter().chain(kept).collect(), apart)
    }

    /// Pieces that touch inside of a black box without lying over each other, and the box.
    pub(crate) fn near(&self, firm: &[u32], places: &Places) -> HashMap<[u32; 2], Vec<usize>> {
        let mut found: HashMap<[u32; 2], Vec<usize>> = HashMap::new();
        for (at, (cell, first)) in self.placed.iter().enumerate() {
            for pair in &self.cells[cell].near {
                let mut pair =
                    pair.map(|piece| firm[places.regions[(first + piece) as usize] as usize]);
                pair.sort_unstable();
                found.entry(pair).or_default().push(at);
            }
        }
        found
    }

    pub(crate) fn name_of(&self, at: usize) -> &str {
        &self.cells[&self.placed[at].0].name
    }

    /// Reports devices of a box that go on in another one, or that other wires touch.
    fn report_devices(
        &self,
        flat: &Flat,
        plane: &Plane,
        regions: &[u32],
        problems: &mut Vec<Problem>,
    ) {
        let touches = touches(plane);
        let none = BTreeMap::new();
        let mut owners: HashMap<u32, usize> = HashMap::new();
        for (at, (cell, first)) in self.placed.iter().enumerate() {
            let scale = flat.boxes[at].scale();
            let pieces = (*first..).zip(&self.cells[cell].pieces);
            for (number, piece) in pieces.filter(|(_, piece)| piece.is_device) {
                let region = regions[number as usize];
                let own = piece.touches.iter().map(|(&part, length)| (part, length.times(scale)));
                let what = if *owners.entry(region).or_insert(at) != at {
                    "goes on in another black box"
                } else if !own.eq(touches.get(&region).unwrap_or(&none).clone()) {
                    "touches a wire outside of it"
                } else {
                    continue;
                };
                let name = self.name_of(at);
                let message = format!("a device of the black box `{name}` {what}");
                let place = plane.regions[region as usize].place();
                problems.push(Problem::error(message, Some(halved(place))));
            }
        }
    }

    /// Reports places where a box and what is around it change each other.
    fn report_clashes(&self, flat: &Flat, plane: &Plane, problems: &mut Vec<Problem>) {
        let around: Vec<Box2> = flat.boxes.iter().map(|placed| flat.around_box(placed)).collect();
        let mut clashes = plane.clashes.clone();
        clashes.sort_unstable_by_key(|&(clash, [x, y])| (clash, y, x));
        clashes.dedup();
        let mut seen: BTreeMap<(Clash, &str), (Point, usize)> = BTreeMap::new();
        for (clash, place) in clashes {
            let Some(at) = around.iter().position(|around| around.holds(place)) else { continue };
            seen.entry((clash, self.name_of(at))).or_insert((place, 0)).1 += 1;
        }
        for ((clash, cell), (place, count)) in seen {
            let what = match clash {
                Clash::Device => "make or change a device together",
                Clash::Wire => "cut or change a wire together",
                Clash::Well => "do not agree on the well or substrate of a contact or device",
            };
            let message =
                format!("the black box `{cell}` and shapes outside of it {what}{}", more(count));
            problems.push(Problem::error(message, Some(halved(place))));
        }
    }

    /// A region at each pin of a box.
    fn pins(
        &self,
        at: usize,
        flat: &Flat,
        found: &Found,
        users: &Users,
        regions: &[u32],
        out: &mut Connected,
    ) -> Vec<u32> {
        let (number, first) = self.placed[at];
        let cell = &self.cells[&number];
        let mut pins = Vec::new();
        for (pin, pieces) in &cell.pins {
            // One region for each net.
            let mut nets: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
            for &piece in pieces {
                let region = regions[(first + piece) as usize];
                nets.entry(found.nets[region as usize]).or_insert((region, piece));
            }
            let all: Vec<(u32, u32)> = nets.values().copied().collect();
            nets.retain(|&net, _| users.reaches_out(net));
            let chosen = nets.values().next().or_else(|| all.first()).copied();
            let place = |piece: u32| halved(flat.boxes[at].place(cell.pieces[piece as usize].at));
            let Some((region, piece)) = chosen else { continue };
            pins.push(region);
            if nets.len() > 1 {
                let message = format!(
                    "the pieces of the pin `{pin}` of the black box `{}` are connected neither inside \
                     nor outside, and {} nets reach them",
                    cell.name,
                    nets.len()
                );
                out.problems.push(Problem::error(message, Some(place(piece))));
            } else if nets.len() == 1 && all.len() > 1 {
                let message = format!(
                    "the pin `{pin}` of the black box `{}` has {} pieces that are not connected \
                     inside, and only one of them is connected outside",
                    cell.name,
                    all.len()
                );
                let open = all.iter().find(|(other, _)| *other != region);
                let open = open.map_or(piece, |(_, open)| *open);
                let gap = format!("whether `{}` connects the pieces of its pin `{pin}`", cell.name);
                if !out.unchecked.contains(&gap) {
                    out.unchecked.push(gap);
                }
                out.problems.push(Problem::warning(message, Some(place(open))));
            }
        }
        pins
    }
}

pub(super) fn halved(place: Point) -> Point {
    place.map(|value| value.div_euclid(2))
}

/// The end of a message about several places.
pub(super) fn more(count: usize) -> String {
    match count {
        0 | 1 => String::new(),
        2 => " (1 more place like this)".to_owned(),
        _ => format!(" ({} more places like this)", count - 1),
    }
}
