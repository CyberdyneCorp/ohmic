//! Cells whose inside is not searched for devices.
//!
//! The wires of such a black box stay in the plane, as they connect what touches them, and its
//! devices are left out. Its texts are its pins. Each box is also swept alone, which tells
//! what its pieces are and which of them are connected inside. A place in each piece then finds it
//! again in the whole plane. So everything from outside that reaches a piece without a text is
//! known, and is an error, as nothing would compare it.

mod connect;
mod hidden;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use ohmic_base::fits;

use crate::flat::{Flat, Label, Use};
use crate::grid::Plane;
use crate::layout::{Layout, Point};
use crate::links::Length;
use crate::netlist::spice_name;
use crate::parts::Look;
use crate::problem::Problem;
use crate::rules::{Pin, Rules};

pub(crate) use connect::{Connected, Found, Places};

/// A sort of black box in a layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlackBox {
    /// The name of the cell.
    pub name: String,
    /// Its pins, which are the texts of the cell.
    pub pins: Vec<String>,
    /// How often it is there.
    pub count: usize,
}

/// More pieces than this would need more memory than a computer has.
const MOST_PIECES: usize = 50_000_000;

/// What is connected inside of a cell without the help of a well, or the place of a device.
struct Piece {
    /// A place inside of it, in half units.
    at: Point,
    part: u8,
    /// Its net inside of the cell.
    net: u32,
    /// Whether a text names it, without the help of a well.
    has_text: bool,
    is_device: bool,
    /// How long each wire touches it, if it is the place of a device.
    touches: BTreeMap<u8, Length>,
}

/// A cell that is a black box.
pub(crate) struct BoxCell {
    pub(crate) name: String,
    pieces: Vec<Piece>,
    /// The pieces with each text.
    pub(crate) pins: Vec<(String, Vec<u32>)>,
    /// The nets inside that have a text.
    named: HashSet<u32>,
    /// The net of the substrate around it.
    grounds: HashSet<u32>,
    /// Pieces that touch without lying over each other.
    near: Vec<[u32; 2]>,
    /// Nets in which a well or the substrate matters, as a device or a contact is in it.
    in_wells: HashSet<u32>,
    /// Whether it has pieces that are too small to be found again.
    has_lost: bool,
}

/// The pins of a box by their names in small letters: the name as it is drawn, and the pieces.
type Pins = BTreeMap<String, (String, BTreeSet<u32>)>;

/// All black boxes of a layout.
pub(crate) struct Boxes {
    /// By the number of the cell.
    cells: BTreeMap<u32, BoxCell>,
    /// The cell of each box, and its first piece among those of all boxes.
    placed: Vec<(u32, u32)>,
    /// How many pieces there are.
    count: u32,
    pub(crate) warnings: Vec<Problem>,
    /// How many corners of outlines a tile has on average.
    corners: usize,
}

/// The cells inside of `top` that fit one of the patterns.
pub(crate) fn chosen(layout: &Layout, top: u32, patterns: &[String]) -> HashSet<u32> {
    let cells = (0..).zip(&layout.cells).filter(|(number, _)| *number != top);
    let cells = cells.filter_map(|(number, cell)| Some((number, cell.as_ref()?)));
    let is_meant = |name: &str| patterns.iter().any(|pattern| is_called(name, pattern));
    cells.filter(|(_, cell)| is_meant(&cell.name)).map(|(number, _)| number).collect()
}

/// Whether the name of a cell fits a pattern, both as they are in a netlist.
pub(crate) fn is_called(name: &str, pattern: &str) -> bool {
    let [name, pattern] = [name, pattern].map(|text| spice_name(text).to_lowercase());
    fits(&pattern, &name)
}

