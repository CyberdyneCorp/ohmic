//! Names the nets of a plane, measures its devices, and writes both as a netlist.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use ohmic_base::Severity;

use crate::boxes::{self, BlackBox, Boxes, Connected};
use crate::flat::{Flat, Label, Use};
use crate::grid::Plane;
use crate::layout::Point;
use crate::lines::{coil, fingers};
use crate::links::{Area, Length, Near, Sets, side};
use crate::parts::{Parts, bits};
use crate::problem::Problem;
use crate::rules::{Complaint, Device, Limit, Mark, Measure, Measured, Pin, Quantity, Rules};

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
    /// Further labels of these nets, which are not the name of any net.
    pub further: Vec<(usize, Vec<String>)>,
    /// The devices, and the black boxes with the name of their cell as the model.
    pub devices: Vec<Found>,
    /// The sorts of black boxes, whose inside was not read.
    pub black_boxes: Vec<BlackBox>,
    /// What the pins of the black boxes do not tell.
    pub unchecked: Vec<String>,
    /// What may be wrong with the layout.
    pub warnings: Vec<Problem>,
}

/// The touching wires of a device, for each region: how long the edge is, and on which sides.
type Ends = BTreeMap<u32, (Length, u8)>;

/// How many places are named for each thing to warn of.
const MOST_PLACES: usize = 5;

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
            Quantity::Count => 1.0,
        }
    }

    /// The same shape, if the sides are given in units of this length.
    fn in_units(&self, unit: f64) -> Self {
        Self {
            width: self.width * unit,
            length: self.length * unit,
            area: self.area * unit * unit,
            perimeter: self.perimeter * unit,
        }
    }
}

/// What a plane says about its regions, by region.
struct Facts {
    /// The wires that touch the place of a device or a zone.
    ends: HashMap<u32, Ends>,
    /// The wires and zones at the place of a device.
    over: HashMap<u32, Vec<u32>>,
    /// Area and outline.
    sizes: HashMap<u32, (Area, Length)>,
    /// The texts that mark it, by number.
    marks: HashMap<u32, Vec<usize>>,
}

impl Facts {
    fn new(flat: &Flat, plane: &Plane) -> Self {
        let mut ends: HashMap<u32, Ends> = HashMap::new();
        for touch in &plane.touches {
            let end = ends.entry(touch.body).or_default().entry(touch.wire).or_default();
            end.0.add(touch.length);
            end.1 |= touch.sides;
        }
        let mut sizes: HashMap<u32, (Area, Length)> = HashMap::new();
        for &(region, area) in &plane.areas {
            let size = sizes.entry(region);
            size.and_modify(|size| size.0.add(area)).or_insert((area, Length::default()));
        }
        for &(region, length) in &plane.outlines {
            sizes.entry(region).and_modify(|size| size.1.add(length));
        }
        let marks =
            plane.labels.iter().filter(|(label, _)| flat.labels[*label].use_of == Use::Mark);
        Self {
            ends,
            over: grouped(plane.over.iter().map(|&[body, other]| (body, other))),
            sizes,
            marks: grouped(marks.map(|&(label, region)| (region, label))),
        }
    }

    fn ends_of(&self, region: u32) -> impl Iterator<Item = (u32, (Length, u8))> {
        self.ends.get(&region).into_iter().flatten().map(|(&at, &end)| (at, end))
    }

    fn over(&self, region: u32) -> &[u32] {
        self.over.get(&region).map_or(&[], Vec::as_slice)
    }

    /// Area in square units, and outline.
    fn size_of(&self, region: u32) -> (f64, Length) {
        let size = self.sizes.get(&region);
        size.map_or((0.0, Length::default()), |(area, outline)| (area.size as f64 / 8.0, *outline))
    }
}

struct Reader<'a> {
    rules: &'a Rules,
    plane: &'a Plane,
    flat: &'a Flat<'a>,
    facts: Facts,
    /// The length of a unit of the file in units of the netlist.
    unit: f64,
    /// The net of each region, and its part of it that holds together without weak wires.
    nets: Vec<u32>,
    firm: Vec<u32>,
    /// The pairs of regions that weak wires connect.
    weak: Vec<[u32; 2]>,
    /// The regions that are pins of devices.
    pins: HashSet<u32>,
    /// Which texts marked a device.
    is_used: Vec<bool>,
    /// The labels of a net that are not its name.
    further: BTreeMap<u32, Vec<String>>,
    problems: Vec<Problem>,
}

