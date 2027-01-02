//! How the black boxes of a layout are connected to each other and to what is around them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::Boxes;
use crate::flat::{Flat, Use};
use crate::grid::Plane;
use crate::layout::Point;
use crate::links::{Box2, Sets};
use crate::parts::Clash;
use crate::problem::Problem;
use crate::rules::Rules;

/// Who uses a net: the first net of a black box, and whether there is anything else.
struct User {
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
struct Users {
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

    /// Whether a net is that of more than one net of a black box alone.
    fn reaches_out(&self, net: u32) -> bool {
        self.outside.contains(&net) || self.found.get(&net).is_some_and(|user| user.is_shared)
    }
}

impl Boxes {
    /// Finds the nets at the pins of all boxes, and what reaches a box where it has no pin.
    pub(crate) fn connect(&self, flat: &Flat, found: &Found, places: &Places) -> Connected {
        let mut out = Connected::default();
        let regions = &places.regions;
        let wires = found.rules.wires.len();
        let pieces = || {
            self.placed.iter().enumerate().flat_map(|(at, (cell, first))| {
                let pieces = (*first..).zip(&self.cells[cell].pieces);
                pieces.map(move |(number, piece)| (at, number, piece))
            })
        };
        let of_wires = || {
            pieces()
                .filter(|(.., piece)| usize::from(piece.part) < wires)
                .map(|(at, number, piece)| ((at, piece.net), regions[number as usize]))
        };
        // A contact to a well connects what it reaches, too.
        let contacts = found.plane.weak.iter().flatten().copied();
        let contacts = contacts
            .filter(|&at| found.rules.weak >> found.plane.regions[at as usize].part & 1 == 0);
        let touched = found.used.iter().copied().chain(contacts).collect();
        let users = [(found.firm, &touched), (found.nets, found.used)]
            .map(|(nets, used)| Users::new(of_wires(), nets, used));
        self.report_hidden(flat, found, &users, regions, &mut out);
        self.report_clashes(flat, found.plane, &mut out.problems);
        let bodies = pieces().filter(|(.., piece)| usize::from(piece.part) >= wires);
        let mut owners: HashMap<u32, usize> = HashMap::new();
        for (at, number, _) in bodies {
            let region = regions[number as usize];
            if *owners.entry(region).or_insert(at) != at {
                let place = found.plane.regions[region as usize].place();
                let name = self.name_of(at);
                let message =
                    format!("a device of the black box `{name}` goes on in another black box");
                out.problems.push(Problem::error(message, Some(halved(place))));
            }
        }
        for at in 0..self.placed.len() {
            let pins = self.pins(at, flat, found, &users[1], regions, &mut out.problems);
            out.pins.push(pins);
        }
        out
    }

    /// Finds all pieces again.
    pub(crate) fn places(&self, flat: &Flat, plane: &Plane) -> Result<Places, Vec<Problem>> {
        let regions = self.regions(flat, plane).ok_or_else(|| {
            let message = "a piece of a black box is not there in the whole layout";
            vec![Problem::error(message, None)]
        })?;
        Ok(Places { regions })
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
        let is_loose = |pair: [u32; 2]| held.contains_key(&wells_of[sides(pair)[0] as usize]);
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

    fn regions(&self, flat: &Flat, plane: &Plane) -> Option<Vec<u32>> {
        let mut regions = vec![None; self.count as usize];
        for &(label, region) in &plane.labels {
            if let Use::Piece(piece) = flat.labels[label].use_of {
                regions[piece as usize] = Some(region);
            }
        }
        regions.into_iter().collect()
    }

    pub(crate) fn name_of(&self, at: usize) -> &str {
        &self.cells[&self.placed[at].0].name
    }

    /// Reports wires that reach a piece of a box without a text, and wells without one.
    fn report_hidden(
        &self,
        flat: &Flat,
        found: &Found,
        [firm, whole]: &[Users; 2],
        regions: &[u32],
        out: &mut Connected,
    ) {
        // The pins of each box by their nets inside, and the wires that something compares.
        let mut pins: HashSet<(usize, u32, u32)> = HashSet::new();
        let mut pinned: HashSet<u32> =
            found.used.iter().map(|&region| found.firm[region as usize]).collect();
        for (at, (number, first)) in self.placed.iter().enumerate() {
            let cell = &self.cells[number];
            for &piece in cell.pins.iter().flat_map(|(_, pieces)| pieces) {
                let region = regions[(first + piece) as usize] as usize;
                pins.insert((at, cell.pieces[piece as usize].net, found.nets[region]));
                pinned.insert(found.firm[region]);
            }
        }
        let mut wells: BTreeSet<(&str, &str)> = BTreeSet::new();
        let mut hidden: BTreeMap<(&str, u32), Vec<Point>> = BTreeMap::new();
        for (at, (number, first)) in self.placed.iter().enumerate() {
            let cell = &self.cells[number];
            let open = (*first..).zip(&cell.pieces);
            for (piece, own) in open.filter(|(_, own)| !own.has_text) {
                let Some(wire) = found.rules.wires.get(usize::from(own.part)) else { continue };
                let region = regions[piece as usize] as usize;
                let is_named = cell.named.contains(&own.net);
                // Inside only a well connects it to a pin or the substrate.
                let is_held = is_named || cell.grounds.contains(&own.net);
                let is_hidden = if is_held {
                    pinned.contains(&found.firm[region])
                        && !pins.contains(&(at, own.net, found.nets[region]))
                } else {
                    firm.reaches_out(found.firm[region])
                };
                if found.rules.weak >> own.part & 1 == 1 {
                    let is_open =
                        cell.grounds.contains(&own.net) || whole.reaches_out(found.nets[region]);
                    if is_open && !is_named && cell.in_wells.contains(&own.net) {
                        wells.insert((&cell.name, &wire.name));
                    }
                } else if is_hidden {
                    let place = halved(flat.boxes[at].place(own.at));
                    hidden.entry((&cell.name, own.net)).or_default().push(place);
                }
            }
        }
        for ((cell, _), mut places) in hidden {
            places.sort_unstable_by_key(|&[x, y]| (y, x));
            let message = format!(
                "something outside reaches a wire of the black box `{cell}` that has no text, and so \
                 is no pin{}",
                more(places.len())
            );
            out.problems.push(Problem::error(message, places.first().copied()));
        }
        for (cell, wire) in wells {
            let message = format!(
                "the black box `{cell}` has no text for its `{wire}`, so nothing tells what this has \
                 to be connected to"
            );
            out.problems.push(Problem::warning(message, None));
            out.unchecked.push(format!("what the `{wire}` of `{cell}` is connected to"));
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
        problems: &mut Vec<Problem>,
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
                problems.push(Problem::error(message, Some(place(piece))));
            } else if nets.len() == 1 && all.len() > 1 {
                let message = format!(
                    "the pin `{pin}` of the black box `{}` has {} pieces that are not connected \
                     inside, and only one of them is connected outside",
                    cell.name,
                    all.len()
                );
                let open = all.iter().find(|(other, _)| *other != region);
                let open = open.map_or(piece, |(_, open)| *open);
                problems.push(Problem::warning(message, Some(place(open))));
            }
        }
        pins
    }
}

fn halved(place: Point) -> Point {
    place.map(|value| value.div_euclid(2))
}

/// The end of a message about several places.
fn more(count: usize) -> String {
    if count > 1 { format!(" ({} more places like this)", count - 1) } else { String::new() }
}