impl BoxCell {
    /// Looks at a cell alone.
    fn read(
        layout: &Layout,
        number: u32,
        rules: &Rules,
        corners: usize,
        warnings: &mut Vec<Problem>,
    ) -> Result<Self, String> {
        let name = layout.name_of(number).to_owned();
        let flat = Flat::new(layout, number, rules, HashSet::new());
        let flat = flat.map_err(|problem| problem.message)?;
        let plane = Plane::new(&flat, rules, corners, Look::InsideBox);
        let plane = plane.filter(|plane| {
            plane.labels.iter().any(|(label, _)| flat.labels[*label].use_of == Use::Name)
        });
        let Some(plane) = plane else {
            return Err(format!(
                "the black box `{name}` has no text on a wire, and so no pins; texts of the cells in \
                 it do not count"
            ));
        };
        let mut sets = plane.firm.clone();
        let firm = sets.all();
        plane.weak.iter().for_each(|&pair| sets.join(pair));
        let nets = sets.all();
        let wires = rules.wires.len();
        let names = plane.labels.iter().filter(|(at, _)| flat.labels[*at].use_of == Use::Name);
        let texts: HashSet<u32> = names.map(|&(_, region)| firm[region as usize]).collect();
        let mut touches = touches(&plane);
        // One place for each piece is enough, as the whole plane connects no less.
        let (mut pieces, mut numbers) = (Vec::new(), HashMap::new());
        for &(region, spot) in &plane.spots {
            let part = plane.regions[region as usize].part;
            let set = firm[region as usize];
            if usize::from(part) >= wires || !numbers.contains_key(&set) {
                numbers.entry(set).or_insert(pieces.len() as u32);
                pieces.push(Piece {
                    at: spot.at,
                    part,
                    net: nets[region as usize],
                    has_text: texts.contains(&set),
                    is_device: usize::from(part) >= wires,
                    touches: touches.remove(&region).unwrap_or_default(),
                });
            }
        }
        let mut drawn = firm.iter().zip(&plane.regions);
        let has_lost = drawn
            .any(|(set, region)| usize::from(region.part) < wires && !numbers.contains_key(set));
        if has_lost {
            let message = format!(
                "the black box `{name}` has pieces smaller than a unit of the file; what reaches them is not known"
            );
            warnings.push(Problem::warning(message, None));
        }
        let mut pins = Pins::new();
        let mut named = HashSet::new();
        for &(label, region) in &plane.labels {
            let label = &flat.labels[label];
            let Some(&piece) = numbers.get(&firm[region as usize]) else {
                return Err(format!(
                    "the text `{}` of `{name}` is on a piece without a size",
                    label.text
                ));
            };
            if label.use_of == Use::Name {
                let pin = spice_name(&label.text);
                let known = pins.entry(pin.to_lowercase());
                known.or_insert_with(|| (pin, BTreeSet::new())).1.insert(piece);
                named.insert(nets[region as usize]);
            }
        }
        warnings.extend(lost_texts(&flat, &pins, &name));
        let near = plane.near.iter().filter_map(|near| {
            let [one, other] = near.nodes.map(|region| numbers.get(&firm[region as usize]));
            Some([*one?, *other?])
        });
        let near = near.collect();
        let grounds = (0..rules.grounds.len()).map(|at| nets[at]).collect();
        let in_wells = in_wells(&plane, rules, &nets);
        let pins = pins.into_values();
        let pins = pins.map(|(name, pieces)| (name, pieces.into_iter().collect())).collect();
        Ok(Self { name, pieces, pins, named, grounds, near, in_wells, has_lost })
    }
}

/// The texts of a box that are on no wire.
fn lost_texts(flat: &Flat, pins: &Pins, name: &str) -> Vec<Problem> {
    let lost = flat.labels.iter().filter(|label| {
        label.use_of == Use::Name && !pins.contains_key(&spice_name(&label.text).to_lowercase())
    });
    let lost: BTreeSet<&str> = lost.map(|label| &label.text[..]).collect();
    let warning = |text| {
        let message =
            format!("the text `{text}` of the black box `{name}` is on no wire, and so no pin");
        Problem::warning(message, None)
    };
    lost.into_iter().map(warning).collect()
}

/// How long the wires touch the place of each device.
fn touches(plane: &Plane) -> HashMap<u32, BTreeMap<u8, Length>> {
    let mut found: HashMap<u32, BTreeMap<u8, Length>> = HashMap::new();
    for touch in &plane.touches {
        let wires = found.entry(touch.body).or_default();
        let part = plane.regions[touch.wire as usize].part;
        wires.entry(part).or_default().add(touch.length);
    }
    found
}

