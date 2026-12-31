//! Names the nets of a plane, measures its devices, and writes both as a netlist.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use crate::flat::Flat;
use crate::gds::Point;
use crate::grid::Plane;
use crate::links::{Length, Sets, side};
use crate::problem::Problem;
use crate::rules::{Device, Limit, Measure, Pin, Quantity, Rules};

/// A device of a layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// What it is, such as `sky130_fd_pr__nfet_01v8`.
    pub model: String,
    /// The numbers of its nets.
    pub nets: Vec<usize>,
    /// Its sizes with their names, in the unit that the rules give.
    pub sizes: Vec<(String, f64)>,
    /// Its lowest corner, in units of the file.
    pub place: [i64; 2],
}

/// The circuit of a layout.
#[derive(Clone, Debug)]
pub struct Extraction {
    /// The name of the cell.
    pub cell: String,
    /// The name of each net.
    pub nets: Vec<String>,
    /// The nets that have a label, which are the pins of the cell.
    pub ports: Vec<usize>,
    /// The devices.
    pub devices: Vec<Found>,
    /// What may be wrong with the layout.
    pub warnings: Vec<Problem>,
}

/// The touching wires of a device, for each region: how long the edge is, and on which sides.
type Ends = BTreeMap<u32, (Length, u8)>;

/// The size of a device in metres and square metres.
#[derive(Clone, Copy)]
struct Shape {
    width: f64,
    length: f64,
    area: f64,
    perimeter: f64,
}

impl Shape {
    const fn get(&self, quantity: Quantity) -> f64 {
        match quantity {
            Quantity::Width => self.width,
            Quantity::Length => self.length,
            Quantity::Area => self.area,
            Quantity::Perimeter => self.perimeter,
        }
    }
}

struct Reader<'a> {
    rules: &'a Rules,
    plane: &'a Plane,
    /// The length of a unit of the file in units of the netlist.
    unit: f64,
    /// The net of each region.
    nets: Vec<u32>,
    problems: Vec<Problem>,
}

/// Turns what lies in a plane into a circuit. `joined` are nets whose pieces will be connected
/// outside the cell.
pub(crate) fn read(
    cell: &str,
    flat: &Flat,
    plane: &Plane,
    rules: &Rules,
    unit: f64,
    joined: &[String],
) -> Result<Extraction, Vec<Problem>> {
    let mut sets = Sets::new(plane.regions.len());
    plane.joined.iter().for_each(|&pair| sets.join(pair));
    join_labels(flat, plane, joined, &mut sets);
    let nets = (0..sets.len() as u32).map(|region| sets.find(region)).collect();
    let unit = unit / rules.unit;
    let mut reader = Reader { rules, plane, unit, nets, problems: Vec::new() };
    let mut devices = reader.devices();
    devices.sort_by(|a, b| {
        (a.place[1], a.place[0], &a.model).cmp(&(b.place[1], b.place[0], &b.model))
    });
    let names = reader.names(flat, &devices);
    let mut problems = reader.problems;
    problems.extend(plane.problems.iter().cloned());
    if problems.iter().any(|problem| problem.severity == ohmic_base::Severity::Error) {
        return Err(problems);
    }
    // Only nets that something is connected to are part of the circuit.
    let mut numbers = HashMap::new();
    let mut nets = Vec::new();
    let mut ports = Vec::new();
    for (&net, (name, is_port)) in &names {
        numbers.insert(net as usize, nets.len());
        if *is_port {
            ports.push(nets.len());
        }
        nets.push(name.clone());
    }
    ports.sort_by(|&a, &b| nets[a].cmp(&nets[b]));
    devices.iter_mut().flat_map(|device| &mut device.nets).for_each(|net| *net = numbers[net]);
    Ok(Extraction { cell: cell.to_owned(), nets, ports, devices, warnings: problems })
}

/// Joins all pieces that have the same label, if the label is one of `joined`.
fn join_labels(flat: &Flat, plane: &Plane, joined: &[String], sets: &mut Sets) {
    let mut first: HashMap<String, u32> = HashMap::new();
    for &(label, region) in &plane.labels {
        let name = flat.labels[label].text.to_lowercase();
        if joined.iter().any(|joined| joined.to_lowercase() == name) {
            sets.join([region, *first.entry(name).or_insert(region)]);
        }
    }
}

