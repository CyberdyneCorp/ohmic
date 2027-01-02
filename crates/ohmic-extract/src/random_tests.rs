//! Random layouts, checked by a program that is too simple to be wrong: it cuts the plane into
//! small triangles and floods them.

mod boxes;

use std::collections::{BTreeMap, BTreeSet};

use ohmic_base::{Severity, SourceId};
use rayon::prelude::*;

use crate::layout::{Cell, LayerNumber, Layout, Point, Reference};
use crate::links::{Sets, side};
use crate::rules::{Pin, Rules};
use crate::{Extraction, Options, Problem, extract_in_tiles};

const RULES: &str = "
unit 1u
layer active 1/0
layer poly_d 2/0
layer nwell 3/0
layer cont 4/0
layer metal 5/0
layer deep 6/0
layer tap_d 7/0
layer top_d 8/0
wire bulk = !nwell
wire well = nwell
wire sd = active & !poly_d & !tap_d
wire tap = active & !poly_d & tap_d
wire poly = poly_d
wire ct = cont
wire met = metal
wire top = top_d
ground bulk SUB = !nwell & !deep
join tap bulk well
join ct sd tap poly met
abut sd tap
device nch transistor = active & poly_d & !nwell pins edge:sd poly edge:sd bulk
device pch transistor = active & poly_d & nwell pins edge:sd poly edge:sd well
device cap capacitor = top_d & metal pins top met
";

/// Shapes lie between 0 and this.
const SIDE: i64 = 14;
/// The plane goes on for this much on every side.
const MARGIN: i64 = 2;
const WIDTH: i64 = SIDE + 2 * MARGIN;

struct Random(u64);

impl Random {
    fn below(&mut self, limit: i64) -> i64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
        ((self.0 >> 33) % limit as u64) as i64
    }
}

/// A shape inside a square of `side`: a rectangle, one with cut corners, a triangle or an angle.
fn shape(random: &mut Random, side: i64) -> Vec<Point> {
    let [x, y] = [0; 2].map(|_: i64| random.below(side - 1));
    let [w, h] = [x, y].map(|low| 1 + random.below((side - low).min(7)));
    let (right, top) = (x + w, y + h);
    let mut points = match random.below(6) {
        0 | 1 => {
            let cut = random.below(w.min(h) / 2 + 1);
            let mut points = vec![
                [x + cut, y],
                [right - cut, y],
                [right, y + cut],
                [right, top - cut],
                [right - cut, top],
                [x + cut, top],
                [x, top - cut],
                [x, y + cut],
            ];
            points.dedup();
            points
        }
        2 => {
            let size = w.min(h);
            vec![[x, y], [x + size, y], [x, y + size]]
        }
        3 if w > 1 && h > 1 => {
            let [inner, step] = [1 + random.below(w - 1), 1 + random.below(h - 1)];
            vec![
                [x, y],
                [right, y],
                [right, y + step],
                [x + inner, y + step],
                [x + inner, top],
                [x, top],
            ]
        }
        _ => vec![[x, y], [right, y], [right, top], [x, top]],
    };
    if random.below(2) == 0 {
        points.reverse();
    }
    points
}

#[derive(Clone, Debug)]
struct Polygon {
    layer: LayerNumber,
    points: Vec<Point>,
}

/// A cell with these shapes, twice as large.
fn cell(name: &str, polygons: &[Polygon]) -> Cell {
    let mut cell = Cell::default();
    name.clone_into(&mut cell.name);
    for polygon in polygons {
        let points: Vec<Point> =
            polygon.points.iter().map(|point| point.map(|value| 2 * value)).collect();
        cell.draw(polygon.layer, &points).unwrap();
    }
    cell
}

/// A layout with some shapes in its cell and some in another one, and all shapes in one plane.
/// The layout is twice as large, so that slanted edges cross at whole units.
fn layout(random: &mut Random) -> (Layout, Vec<Polygon>) {
    let mut polygons = |count: i64, side: i64| -> Vec<Polygon> {
        (0..count)
            .map(|_| {
                let layer = [1, 1, 2, 2, 2, 3, 4, 4, 5, 5, 6, 7, 8][random.below(13) as usize];
                Polygon { layer: (layer, 0), points: shape(random, side) }
            })
            .collect()
    };
    let [own, inner] = [polygons(9, SIDE), polygons(4, 6)];
    let mirrored = random.below(2) == 0;
    let quarters = random.below(4);
    let at = [0; 2].map(|_: i64| 6 + random.below(SIDE - 11));
    let place = |[x, y]: Point| {
        let mut place = if mirrored { [x, -y] } else { [x, y] };
        for _ in 0..quarters {
            place = [-place[1], place[0]];
        }
        [place[0] + at[0], place[1] + at[1]]
    };
    let mut all = own.clone();
    all.extend(inner.iter().map(|polygon| Polygon {
        layer: polygon.layer,
        points: polygon.points.iter().map(|&point| place(point)).collect(),
    }));
    let at = at.map(|value| 2 * value);
    let mut layout = Layout::empty();
    layout.unit = 1e-6;
    let mut top = cell("top", &own);
    top.references.push(Reference {
        cell: layout.number("inner"),
        mirrored,
        scale: 1.0,
        angle: 90.0 * quarters as f64,
        at,
        grid: None,
    });
    layout.define(top).unwrap();
    layout.define(cell("inner", &inner)).unwrap();
    (layout, all)
}