/// The nets in which a contact or a device is in a well or the substrate.
fn in_wells(plane: &Plane, rules: &Rules, nets: &[u32]) -> HashSet<u32> {
    let is_weak = |region: u32| rules.weak >> plane.regions[region as usize].part & 1 == 1;
    let over = plane.over.iter().filter(|pair| is_weak(pair[1]));
    // A well in another one is not a use.
    let contacts = plane.weak.iter().filter(|pair| pair.iter().any(|&region| !is_weak(region)));
    let mut found: HashSet<u32> = contacts
        .chain(over)
        .flatten()
        .copied()
        .filter(|&region| is_weak(region))
        .map(|region| nets[region as usize])
        .collect();
    for region in &plane.regions {
        let body = usize::from(region.part).checked_sub(rules.wires.len());
        let devices = body.map_or(&[][..], |body| &rules.bodies[body].devices);
        for pin in devices.iter().flat_map(|device| &device.pins) {
            if let Pin::Ground(ground) = pin {
                found.insert(nets[usize::from(*ground)]);
            }
        }
    }
    found
}

impl Boxes {
    /// Looks at each cell that is a black box, and puts a label on each piece of each box.
    pub(crate) fn new(
        layout: &Layout,
        flat: &mut Flat,
        rules: &Rules,
        corners: usize,
    ) -> Result<Self, Vec<Problem>> {
        let (mut cells, mut problems, mut warnings) = (BTreeMap::new(), Vec::new(), Vec::new());
        for number in flat.boxes.iter().map(|placed| placed.cell).collect::<BTreeSet<_>>() {
            match BoxCell::read(layout, number, rules, corners, &mut warnings) {
                Ok(cell) => {
                    problems.extend(name_problem(&cell, &cells, rules));
                    cells.insert(number, cell);
                }
                Err(message) => problems.push(Problem::error(message, None)),
            }
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let count: usize = flat.boxes.iter().map(|placed| cells[&placed.cell].pieces.len()).sum();
        if count > MOST_PIECES {
            let message =
                format!("the black boxes have {count} pieces; at most {MOST_PIECES} can be read");
            return Err(vec![Problem::error(message, None)]);
        }
        let mut count = 0;
        let mut placed = Vec::new();
        let mut labels = Vec::new();
        for place in &flat.boxes {
            placed.push((place.cell, count));
            for piece in &cells[&place.cell].pieces {
                let (at, parts) = (place.place(piece.at), 1 << piece.part);
                labels.push(Label { at, parts, text: String::new(), use_of: Use::Piece(count) });
                count += 1;
            }
        }
        flat.labels.append(&mut labels);
        Ok(Self { cells, placed, count, warnings, corners })
    }

    /// The names, pins and numbers of all sorts of boxes.
    pub(crate) fn list(&self) -> Vec<BlackBox> {
        let list = self.cells.iter().map(|(number, cell)| BlackBox {
            name: cell.name.clone(),
            pins: cell.pins.iter().map(|(pin, _)| pin.clone()).collect(),
            count: self.placed.iter().filter(|(cell, _)| cell == number).count(),
        });
        list.collect()
    }
}

/// Why a cell cannot be a black box with this name.
fn name_problem(cell: &BoxCell, others: &BTreeMap<u32, BoxCell>, rules: &Rules) -> Option<Problem> {
    let name = spice_name(&cell.name);
    let mut devices = rules.bodies.iter().flat_map(|body| &body.devices);
    let message = if devices.any(|device| device.name.eq_ignore_ascii_case(&name)) {
        format!("the black box `{}` has the name of a device of this process", cell.name)
    } else {
        let is_same = |other: &&BoxCell| spice_name(&other.name).eq_ignore_ascii_case(&name);
        let other = others.values().find(is_same)?;
        format!("the black boxes `{}` and `{}` have one name in a netlist", other.name, cell.name)
    };
    Some(Problem::error(message, None))
}