/// Collects a list of pairs by their first number.
fn grouped<T>(pairs: impl Iterator<Item = (u32, T)>) -> HashMap<u32, Vec<T>> {
    let mut groups: HashMap<u32, Vec<T>> = HashMap::new();
    pairs.for_each(|(first, second)| groups.entry(first).or_default().push(second));
    groups
}

impl Reader<'_> {
    fn devices(&mut self) -> Vec<Found> {
        let plane = self.plane;
        let first_body = self.rules.wires.len();
        let over = grouped(plane.over.iter().map(|&[body, wire]| (body, wire)));
        let mut ends: HashMap<u32, Ends> = HashMap::new();
        for touch in &plane.touches {
            let end = ends.entry(touch.body).or_default().entry(touch.wire).or_default();
            end.0.add(touch.length);
            end.1 |= touch.sides;
        }
        let mut sizes: HashMap<u32, (i64, Length)> = HashMap::new();
        for &(body, area) in &plane.areas {
            sizes.entry(body).or_default().0 += area;
        }
        for &(body, length) in &plane.outlines {
            sizes.entry(body).or_default().1.add(length);
        }
        let mut found = Vec::new();
        for (at, region) in plane.regions.iter().enumerate() {
            let Some(body) = usize::from(region.part).checked_sub(first_body) else { continue };
            let at = at as u32;
            let nothing = Ends::new();
            let ends = ends.get(&at).unwrap_or(&nothing);
            let over = over.get(&at).map_or(&[][..], Vec::as_slice);
            let size = sizes.get(&at).copied().unwrap_or_default();
            let place = region.place.map(|value| value.div_euclid(2));
            let device = self.device(&self.rules.bodies[body].devices, ends, over, size);
            match device {
                Ok(device) => found.push(Found { place, ..device }),
                Err(message) => self.problems.push(Problem::error(message, Some(place))),
            }
        }
        found
    }

    fn device(
        &self,
        devices: &[Device],
        ends: &Ends,
        over: &[u32],
        (area, outline): (i64, Length),
    ) -> Result<Found, String> {
        let area = area as f64 / 8.0;
        let mut message = String::new();
        for device in devices {
            let of_device = |region: &u32| {
                device.pins.contains(&Pin::Edge(self.plane.regions[*region as usize].part))
            };
            let ends: Vec<(u32, (Length, u8))> = ends
                .iter()
                .filter(|(region, _)| of_device(region))
                .map(|(&at, &end)| (at, end))
                .collect();
            let shape = match device.measure {
                Measure::Edges => between(area, outline, &ends),
                Measure::Rectangle => rectangle(area, outline),
            };
            let shape = Shape {
                width: shape.width * self.unit,
                length: shape.length * self.unit,
                area: area * self.unit * self.unit,
                perimeter: shape.perimeter * self.unit,
            };
            if !device.limits.iter().all(|limit| limit.fits(&shape)) {
                message = format!(
                    "no `{}` or other device here has this size: w={} l={}",
                    device.name,
                    rounded(shape.width),
                    rounded(shape.length)
                );
                continue;
            }
            let nets = self.nets_of(device, &ends, over)?;
            let sizes = device.sizes.iter();
            let sizes = sizes.map(|(name, of)| (name.clone(), rounded(shape.get(*of)))).collect();
            return Ok(Found { model: device.name.clone(), nets, sizes, place: [0, 0] });
        }
        Err(message)
    }

    /// The nets of a device in the order of its pins.
    fn nets_of(
        &self,
        device: &Device,
        ends: &[(u32, (Length, u8))],
        over: &[u32],
    ) -> Result<Vec<usize>, String> {
        let part = |region: u32| self.plane.regions[region as usize].part;
        let name = &device.name;
        let edges = device.pins.iter().filter(|pin| matches!(pin, Pin::Edge(_))).count();
        let mut used = BTreeSet::new();
        let net = |pin: &Pin| {
            let is_end = edges == 2 && matches!(pin, Pin::Edge(_));
            let (wire, regions): (u8, Vec<u32>) = match *pin {
                // The regions begin with the grounds.
                Pin::Ground(ground) => return Ok(self.nets[usize::from(ground)] as usize),
                Pin::Over(wire) => {
                    (wire, over.iter().copied().filter(|&region| part(region) == wire).collect())
                }
                Pin::Edge(wire) => {
                    let of_wire = ends.iter().map(|(region, _)| *region);
                    (wire, of_wire.filter(|&region| part(region) == wire).collect())
                }
            };
            let wire = &self.rules.wires[usize::from(wire)].name;
            let Some(&first) = regions.first() else {
                return Err(format!("a `{name}` has no `{wire}` to connect it to"));
            };
            let first = match regions.len() {
                // Two ends on one wire are its two pieces, or both the only piece.
                _ if is_end && regions.len() == 2 => {
                    let of_pair = regions.iter().find(|&&region| used.insert(region));
                    of_pair.copied().unwrap_or(first)
                }
                _ if is_end && regions.len() > 2 => {
                    let count = regions.len();
                    return Err(format!(
                        "a `{name}` touches {count} pieces of `{wire}` and not two"
                    ));
                }
                _ => first,
            };
            let own = self.nets[first as usize];
            let is_one = is_end || regions.iter().all(|&region| self.nets[region as usize] == own);
            if is_one {
                Ok(own as usize)
            } else {
                Err(format!("a `{name}` is at several nets of `{wire}`"))
            }
        };
        device.pins.iter().map(net).collect()
    }

    /// The nets that devices or labels use, with their names and whether they are pins.
    fn names(&mut self, flat: &Flat, devices: &[Found]) -> BTreeMap<u32, (String, bool)> {
        let mut used: BTreeSet<u32> =
            devices.iter().flat_map(|device| &device.nets).map(|&net| net as u32).collect();
        // Large and small letters are the same in a netlist.
        let mut labels: BTreeMap<u32, BTreeMap<String, &str>> = BTreeMap::new();
        let mut is_placed = vec![false; flat.labels.len()];
        for &(label, region) in &self.plane.labels {
            let net = self.nets[region as usize];
            is_placed[label] = true;
            let text = &flat.labels[label].text[..];
            labels.entry(net).or_default().entry(text.to_lowercase()).or_insert(text);
            used.insert(net);
        }
        for (label, _) in flat.labels.iter().zip(is_placed).filter(|(_, is_placed)| !is_placed) {
            let wire = &self.rules.wires[usize::from(label.wire)].name;
            let message = format!("the label `{}` is not on `{wire}`", label.text);
            self.warn(message, label.at);
        }
        let places = self.places();
        // In the order of their places, which does not depend on how the plane was divided.
        let order = |&net: &u32| (places[&net].1[1], places[&net].1[0], places[&net].0);
        let mut labels: Vec<_> = labels.into_iter().collect();
        labels.sort_by_key(|(net, _)| order(net));
        let mut taken = Names::default();
        let mut names: BTreeMap<u32, (String, bool)> = BTreeMap::new();
        for (net, texts) in labels {
            let name = self.name_of_pin(&texts, places[&net].1, &mut taken);
            names.insert(net, (name, true));
        }
        for (at, ground) in self.rules.grounds.iter().enumerate() {
            let net = self.nets[at];
            if used.contains(&net) {
                names.entry(net).or_insert_with(|| (taken.free(&ground.name), false));
            }
        }
        let mut others: Vec<u32> =
            used.into_iter().filter(|net| !names.contains_key(net)).collect();
        others.sort_by_key(order);
        for net in others {
            let (part, place) = places[&net];
            let [x, y] = place.map(|value| in_name(value.div_euclid(2)));
            let wire = &self.rules.wires[usize::from(part)].name;
            names.insert(net, (taken.free(&format!("{wire}_{x}_{y}")), false));
        }
        names
    }

    /// The name of a net with labels.
    fn name_of_pin(
        &mut self,
        texts: &BTreeMap<String, &str>,
        place: Point,
        taken: &mut Names,
    ) -> String {
        if texts.len() > 1 {
            let all: Vec<_> = texts.values().map(|text| format!("`{text}`")).collect();
            self.warn(format!("{} are one net, a short", all.join(" and ")), place);
        }
        let text = texts.values().next().copied().unwrap_or_default();
        let name = taken.free(text);
        if name != spice_name(text) {
            let message =
                format!("the pieces of `{text}` are not connected; this one is called `{name}`");
            self.warn(message, place);
        }
        name
    }

    fn warn(&mut self, message: String, at: Point) {
        let at = at.map(|value| value.div_euclid(2));
        self.problems.push(Problem::warning(message, Some(at)));
    }

    /// The highest wire of each net, and its lowest corner.
    fn places(&self) -> HashMap<u32, (u8, Point)> {
        let mut places: HashMap<u32, (u8, Point)> = HashMap::new();
        for (region, &net) in self.plane.regions.iter().zip(&self.nets) {
            let key = |(part, [x, y]): (u8, Point)| (u8::MAX - part, y, x);
            let own = (region.part, region.place);
            let place = places.entry(net).or_insert(own);
            if key(own) < key(*place) {
                *place = own;
            }
        }
        places
    }
}