/// Six times the middle of a triangle. Each unit square has four, which meet in its centre.
fn middle(triangle: usize) -> Point {
    let (square, corner) = (triangle as i64 / 4, triangle % 4);
    let [x, y] = [square % WIDTH - MARGIN, square / WIDTH - MARGIN];
    let [dx, dy] = [[3, 1], [5, 3], [3, 5], [1, 3]][corner];
    [6 * x + dx, 6 * y + dy]
}

/// The lowest corner of a triangle, the left one of two, as `[y, x]` in units of the layout.
fn lowest(triangle: usize) -> Point {
    let [x, y] = middle(triangle).map(|value| 2 * value.div_euclid(6));
    match triangle % 4 {
        0 | 3 => [y, x],
        1 => [y, x + 2],
        _ => [y + 1, x + 1],
    }
}

fn holds(points: &[Point], [x, y]: Point) -> bool {
    let mut is_inside = false;
    for (at, from) in points.iter().enumerate() {
        let to = points[(at + 1) % points.len()];
        let ([ax, ay], [bx, by]) = (from.map(|value| 6 * value), to.map(|value| 6 * value));
        if (ay > y) != (by > y) {
            let slope = (bx - ax) * (by - ay).signum();
            let height = (y - ay) * (by - ay).signum();
            is_inside ^= (x - ax) * (by - ay).abs() < slope * height * (by - ay).signum();
        }
    }
    is_inside
}

/// Two triangles with a common edge, its length, and where the second lies.
fn neighbours() -> Vec<(usize, usize, f64, [u8; 2])> {
    let mut found = Vec::new();
    for square in 0..(WIDTH * WIDTH) as usize {
        let [bottom, right, top, left] = [0, 1, 2, 3].map(|corner| 4 * square + corner);
        for (one, other) in [(left, bottom), (left, top), (bottom, right), (top, right)] {
            found.push((one, other, 0.5f64.sqrt(), [side::RIGHT, side::LEFT]));
        }
        if (square as i64 + 1) % WIDTH != 0 {
            found.push((right, 4 * (square + 1) + 3, 1.0, [side::RIGHT, side::LEFT]));
        }
        if (square as i64) < WIDTH * (WIDTH - 1) {
            let above = 4 * (square + WIDTH as usize);
            found.push((top, above, 1.0, [side::ABOVE, side::BELOW]));
        }
    }
    found
}

/// The place, model and nets of each device, with its width and length.
type Devices = BTreeMap<String, [f64; 2]>;

/// Names without the number that tells apart nets whose lowest corners are at one point, but with
/// a word if both ends of a transistor are one net.
fn written(place: Point, model: &str, nets: &[String], is_one: bool) -> String {
    let mut names: Vec<_> =
        nets.iter().map(|net| net.split("__").next().unwrap_or_default()).collect();
    if model != "cap" && names[0] > names[2] {
        names.swap(0, 2);
    }
    format!("{place:?} {model} {}{}", names.join(" "), if is_one { " joined" } else { "" })
}

/// The triangles of a layout, and what is connected.
struct Flood<'a> {
    rules: &'a Rules,
    /// How many wires and places of devices there are.
    parts: usize,
    /// For each triangle, whether it has each of them, and at the end whether it is ground.
    has: Vec<Vec<bool>>,
    near: Vec<(usize, usize, f64, [u8; 2])>,
    /// Pieces of one part that touch are one.
    pieces: Sets,
    nets: Sets,
    /// The highest wire of each net, and its lowest corner.
    names: BTreeMap<u32, (usize, Point)>,
}

