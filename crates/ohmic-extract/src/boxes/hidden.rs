//! What reaches a black box where it has no pin.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::connect::{Connected, Found, Places, Users, halved, more};
use super::{Boxes, Piece};
use crate::flat::{Flat, Use};
use crate::grid::Plane;
use crate::layout::Point;
use crate::parts::Look;
use crate::problem::Problem;

/// A piece without a text that is connected to something outside of its box.
struct Hidden<'a> {
    /// The name of the box and of the wire.
    cell: &'a str,
    wire: &'a str,
    net: u32,
    place: Point,
    /// Its number among the pieces of all boxes.
    number: u32,
    /// Whether the net that it is connected to is compared.
    is_compared: bool,
}

impl Boxes {
    /// Reports wires that reach a piece of a box without a text, and wells without one.
    pub(super) fn report_hidden(
        &self,
        flat: &Flat,
        found: &Found,
        users: &[Users; 2],
        places: &Places,
        out: &mut Connected,
    ) {
        self.report_wells(found, &users[1], places, out);
        let hidden = self.hidden(flat, found, &users[0], places);
        if hidden.is_empty() {
            return;
        }
        let beside = self.beside(flat, found);
        // By the box and whether only other boxes reach it.
        let mut seen: BTreeMap<(bool, &str, u32), Vec<&Hidden>> = BTreeMap::new();
        for hidden in &hidden {
            let is_beside = !hidden.is_compared || beside.contains(&hidden.number);
            seen.entry((is_beside, hidden.cell, hidden.net)).or_default().push(hidden);
        }
        let mut gaps: BTreeMap<(&str, &str), Vec<Point>> = BTreeMap::new();
        for ((is_beside, cell, _), pieces) in seen {
            let lowest = pieces.iter().min_by_key(|piece| (piece.place[1], piece.place[0]));
            let Some(&&Hidden { wire, place, .. }) = lowest else { continue };
            if is_beside {
                gaps.entry((cell, wire)).or_default().extend(pieces.iter().map(|one| one.place));
                continue;
            }
            let message = format!(
                "something outside reaches `{wire}` of the black box `{cell}`, which has no text \
                 there, and so no pin{}",
                more(pieces.len())
            );
            out.problems.push(Problem::error(message, Some(place)));
        }
        let mut touched: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for ((cell, wire), mut places) in gaps {
            touched.entry(wire).or_default().push(cell);
            places.sort_unstable_by_key(|&[x, y]| (y, x));
            let message = format!(
                "`{wire}` of the black box `{cell}` has no text there, and another black box \
                 touches it; nothing tells whether it may{}",
                more(places.len())
            );
            out.problems.push(Problem::warning(message, places.first().copied()));
        }
        for (wire, cells) in touched {
            let cells = named(&cells);
            out.unchecked.push(format!("what touches `{wire}` of {cells} where it has no text"));
        }
    }

    /// All pieces of wires without a text that something outside reaches.
    fn hidden<'a>(
        &'a self,
        flat: &Flat,
        found: &'a Found,
        users: &Users,
        places: &Places,
    ) -> Vec<Hidden<'a>> {
        // The pins of each box by their nets inside, and the wires that something compares.
        let firm = |region: u32| found.firm[region as usize];
        let mut pins: HashSet<(usize, u32, u32)> = HashSet::new();
        let mut pinned: HashSet<u32> = found.used.iter().map(|&region| firm(region)).collect();
        for (at, _, piece, region) in self.pieces(places).filter(|(.., piece, _)| piece.has_text) {
            pins.insert((at, piece.net, found.nets[region as usize]));
            pinned.insert(firm(region));
        }
        let mut hidden = Vec::new();
        for (at, number, piece, region) in self.pieces(places) {
            let wire = found.rules.wires.get(usize::from(piece.part));
            let Some(wire) = wire.filter(|_| !piece.has_text && !found.is_weak(piece)) else {
                continue;
            };
            let cell = &self.cells[&self.placed[at].0];
            let is_pinned = pinned.contains(&firm(region));
            // Inside, a well may connect it to a pin or the substrate.
            let is_held = cell.named.contains(&piece.net) || cell.grounds.contains(&piece.net);
            let is_hidden = if is_held {
                is_pinned && !pins.contains(&(at, piece.net, found.nets[region as usize]))
            } else {
                users.reaches_out(firm(region))
            };
            if is_hidden {
                hidden.push(Hidden {
                    cell: &cell.name,
                    wire: &wire.name,
                    net: piece.net,
                    place: halved(flat.boxes[at].place(piece.at)),
                    number,
                    is_compared: is_pinned || users.is_outside(firm(region)),
                });
            }
        }
        hidden
    }

    /// The pieces that touch a pin of another black box, without the help of what is around them.
    fn beside(&self, flat: &Flat, found: &Found) -> HashSet<u32> {
        let Some(plane) = Plane::new(flat, found.rules, self.corners, Look::OnlyBoxes) else {
            return HashSet::new();
        };
        let firm = plane.firm.clone().all();
        let pieces: Vec<&Piece> =
            self.placed.iter().flat_map(|(cell, _)| &self.cells[cell].pieces).collect();
        let labels = plane.labels.iter().filter_map(|&(label, region)| {
            let Use::Piece(number) = flat.labels[label].use_of else { return None };
            Some((number, firm[region as usize]))
        });
        let labels: Vec<(u32, u32)> = labels.collect();
        let pins = labels.iter().filter(|(number, _)| pieces[*number as usize].has_text);
        let pins: HashSet<u32> = pins.map(|&(_, set)| set).collect();
        labels.iter().filter(|(_, set)| pins.contains(set)).map(|&(number, _)| number).collect()
    }

    /// Reports wells that matter and have no text.
    fn report_wells(&self, found: &Found, users: &Users, places: &Places, out: &mut Connected) {
        let mut wells: BTreeSet<(&str, &str)> = BTreeSet::new();
        for (at, _, piece, region) in self.pieces(places).filter(|(.., one, _)| !one.has_text) {
            let cell = &self.cells[&self.placed[at].0];
            let is_open =
                cell.grounds.contains(&piece.net) || users.reaches_out(found.nets[region as usize]);
            let is_named = cell.named.contains(&piece.net);
            if found.is_weak(piece) && is_open && !is_named && cell.in_wells.contains(&piece.net) {
                let wire = &found.rules.wires[usize::from(piece.part)];
                wells.insert((&cell.name, &wire.name));
            }
        }
        let mut open: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (cell, wire) in wells {
            open.entry(wire).or_default().push(cell);
            let message = format!(
                "the black box `{cell}` has no text for its `{wire}`, so nothing tells what this has \
                 to be connected to"
            );
            out.problems.push(Problem::warning(message, None));
        }
        for (wire, cells) in open {
            let cells = named(&cells);
            out.unchecked.push(format!("what the `{wire}` of {cells} is connected to"));
        }
    }
}

/// Cells in a few words. The warnings name all of them.
fn named(cells: &[&str]) -> String {
    match cells {
        [cell] => format!("`{cell}`"),
        _ => format!("{} sorts of black boxes", cells.len()),
    }
}