impl Limit {
    fn fits(&self, shape: &Shape) -> bool {
        // Sizes that people write are not exact in binary.
        let value = rounded(shape.get(self.quantity));
        self.least.is_none_or(|least| value >= least)
            && self.below.is_none_or(|below| value < below)
    }
}

/// The width and length of what lies between two ends. The width is half of the edges at them.
/// If there is a single end, on one side only, the width is all of its edge.
fn between(area: f64, outline: Length, ends: &[(u32, (Length, u8))]) -> Shape {
    let touching: f64 = ends.iter().map(|(_, (length, _))| length.value()).sum();
    let has_both = |sides: u8, pair: u8| sides & pair == pair;
    let is_single = match ends {
        [(_, (_, sides))] => {
            !has_both(*sides, side::LEFT | side::RIGHT)
                && !has_both(*sides, side::ABOVE | side::BELOW)
        }
        _ => false,
    };
    let width = if is_single { touching } else { touching / 2.0 };
    let length = if width > 0.0 { area / width } else { 0.0 };
    Shape { width, length, area, perimeter: outline.value() }
}

/// The sides of the rectangle with this area and outline, the shorter one first.
fn rectangle(area: f64, outline: Length) -> Shape {
    let perimeter = outline.value();
    let half = perimeter / 4.0;
    let off = (half * half - area).max(0.0).sqrt();
    Shape { width: half - off, length: half + off, area, perimeter }
}