impl<'a> Flood<'a> {
    fn new(shapes: &[Polygon], rules: &'a Rules) -> Self {
        let count = 4 * (WIDTH * WIDTH) as usize;
        let parts = rules.wires.len() + rules.bodies.len();
        let has = (0..count).map(|triangle| {
            let at = middle(triangle);
            let covering = shapes.iter().filter(|shape| holds(&shape.points, at));
            let drawn = covering.fold(0, |drawn, shape| drawn | rules.layers[&shape.layer]);
            let wires = rules.wires.iter().map(|wire| &wire.place);
            let bodies = rules.bodies.iter().map(|body| &body.place);
            let places = wires.chain(bodies).chain([&rules.grounds[0].place]);
            places.map(|place| place.holds(drawn)).collect()
        });
        let sets = Sets::new(count * parts);
        let (has, near, names) = (has.collect(), neighbours(), BTreeMap::new());
        let mut flood = Self { rules, parts, has, near, pieces: sets.clone(), nets: sets, names };
        flood.connect();
        flood.name();
        flood
    }

    fn node(&self, triangle: usize, part: usize) -> u32 {
        (triangle * self.parts + part) as u32
    }

    fn connect(&mut self) {
        for &(one, other, ..) in &self.near {
            for part in 0..self.parts {
                if self.has[one][part] && self.has[other][part] {
                    self.pieces.join([self.node(one, part), self.node(other, part)]);
                }
            }
        }
        self.nets = self.pieces.clone();
        for (triangle, has) in self.has.iter().enumerate() {
            if has[self.parts] {
                self.nets.join([0, self.node(triangle, 0)]);
            }
            for pair in self.rules.joins.iter().map(|pair| pair.map(usize::from)) {
                if has[pair[0]] && has[pair[1]] {
                    self.nets.join(pair.map(|part| self.node(triangle, part)));
                }
            }
        }
        for [a, b] in self.rules.abuts.iter().map(|pair| pair.map(usize::from)) {
            for &(one, other, ..) in &self.near {
                for (one, other) in [(one, other), (other, one)] {
                    if self.has[one][a] && self.has[other][b] {
                        self.nets.join([self.node(one, a), self.node(other, b)]);
                    }
                }
            }
        }
    }

    fn name(&mut self) {
        for (triangle, has) in self.has.iter().enumerate() {
            for part in (0..self.rules.wires.len()).filter(|&part| has[part]) {
                let net = self.nets.find(self.node(triangle, part));
                let name = self.names.entry(net).or_insert((part, [i64::MAX; 2]));
                if part > name.0 {
                    *name = (part, [i64::MAX; 2]);
                }
                if part == name.0 {
                    name.1 = name.1.min(lowest(triangle));
                }
            }
        }
    }

    /// The triangles of each device, with the number of its part.
    fn bodies(&mut self) -> Vec<(usize, Vec<usize>)> {
        let mut bodies: BTreeMap<u32, (usize, Vec<usize>)> = BTreeMap::new();
        for (triangle, has) in self.has.iter().enumerate() {
            for part in (self.rules.wires.len()..self.parts).filter(|&part| has[part]) {
                let body = self.pieces.find(self.node(triangle, part));
                bodies.entry(body).or_insert((part, Vec::new())).1.push(triangle);
            }
        }
        bodies.into_values().collect()
    }

    fn net(&mut self, node: u32) -> (u32, String) {
        let net = self.nets.find(node);
        if net == self.nets.find(0) {
            return (net, "SUB".into());
        }
        let (part, [y, x]) = self.names[&net];
        (net, format!("{}_{x}_{y}", self.rules.wires[part].name))
    }