/// Turns what lies in a plane into a circuit. `joined` are nets whose pieces will be connected
/// outside the cell.
pub(crate) fn read(
    cell: &str,
    flat: &Flat,
    (plane, boxes): (&Plane, Option<&Boxes>),
    rules: &Rules,
    unit: f64,
    joined: &[String],
) -> Result<Extraction, Vec<Problem>> {
    let mut sets = plane.firm.clone();
    join_labels(flat, plane, joined, &mut sets);
    let firm = sets.all();
    let boxes = match boxes {
        Some(boxes) => Some((boxes, boxes.places(flat, plane, rules)?)),
        None => None,
    };
    let mut weak = plane.weak.clone();
    let mut unchecked = Vec::new();
    if let Some((boxes, places)) = &boxes {
        let used = used_outside(flat, plane);
        let (more, apart) = boxes.contacts(places, plane, rules, (&sets, &firm, &used));
        weak.extend(more);
        unchecked = apart;
    }
    weak.iter().for_each(|&pair| sets.join(pair));
    let nets = sets.all();
    let unit = unit / rules.unit;
    let facts = Facts::new(flat, plane);
    let (is_used, problems) = (vec![false; flat.labels.len()], Vec::new());
    let pins = HashSet::new();
    let further = BTreeMap::new();
    let mut reader = Reader {
        rules,
        plane,
        flat,
        facts,
        unit,
        nets,
        firm,
        weak,
        pins,
        is_used,
        further,
        problems,
    };
    let mut devices = reader.devices();
    let near = boxes.as_ref().map(|boxes| {
        unchecked.extend(reader.boxes(boxes, &mut devices));
        boxes.0.near(&reader.firm, &boxes.1)
    });
    devices.sort_by(|a, b| {
        (a.place[1], a.place[0], &a.model).cmp(&(b.place[1], b.place[0], &b.model))
    });
    let names = reader.names(&devices);
    reader.report_near(&near.unwrap_or_default());
    reader.report_weak();
    let Reader { further, mut problems, .. } = reader;
    problems.extend(plane.problems.iter().cloned());
    if problems.iter().any(|problem| problem.severity == Severity::Error) {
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
    let names: HashSet<String> = nets.iter().map(|name| name.to_lowercase()).collect();
    let further = further.into_iter().filter_map(|(net, mut labels)| {
        labels.retain(|label| !names.contains(&label.to_lowercase()));
        (!labels.is_empty()).then(|| (numbers[&(net as usize)], labels))
    });
    let further = further.collect();
    Ok(Extraction {
        cell: cell.to_owned(),
        nets,
        ports,
        further,
        devices,
        black_boxes: boxes.map(|(boxes, _)| boxes.list()).unwrap_or_default(),
        unchecked,
        warnings: problems,
    })
}

/// The regions outside of black boxes that have a label or are at a device.
fn used_outside(flat: &Flat, plane: &Plane) -> HashSet<u32> {
    let bodies = plane.owned.iter().filter(|(_, is_boxed)| !is_boxed);
    let bodies: HashSet<u32> = bodies.map(|&(body, _)| body).collect();
    let touches = plane.touches.iter().filter(|touch| bodies.contains(&touch.body));
    let labels = plane.labels.iter();
    let labels = labels.filter(|(label, _)| flat.labels[*label].use_of == Use::Name);
    touches.map(|touch| touch.wire).chain(labels.map(|&(_, region)| region)).collect()
}

/// Joins all pieces that have the same label, if the label is one of `joined`.
fn join_labels(flat: &Flat, plane: &Plane, joined: &[String], sets: &mut Sets) {
    let mut first: HashMap<String, u32> = HashMap::new();
    for &(label, region) in &plane.labels {
        let label = &flat.labels[label];
        let name = label.text.to_lowercase();
        if label.use_of == Use::Name && joined.iter().any(|joined| joined.to_lowercase() == name) {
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
    /// The part of a region, as a bit. One that belongs to the wire beside it has none.
    fn part(&self, region: u32) -> Parts {
        let own = 1 << self.plane.regions[region as usize].part;
        let is_rim = self.rules.rims.iter().any(|&[rim, of]| {
            let mut beside = self.facts.ends_of(region);
            rim & own != 0 && beside.any(|(wire, _)| self.drawn(wire) & of != 0)
        });
        if is_rim { 0 } else { own }
    }

    fn drawn(&self, region: u32) -> Parts {
        1 << self.plane.regions[region as usize].part
    }

    fn devices(&mut self) -> Vec<Found> {
        let first_body = self.rules.wires.len();
        let rules = self.rules;
        let (mut found, mut complaints) = (Vec::new(), BTreeMap::new());
        // Whether a place of a device is outside of black boxes, and whether it is in one.
        let mut owners: HashMap<u32, [bool; 2]> = HashMap::new();
        for &(region, is_boxed) in &self.plane.owned {
            owners.entry(region).or_default()[usize::from(is_boxed)] = true;
        }
        for (at, region) in self.plane.regions.iter().enumerate() {
            let body = usize::from(region.part).checked_sub(first_body);
            let Some(body) = body.map(|body| &rules.bodies[body]) else { continue };
            let place = region.place().map(|value| value.div_euclid(2));
            match owners.get(&(at as u32)) {
                Some([false, true]) => continue,
                Some([true, true]) if !body.devices.is_empty() => {
                    let message = "a device goes over the border of a black box";
                    self.problems.push(Problem::error(message, Some(place)));
                    continue;
                }
                _ => {}
            }
            if let Some(complaint) = &body.complaint {
                self.complain(complaint, at as u32, &mut complaints);
            }
            match self.device(&body.devices, at as u32) {
                Ok(device) => found.extend(device.map(|device| Found { place, ..device })),
                Err(message) => self.problems.push(Problem::error(message, Some(place))),
            }
        }
        for (message, places) in complaints {
            self.warn_of_places(message, places);
        }
        found
    }

    /// Adds the black boxes to the devices. Gives what their pins do not tell.
    fn boxes(
        &mut self,
        (boxes, places): &(&Boxes, boxes::Places),
        devices: &mut Vec<Found>,
    ) -> Vec<String> {
        let names = self.labels_of_nets().map(|(_, region)| region);
        let used = names.chain(self.pins.iter().copied()).collect();
        let (plane, rules, nets, firm) = (self.plane, self.rules, &self.nets, &self.firm);
        let found = boxes::Found { plane, nets, firm, used: &used, rules };
        let Connected { pins, problems, unchecked } = boxes.connect(self.flat, &found, places);
        self.problems.extend(boxes.warnings.iter().cloned());
        self.problems.extend(problems);
        for ((at, pins), placed) in pins.into_iter().enumerate().zip(&self.flat.boxes) {
            devices.push(Found {
                model: spice_name(boxes.name_of(at)),
                nets: pins.iter().map(|&pin| self.nets[pin as usize] as usize).collect(),
                sizes: Vec::new(),
                place: self.flat.around_box(placed).low.map(|value| value.div_euclid(2)),
            });
            self.pins.extend(pins);
        }
        unchecked
    }

    /// The labels that name nets, with their regions.
    fn labels_of_nets(&self) -> impl Iterator<Item = (usize, u32)> {
        let labels = self.plane.labels.iter().copied();
        labels.filter(|&(label, _)| self.flat.labels[label].use_of == Use::Name)
    }

    /// Reports a place that is wrong, or keeps it if it is only a warning.
    fn complain<'r>(
        &mut self,
        complaint: &'r Complaint,
        region: u32,
        warnings: &mut BTreeMap<&'r str, Vec<Point>>,
    ) {
        let Complaint { severity, message, unless } = complaint;
        if unless.as_ref().is_some_and(|mark| !self.marks(mark, region).is_empty()) {
            return;
        }
        let place = self.plane.regions[region as usize].place();
        if *severity == Severity::Warning {
            warnings.entry(message).or_default().push(place);
        } else {
            let place = place.map(|value| value.div_euclid(2));
            self.problems.push(Problem::error(message.clone(), Some(place)));
        }
    }

    /// Warns of the first of several places, in an order that does not depend on the tiles.
    fn warn_of_places(&mut self, message: &str, mut places: Vec<Point>) {
        places.sort_unstable_by_key(|&[x, y]| (y, x));
        let count = places.len();
        for (at, &place) in places.iter().enumerate().take(MOST_PLACES) {
            let mut message = message.to_owned();
            if at + 1 == MOST_PLACES && count > MOST_PLACES {
                let _ = write!(message, " ({} more places like this)", count - MOST_PLACES);
            }
            self.warn(message, place);
        }
    }

    /// The first of these devices that fits a region, if there is one.
    fn device(&mut self, devices: &[Device], region: u32) -> Result<Option<Found>, String> {
        let mut reason = None;
        for device in devices {
            if self.facts.ends_of(region).any(|(wire, _)| self.part(wire) & device.unless != 0) {
                continue;
            }
            let is_marked = |mark| !self.marks(mark, region).is_empty();
            if device.unless_mark.as_ref().is_some_and(is_marked) {
                reason = None;
                continue;
            }
            let mut within = self.facts.over(region).iter();
            if device.within != 0 && !within.any(|&at| self.part(at) & device.within != 0) {
                continue;
            }
            if let Some(mark) = &device.mark {
                let marks = self.marks(mark, region);
                if marks.is_empty() {
                    let (name, text) = (&device.name, &mark.text);
                    reason.get_or_insert(format!("a `{name}` has no text `{text}`"));
                    continue;
                }
                marks.into_iter().for_each(|label| self.is_used[label] = true);
            }
            let edges = device.pins.iter().fold(0, |edges, pin| match pin {
                Pin::Edge(wire) => edges | wire,
                _ => edges,
            });
            let ends = self.facts.ends_of(region);
            let ends: Vec<_> = ends.filter(|(wire, _)| self.part(*wire) & edges != 0).collect();
            let (area, outline) = self.facts.size_of(region);
            let shape = match device.measure {
                Measure::Edges => between(area, outline, &ends),
                Measure::Rectangle | Measure::Coil | Measure::Fingers => rectangle(area, outline),
            };
            let shape = shape.in_units(self.unit);
            if !self.fits(device, region, &shape)? {
                reason = Some(format!(
                    "no `{}` or other device here has this size: w={} l={}",
                    device.name,
                    rounded(shape.width),
                    rounded(shape.length)
                ));
                continue;
            }
            let pins = self.pins_of(device, &ends, self.facts.over(region))?;
            let nets = pins.iter().map(|&pin| self.nets[pin as usize] as usize).collect();
            let mut sizes = self.pattern(device, &ends, region)?;
            for (name, measured) in &device.sizes {
                let value = self.measure(device, measured, region, &shape)?;
                let Some(value) = value else {
                    let wire = self.rules.name_of(measured.of);
                    return Err(format!("a `{}` has no `{wire}` to measure", device.name));
                };
                sizes.push((name.clone(), rounded(value)));
            }
            self.pins.extend(pins);
            return Ok(Some(Found { model: device.name.clone(), nets, sizes, place: [0, 0] }));
        }
        reason.map_or(Ok(None), Err)
    }

    /// The sizes of a device that is a pattern of lines.
    fn pattern(
        &self,
        device: &Device,
        ends: &[(u32, (Length, u8))],
        region: u32,
    ) -> Result<Vec<(String, f64)>, String> {
        let Some((area, _)) = self.facts.sizes.get(&region) else { return Ok(Vec::new()) };
        let (flat, around) = (self.flat, area.around());
        let Some(lines) = &device.lines else { return Ok(Vec::new()) };
        let in_units = |length: i64| length as f64 * self.unit;
        let sizes = match device.measure {
            Measure::Edges | Measure::Rectangle => return Ok(Vec::new()),
            Measure::Coil => {
                let side = ends.iter().fold(0, |sides, (_, (_, side))| sides | side);
                coil(flat, lines, around, side).map(|coil| {
                    let [w, s, d] = [coil.width, coil.space, coil.diameter].map(in_units);
                    vec![("w", w), ("s", s), ("d", d), ("nr_r", coil.turns as f64)]
                })
            }
            Measure::Fingers => fingers(flat, lines, around).map(|found| {
                let [w, l] = [found.width, found.length].map(in_units);
                vec![("w", w), ("l", l), ("nx", found.pairs as f64)]
            }),
        };
        let sizes = sizes.ok_or_else(|| {
            format!("a `{}` is not drawn as regularly as its sizes need it", device.name)
        })?;
        Ok(sizes.into_iter().map(|(name, value)| (name.to_owned(), rounded(value))).collect())
    }

    /// The texts that mark the zone around a device. A zone that is open to the outside is none.
    fn marks(&self, mark: &Mark, region: u32) -> Vec<usize> {
        let zones = self.facts.over(region).iter().copied();
        let zones = zones.filter(|&zone| {
            self.part(zone) & mark.zone != 0 && !self.plane.outside.contains(&zone)
        });
        let beside = |zone: u32| self.facts.ends_of(zone).map(|(wire, _)| wire);
        let marked = zones.flat_map(|zone| std::iter::once(zone).chain(beside(zone)));
        let labels = marked.filter_map(|region| self.facts.marks.get(&region)).flatten().copied();
        labels.filter(|&label| mark.fits(&self.flat.labels[label].text)).collect()
    }

    fn fits(&self, device: &Device, region: u32, shape: &Shape) -> Result<bool, String> {
        for limit in &device.limits {
            let value = self.measure(device, &limit.measured, region, shape)?;
            if !value.is_some_and(|value| limit.fits(value)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// A size of a device, or of the pieces of a wire in it, which must all be alike. None if there
    /// are no pieces.
    fn measure(
        &self,
        device: &Device,
        measured: &Measured,
        region: u32,
        shape: &Shape,
    ) -> Result<Option<f64>, String> {
        if measured.of == 0 {
            return Ok(Some(shape.get(measured.quantity)));
        }
        let pieces = self.facts.over(region).iter().copied();
        let pieces: Vec<u32> = pieces.filter(|&at| self.part(at) & measured.of != 0).collect();
        if measured.quantity == Quantity::Count {
            return Ok(Some(pieces.len() as f64));
        }
        let mut sizes = pieces.into_iter().map(|piece| {
            let (area, outline) = self.facts.size_of(piece);
            rectangle(area, outline).in_units(self.unit).get(measured.quantity)
        });
        let Some(first) = sizes.next() else { return Ok(None) };
        if sizes.any(|size| (size - first).abs() > 1e-4 * first.abs()) {
            let wire = self.rules.name_of(measured.of);
            return Err(format!("the pieces of `{wire}` in a `{}` are not alike", device.name));
        }
        Ok(Some(first))
    }

    /// The regions at the pins of a device, in their order.
    fn pins_of(
        &self,
        device: &Device,
        ends: &[(u32, (Length, u8))],
        over: &[u32],
    ) -> Result<Vec<u32>, String> {
        let name = &device.name;
        let mut used = BTreeSet::new();
        let region = |pin: &Pin| {
            let (wire, regions): (Parts, Vec<u32>) = match *pin {
                // The regions begin with the grounds.
                Pin::Ground(ground) => return Ok(u32::from(ground)),
                Pin::Over(wire) => (wire, over.to_vec()),
                Pin::Edge(wire) => (wire, ends.iter().map(|(region, _)| *region).collect()),
            };
            let regions = regions.into_iter().filter(|&region| self.part(region) & wire != 0);
            let regions: Vec<u32> = regions.collect();
            let wire = self.rules.name_of(wire);
            let Some(&first) = regions.first() else {
                return Err(format!("a `{name}` has no `{wire}` to connect it to"));
            };
            // Several pins on one wire are its pieces, or all the only piece.
            let alike = device.pins.iter().filter(|other| *other == pin).count();
            if alike > 1 {
                let count = regions.len();
                if count > alike {
                    return Err(format!(
                        "a `{name}` touches {count} pieces of `{wire}` and not {}",
                        in_words(alike)
                    ));
                }
                let own = regions.into_iter().find(|&region| used.insert(region));
                return Ok(own.unwrap_or(first));
            }
            let own = self.nets[first as usize];
            if regions.iter().all(|&region| self.nets[region as usize] == own) {
                Ok(first)
            } else {
                Err(format!("a `{name}` is at several nets of `{wire}`"))
            }
        };
        device.pins.iter().map(region).collect()
    }

    /// The nets that devices or labels use, with their names and whether they are pins.
    fn names(&mut self, devices: &[Found]) -> BTreeMap<u32, (String, bool)> {
        let mut used: BTreeSet<u32> =
            devices.iter().flat_map(|device| &device.nets).map(|&net| net as u32).collect();
        // Large and small letters are the same in a netlist.
        let mut labels: BTreeMap<u32, BTreeMap<String, &str>> = BTreeMap::new();
        let flat = self.flat;
        let mut is_placed = self.is_used.clone();
        let names: Vec<_> = self.labels_of_nets().collect();
        for (label, region) in names {
            let net = self.nets[region as usize];
            is_placed[label] = true;
            let text = &flat.labels[label].text[..];
            labels.entry(net).or_default().entry(text.to_lowercase()).or_insert(text);
            used.insert(net);
        }
        let is_text = |label: &Label| !matches!(label.use_of, Use::Piece(_));
        let lost = flat.labels.iter().zip(is_placed).filter(|(_, is_placed)| !is_placed);
        for (label, _) in lost.filter(|(label, _)| is_text(label)) {
            let wire = self.rules.name_of(label.parts);
            let message = if label.use_of == Use::Mark {
                format!("the text `{}` marks no device", label.text)
            } else {
                format!("the label `{}` is not on `{wire}`", label.text)
            };
            self.warn(message, label.at);
        }
        let places = self.places(&self.nets);
        // In the order of their places, which does not depend on how the plane was divided.
        let order = |&net: &u32| (places[&net].1[1], places[&net].1[0], places[&net].0);
        let mut labels: Vec<_> = labels.into_iter().collect();
        labels.sort_by_key(|(net, _)| order(net));
        let mut taken = Names::default();
        let mut names: BTreeMap<u32, (String, bool)> = BTreeMap::new();
        for (net, texts) in labels {
            let name = self.name_of_pin(&texts, places[&net].1, &mut taken);
            if texts.len() > 1 {
                let others = texts.values().skip(1).map(|text| spice_name(text)).collect();
                self.further.insert(net, others);
            }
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
            names.insert(net, (taken.free(&self.name_at(places[&net])), false));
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

    /// Warns of wires that touch each other, which may connect them on the chip, but are two nets
    /// here.
    /// Those in a black box are its own matter.
    fn report_near(&mut self, boxed: &HashMap<[u32; 2], Vec<usize>>) {
        let mut seen: BTreeMap<[u8; 2], Vec<Point>> = BTreeMap::new();
        for near in &self.plane.near {
            let [one, other] = near.nodes.map(|region| region as usize);
            if self.nets[one] != self.nets[other] && !self.is_boxed(near, boxed) {
                let mut parts = [one, other].map(|region| self.plane.regions[region].part);
                parts.sort_unstable();
                seen.entry(parts).or_default().push(near.place);
            }
        }
        for (parts, places) in seen {
            let rules = self.rules;
            let [Some(one), Some(other)] =
                parts.map(|part| rules.wires.get(usize::from(part)).map(|wire| &wire.name))
            else {
                continue;
            };
            let mut message = if parts[0] == parts[1] {
                format!("two pieces of `{one}` have only a corner in common")
            } else {
                format!("`{one}` and `{other}` touch without lying over each other")
            };
            message.push_str("; they are not connected here, but may be on the chip");
            self.warn_of_places(&message, places);
        }
    }

    /// Whether two pieces touch inside of a black box.
    fn is_boxed(&self, near: &Near, boxed: &HashMap<[u32; 2], Vec<usize>>) -> bool {
        let mut pair = near.nodes.map(|region| self.firm[region as usize]);
        pair.sort_unstable();
        let boxes = boxed.get(&pair).into_iter().flatten();
        let mut around = boxes.map(|&at| self.flat.around_box(&self.flat.boxes[at]));
        around.any(|around| around.holds(near.place))
    }

    /// Warns of nets that only weak wires hold together, such as the substrate. Pieces that
    /// neither a device nor a label uses carry no current, as most guard rings.
    fn report_weak(&mut self) {
        let is_weak = |region: u32| self.drawn(region) & self.rules.weak != 0;
        let uses = self.labels_of_nets().map(|(_, region)| region).chain(self.pins.iter().copied());
        let uses = uses.filter(|&region| !is_weak(region));
        let used: HashSet<u32> = uses.map(|region| self.firm[region as usize]).collect();
        // For each net the pieces, and the weak wires between them.
        let mut held: BTreeMap<u32, (BTreeSet<u32>, Parts)> = BTreeMap::new();
        for &pair in &self.weak {
            let (pieces, weak) = held.entry(self.nets[pair[0] as usize]).or_default();
            for region in pair {
                let piece = self.firm[region as usize];
                if is_weak(region) {
                    *weak |= self.drawn(region);
                } else if used.contains(&piece) {
                    pieces.insert(piece);
                }
            }
        }
        held.retain(|_, (pieces, _)| pieces.len() > 1);
        if held.is_empty() {
            return;
        }
        let places = self.places(&self.firm);
        let mut found = Vec::new();
        for (pieces, weak) in held.into_values() {
            let mut pieces: Vec<(u8, Point)> = pieces.iter().map(|piece| places[piece]).collect();
            pieces.sort_unstable_by_key(|&(_, [x, y])| (y, x));
            let weak: Vec<_> = bits(weak).map(|part| self.rules.name_of(1 << part)).collect();
            let mut names: Vec<_> = pieces
                .iter()
                .take(MOST_PLACES)
                .map(|&at| format!("`{}`", self.name_at(at)))
                .collect();
            if pieces.len() > MOST_PLACES {
                names.push(format!("{} more", pieces.len() - MOST_PLACES));
            }
            let message = format!(
                "the pieces {} of a net are connected only through `{}`, with a high resistance",
                names.join(", "),
                weak.join("` and `")
            );
            found.push((pieces[0].1, message));
        }
        found.sort_unstable_by_key(|&([x, y], _)| (y, x));
        found.into_iter().for_each(|(place, message)| self.warn(message, place));
    }

    /// The name of a net without a label, from its highest wire and the lowest corner of it.
    fn name_at(&self, (part, place): (u8, Point)) -> String {
        let [x, y] = place.map(|value| in_name(value.div_euclid(2)));
        format!("{}_{x}_{y}", self.rules.wires[usize::from(part)].name)
    }

    fn warn(&mut self, message: String, at: Point) {
        let at = at.map(|value| value.div_euclid(2));
        self.problems.push(Problem::warning(message, Some(at)));
    }

    /// The highest wire of each net, and its lowest corner.
    fn places(&self, nets: &[u32]) -> HashMap<u32, (u8, Point)> {
        let mut places: HashMap<u32, (u8, Point)> = HashMap::new();
        for (region, &net) in self.plane.regions.iter().zip(nets) {
            let key = |(part, [x, y]): (u8, Point)| (u8::MAX - part, y, x);
            let own = (region.part, region.place());
            let place = places.entry(net).or_insert(own);
            if key(own) < key(*place) {
                *place = own;
            }
        }
        places
    }
}

impl Limit {
    fn fits(&self, value: f64) -> bool {
        // Sizes that people write are not exact in binary.
        let value = rounded(value);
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

/// Small numbers as words.
fn in_words(count: usize) -> String {
    match count {
        2 => "two".into(),
        3 => "three".into(),
        _ => count.to_string(),
    }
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

/// The name that something in a layout has in a netlist. Spaces would end it there, and some signs mean
/// something else.
#[must_use]
pub fn spice_name(name: &str) -> String {
    name.replace(|letter: char| letter.is_whitespace() || "=(),{}'\"".contains(letter), "_")
}

impl Extraction {
    /// What the circuit does not show: the inside of the black boxes, and what their pins do not tell.
    #[must_use]
    pub fn not_checked(&self) -> Vec<String> {
        let inside = self.black_boxes.iter().map(|cell| format!("the inside of `{}`", cell.name));
        self.unchecked.iter().cloned().chain(inside).collect()
    }

    /// The names of the black boxes in the netlist.
    pub fn devices_of_boxes(&self) -> impl Iterator<Item = String> {
        self.black_boxes.iter().map(|black_box| spice_name(&black_box.name))
    }

    /// The name of the subcircuit in the netlist.
    pub fn subcircuit(&self) -> String {
        let mut cell = spice_name(&self.cell);
        // A test cell is often called like its device, but no subcircuit can contain itself.
        while self.devices.iter().any(|device| device.model.eq_ignore_ascii_case(&cell)) {
            cell.push_str("_cell");
        }
        cell
    }

    /// The circuit as a subcircuit of SPICE. `note` stands in its first line.
    pub fn netlist(&self, note: &str) -> String {
        let mut out = format!("* {}\n", note.replace('\n', " "));
        let ports = self.ports.iter().map(|&net| &self.nets[net][..]);
        let cell = self.subcircuit();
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
        for BlackBox { name, pins, count } in &self.black_boxes {
            let times = if *count == 1 { "once".to_owned() } else { format!("{count} times") };
            let _ = writeln!(out, "* A black box, there {times}. Its inside was not read.");
            let name = spice_name(name);
            write_line(
                &mut out,
                [".subckt", &name].into_iter().chain(pins.iter().map(|pin| &pin[..])),
            );
            out.push_str(".ends\n");
        }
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