/// Without the noise of the last digits.
fn rounded(value: f64) -> f64 {
    format!("{value:.6e}").parse().unwrap_or(value)
}

/// A coordinate as a part of a name.
fn in_name(value: i64) -> String {
    if value < 0 { format!("n{}", value.unsigned_abs()) } else { value.to_string() }
}

/// The names of nets so far. Two nets with one name would be a short in the netlist, which knows
/// no difference between large and small letters.
#[derive(Default)]
struct Names(HashSet<String>);

impl Names {
    /// This name, or with a number behind it if another net has it.
    fn free(&mut self, wanted: &str) -> String {
        let wanted = spice_name(wanted);
        let numbered = (2..).map(|count: usize| format!("{wanted}__{count}"));
        std::iter::once(wanted.clone())
            .chain(numbered)
            .find(|name| self.0.insert(name.to_lowercase()))
            .unwrap_or(wanted)
    }
}

/// Spaces would end a name in a netlist, and some signs mean something else there.
fn spice_name(name: &str) -> String {
    name.replace(|letter: char| letter.is_whitespace() || "=(),{}'\"".contains(letter), "_")
}

impl Extraction {
    /// The circuit as a subcircuit of SPICE. `note` stands in its first line.
    pub fn netlist(&self, note: &str) -> String {
        let mut out = format!("* {}\n", note.replace('\n', " "));
        let ports = self.ports.iter().map(|&net| &self.nets[net][..]);
        let mut cell = spice_name(&self.cell);
        // A test cell is often called like its device, but no subcircuit can contain itself.
        while self.devices.iter().any(|device| device.model.eq_ignore_ascii_case(&cell)) {
            cell.push_str("_cell");
        }
        write_line(&mut out, [".subckt", &cell].into_iter().chain(ports));
        for (at, device) in self.devices.iter().enumerate() {
            let [x, y] = device.place.map(in_name);
            let name = format!("X{}_{x}_{y}", at + 1);
            let sizes: Vec<String> =
                device.sizes.iter().map(|(name, value)| format!("{name}={value}")).collect();
            let nets = device.nets.iter().map(|&net| &self.nets[net][..]);
            let sizes = sizes.iter().map(String::as_str);
            write_line(
                &mut out,
                std::iter::once(&name[..]).chain(nets).chain([&device.model[..]]).chain(sizes),
            );
        }
        out.push_str(".ends\n");
        out
    }
}

/// Writes words, and goes on in the next line if they are many.
fn write_line<'a>(out: &mut String, words: impl Iterator<Item = &'a str>) {
    let mut length = 0;
    for word in words {
        if length > 0 && length + word.len() > 120 {
            out.push_str("\n+");
            length = 1;
        }
        let _ = write!(out, "{}{word}", if length == 0 { "" } else { " " });
        length += word.len() + 1;
    }
    out.push('\n');
}