    /// A device with its sizes, or its place if it cannot work.
    fn device(&mut self, part: usize, triangles: &[usize]) -> Result<(String, [f64; 2]), Point> {
        let device = &self.rules.bodies[part - self.rules.wires.len()].devices[0];
        let inside: BTreeSet<usize> = triangles.iter().copied().collect();
        let [y, x] = triangles.iter().map(|&triangle| lowest(triangle)).min().unwrap();
        let end = device.pins.iter().find_map(|pin| match pin {
            Pin::Edge(wire) => Some(wire.trailing_zeros() as usize),
            _ => None,
        });
        let (mut perimeter, mut touching) = (0.0, 0.0);
        let mut ends: BTreeMap<u32, u8> = BTreeMap::new();
        for &(one, other, length, sides) in &self.near {
            let (there, side) = match (inside.contains(&one), inside.contains(&other)) {
                (true, false) => (other, sides[0]),
                (false, true) => (one, sides[1]),
                _ => continue,
            };
            perimeter += length;
            if let Some(end) = end.filter(|&end| self.has[there][end]) {
                touching += length;
                *ends.entry(self.pieces.find(self.node(there, end))).or_default() |= side;
            }
        }
        let area = triangles.len() as f64 / 4.0;
        let sizes = if end.is_some() {
            if !(1..=2).contains(&ends.len()) {
                return Err([x, y]);
            }
            let across = [side::LEFT | side::RIGHT, side::BELOW | side::ABOVE];
            let is_across = ends.values().any(|sides| across.iter().any(|a| sides & a == *a));
            let w = if ends.len() == 1 && !is_across { touching } else { touching / 2.0 };
            [w, area / w]
        } else {
            let half: f64 = perimeter / 4.0;
            let off = (half * half - area).max(0.0).sqrt();
            [half - off, half + off]
        };
        let ends: Vec<u32> = ends.into_keys().collect();
        let mut next = ends.iter().cycle();
        let pins = device.pins.iter().map(|pin| match pin {
            Pin::Over(wire) => self.node(triangles[0], wire.trailing_zeros() as usize),
            _ => *next.next().unwrap(),
        });
        let pins: Vec<u32> = pins.collect();
        let nets: Vec<(u32, String)> = pins.into_iter().map(|pin| self.net(pin)).collect();
        let is_one = end.is_some() && nets[0].0 == nets[2].0;
        let nets: Vec<String> = nets.into_iter().map(|(_, name)| name).collect();
        Ok((written([x, y], &device.name, &nets, is_one), sizes.map(|size| 2.0 * size)))
    }
}

/// Two wires that touch in a point or along an edge but are two nets, by the numbers of both, with
/// the lowest places where pieces of them do.
type Near = BTreeMap<[usize; 2], Vec<Point>>;

impl Flood<'_> {
    fn touching(&mut self) -> Near {
        let mut around: BTreeMap<Point, Vec<usize>> = BTreeMap::new();
        for triangle in 0..self.has.len() {
            let [x, y] = middle(triangle).map(|value| 2 * value.div_euclid(6));
            let corners = [[x, y], [x + 2, y], [x + 2, y + 2], [x, y + 2]];
            let side = triangle % 4;
            for [x, y] in [corners[side], corners[(side + 1) % 4], [x + 1, y + 1]] {
                around.entry([y, x]).or_default().push(triangle);
            }
        }
        let wires = self.rules.wires.len();
        let mut pairs: Vec<[usize; 2]> = (0..wires).map(|wire| [wire, wire]).collect();
        pairs.extend(self.rules.joins.iter().map(|pair| pair.map(usize::from)));
        let mut places: BTreeMap<[u32; 2], ([usize; 2], Point)> = BTreeMap::new();
        for (place, triangles) in around {
            for (&one, &other) in
                triangles.iter().flat_map(|a| triangles.iter().map(move |b| (a, b)))
            {
                for &[a, b] in
                    pairs.iter().filter(|[a, b]| self.has[one][*a] && self.has[other][*b])
                {
                    let nodes = [self.node(one, a), self.node(other, b)];
                    if self.nets.find(nodes[0]) != self.nets.find(nodes[1]) {
                        let mut pieces = nodes.map(|node| self.pieces.find(node));
                        pieces.sort_unstable();
                        places.entry(pieces).or_insert(([a.min(b), a.max(b)], place));
                    }
                }
            }
        }
        let mut near = Near::new();
        for (parts, place) in places.into_values() {
            near.entry(parts).or_default().push(place);
        }
        near.values_mut().for_each(|places| {
            places.sort_unstable();
            places.truncate(5);
        });
        near
    }
}

/// The devices of a layout, or the places of those that cannot work, and what only touches.
fn flooded(shapes: &[Polygon], rules: &Rules) -> (Result<Devices, BTreeSet<Point>>, Near) {
    let mut flood = Flood::new(shapes, rules);
    let (mut found, mut bad) = (Devices::new(), BTreeSet::new());
    for (part, triangles) in flood.bodies() {
        match flood.device(part, &triangles) {
            Ok((device, sizes)) => {
                found.insert(device, sizes);
            }
            Err(place) => {
                bad.insert(place);
            }
        }
    }
    (if bad.is_empty() { Ok(found) } else { Err(bad) }, flood.touching())
}

/// The places that the warnings about wires name.
fn near(problems: &[Problem], rules: &Rules) -> Near {
    let mut near = Near::new();
    for problem in problems {
        let wires: Vec<usize> = problem
            .message
            .split('`')
            .skip(1)
            .step_by(2)
            .filter_map(|name| rules.wires.iter().position(|wire| wire.name == name))
            .collect();
        let is_near = problem.message.contains("not connected here");
        if let Some(([one, ..], other)) =
            wires.first_chunk::<1>().zip(wires.last()).filter(|_| is_near)
        {
            near.entry([*one, *other]).or_default().push(place_of(problem));
        }
    }
    near
}

/// What the warnings about nets say that only a weak wire holds together.
fn soft(layout: &Layout, rules: &Rules, tile: usize) -> Vec<String> {
    let found = extract_in_tiles(layout, rules, &Options::default(), tile);
    let problems = found.map_or_else(|problems| problems, |found| found.warnings);
    let messages = problems.into_iter().map(|problem| problem.message);
    messages.filter(|message| message.contains("connected only through")).collect()
}

/// As `[y, x]`.
fn place_of(problem: &Problem) -> Point {
    let [x, y] = problem.place.unwrap().map(|value| value.round() as i64);
    [y, x]
}

fn extracted(
    layout: &Layout,
    rules: &Rules,
    tile: usize,
) -> (Result<Devices, BTreeSet<Point>>, Near) {
    match extract_in_tiles(layout, rules, &Options::default(), tile) {
        Ok(found) => (Ok(devices(&found)), near(&found.warnings, rules)),
        Err(problems) => {
            let errors = problems.iter().filter(|problem| problem.severity == Severity::Error);
            let places = errors.map(place_of).map(|[y, x]| [x, y]).collect();
            (Err(places), near(&problems, rules))
        }
    }
}

fn devices(found: &Extraction) -> Devices {
    let devices = found.devices.iter().map(|device| {
        let nets = device.nets.iter().map(|&net| found.nets[net].replace('n', "-"));
        let nets: Vec<String> = nets.collect();
        let is_one = nets.len() == 4 && device.nets[0] == device.nets[2];
        let sizes = [0, 1].map(|at: usize| device.sizes[at].1);
        (written(device.place, &device.model, &nets, is_one), sizes)
    });
    devices.collect()
}

fn are_alike(found: &Devices, wanted: &Devices) -> bool {
    let is_near = |a: f64, b: f64| (a - b).abs() <= 1e-5 * a.max(b);
    found.len() == wanted.len()
        && found.iter().zip(wanted).all(|((own, sizes), (other, others))| {
            own == other && sizes.iter().zip(others).all(|(&a, &b)| is_near(a, b))
        })
}

#[test]
fn nets_that_only_weak_wires_hold_together_do_not_depend_on_the_tiles() {
    // Wells alone seldom join two pieces that devices use.
    let rules = format!("{RULES}weak bulk well met ct\n");
    let rules = Rules::read(SourceId(0), &rules, &[]).unwrap();
    let count = |seed| {
        let (layout, _) = layout(&mut Random(seed));
        let whole = soft(&layout, &rules, 1000);
        for tile in [1, 4, 15] {
            assert_eq!(soft(&layout, &rules, tile), whole, "seed {seed}, tiles of {tile}");
        }
        whole.len()
    };
    let all: usize = (0..2000u64).into_par_iter().map(count).sum();
    assert!(all > 20, "{all}");
}

/// Checks the layout of a seed. Gives how many devices it has, if all can work, and how many wires
/// only touch.
fn check(seed: u64, rules: &Rules) -> (Option<usize>, usize) {
    let (layout, shapes) = layout(&mut Random(seed));
    let (wanted, touching) = flooded(&shapes, rules);
    for tile in [1, 4, 15, 1000] {
        let (found, near) = extracted(&layout, rules, tile);
        let is_same = match (&found, &wanted) {
            (Ok(found), Ok(wanted)) => are_alike(found, wanted),
            _ => found == wanted,
        };
        assert_eq!(near, touching, "seed {seed}, tiles of {tile}: {shapes:?}");
        assert!(is_same, "seed {seed}, tiles of {tile}: {found:?} {wanted:?} {shapes:?}");
    }
    (wanted.ok().map(|found| found.len()), touching.values().map(Vec::len).sum())
}

#[test]
fn random_layouts_have_the_devices_that_small_triangles_show() {
    let rules = Rules::read(SourceId(0), RULES, &[]).unwrap();
    let all: Vec<_> = (0..500u64).into_par_iter().map(|seed| check(seed, &rules)).collect();
    // The random shapes are not all alike.
    let whole = all.iter().filter(|(devices, _)| devices.is_some()).count();
    let devices: usize = all.iter().filter_map(|(devices, _)| *devices).sum();
    let points: usize = all.iter().map(|(_, points)| points).sum();
    assert!(whole > 300 && whole < 470 && devices > 300, "{whole} {devices}");
    assert!(points > 500, "{points}");
}
