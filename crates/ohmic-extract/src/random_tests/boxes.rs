//! Random layouts with black boxes. The circuit around the boxes, with the circuit of each box put
//! in its place, has to be that of the whole layout.

use std::collections::BTreeMap;

use ohmic_base::SourceId;
use rayon::prelude::*;

use super::{Polygon, RULES, Random, SIDE, cell, shape};
use crate::layout::{Layout, Point, Reference, Text};
use crate::links::Sets;
use crate::rules::Rules;
use crate::{Extraction, Options, Problem, extract_in_tiles};

const LABELS: &str = "
weak bulk well
label met 5/1
label poly 2/1
label sd 1/1
label bulk 9/1
label well 3/1
";

/// The pins of devices, each with the place of its device, its number and a number for its net.
type Pins = BTreeMap<(Point, String, usize), usize>;

struct Place {
    mirrored: bool,
    quarters: i64,
    at: Point,
}

impl Place {
    fn of(&self, [x, y]: Point) -> Point {
        let mut place = if self.mirrored { [x, -y] } else { [x, y] };
        for _ in 0..self.quarters {
            place = [-place[1], place[0]];
        }
        [place[0] + self.at[0], place[1] + self.at[1]]
    }
}

/// A layout with two copies of a cell, and for each a layout with this copy alone and its lowest
/// corner.
fn layouts(random: &mut Random) -> (Layout, Vec<Layout>, Vec<Point>) {
    let mut polygons = |count: i64, side: i64| -> Vec<Polygon> {
        let draw = |_| {
            let layer = [1, 1, 2, 2, 2, 3, 4, 4, 5, 5, 7, 8][random.below(12) as usize];
            let points = shape(random, side).into_iter().map(|at| at.map(|value| 2 * value));
            Polygon { layer: (layer, 0), points: points.collect() }
        };
        (0..count).map(draw).collect()
    };
    let [own, inner] = [polygons(5, SIDE), polygons(7, 8)];
    let reach = |axis: usize| {
        let values = || inner.iter().flat_map(|polygon| &polygon.points).map(|at| 2 * at[axis]);
        values().min().unwrap()..=values().max().unwrap()
    };
    let names = ["a", "b", "c", "d", "e", "f"];
    let texts: Vec<Text> = names
        .iter()
        .map(|name| Text {
            layer: [(5, 1), (2, 1), (1, 1), (9, 1), (3, 1)][random.below(5) as usize],
            // On no edge, as these are at multiples of four or slanted.
            at: [1, 2].map(|off| off + 4 * random.below(8)),
            text: (*name).to_owned(),
        })
        // The plane ends with its last shape.
        .filter(|text| (0..2).all(|axis| reach(axis).contains(&text.at[axis])))
        .collect();
    let places = [0, 1].map(|_| Place {
        mirrored: random.below(2) == 0,
        quarters: random.below(4),
        at: [0; 2].map(|_: i64| 4 * (random.below(20) - 3)),
    });
    let layout = |shapes: &[Polygon], places: &[Place], labels: &dyn Fn(&Place) -> Vec<Text>| {
        let mut layout = Layout::empty();
        layout.unit = 1e-6;
        let mut top = cell("top", shapes);
        for place in places {
            top.references.push(Reference {
                cell: layout.number("inner"),
                mirrored: place.mirrored,
                scale: 1.0,
                angle: 90.0 * place.quarters as f64,
                at: place.at,
                grid: None,
            });
            top.texts.extend(labels(place));
        }
        layout.define(top).unwrap();
        let mut black_box = cell("inner", &inner);
        black_box.texts.clone_from(&texts);
        layout.define(black_box).unwrap();
        layout
    };
    let moved = |place: &Place| {
        texts.iter().map(|text| Text { at: place.of(text.at), ..text.clone() }).collect()
    };
    let alone = places.chunks(1).map(|place| layout(&[], place, &moved)).collect();
    let points = || inner.iter().flat_map(|polygon| &polygon.points);
    let corner = |place: &Place| {
        let points = points().map(|point| place.of(point.map(|value| 2 * value)));
        points.reduce(|[a, b], [x, y]| [a.min(x), b.min(y)]).unwrap()
    };
    let corners = places.iter().map(corner).collect();
    (layout(&own, &places, &|_| Vec::new()), alone, corners)
}

fn found(layout: &Layout, rules: &Rules, boxes: &[&str]) -> Result<Extraction, Vec<Problem>> {
    let black_boxes = boxes.iter().map(|&name| name.to_owned()).collect();
    extract_in_tiles(layout, rules, &Options { black_boxes, ..Options::default() }, 15)
}

/// The pins of all devices but the black boxes. The nets have numbers from `first` on.
fn pins(found: &Extraction, first: usize, sets: &mut Sets, pins: &mut Pins) {
    for device in found.devices.iter().filter(|device| device.model != "inner") {
        for (pin, net) in device.nets.iter().enumerate() {
            let key = (device.place, device.model.clone(), pin);
            let net = sets.find((first + net) as u32) as usize;
            pins.insert(key, net);
        }
    }
}

/// The circuit around the boxes with the circuits of the boxes.
fn assembled(around: &Extraction, alone: &[Extraction], places: &[Point]) -> Pins {
    let all = around.nets.len() + alone.iter().map(|inner| inner.nets.len()).sum::<usize>();
    let mut sets = Sets::new(all);
    let mut first = around.nets.len();
    let mut firsts = Vec::new();
    for (inner, place) in alone.iter().zip(places) {
        let mut boxes = around.devices.iter().filter(|device| device.model == "inner");
        let device = boxes.find(|device| device.place == *place).unwrap();
        for (pin, &net) in around.black_boxes[0].pins.iter().zip(&device.nets) {
            let is_further = |(_, labels): &&(usize, Vec<String>)| labels.contains(pin);
            let further = inner.further.iter().find(is_further).map(|(net, _)| *net);
            let own = inner.nets.iter().position(|name| name == pin).or(further);
            let own = own.unwrap_or_else(|| panic!("{pin} {inner:?}"));
            sets.join([net as u32, (first + own) as u32]);
        }
        firsts.push(first);
        first += inner.nets.len();
    }
    let mut all = Pins::new();
    pins(around, 0, &mut sets, &mut all);
    for (inner, first) in alone.iter().zip(firsts) {
        pins(inner, first, &mut sets, &mut all);
    }
    all
}

/// The pins of each net. Which end of a transistor is its source depends on the other shapes.
fn nets(pins: &Pins) -> Vec<Vec<(Point, &str, usize)>> {
    let mut nets: BTreeMap<usize, Vec<_>> = BTreeMap::new();
    for ((place, model, pin), &net) in pins {
        let pin = if model != "cap" && *pin == 2 { 0 } else { *pin };
        nets.entry(net).or_default().push((*place, &model[..], pin));
    }
    let mut nets: Vec<_> = nets.into_values().collect();
    nets.iter_mut().for_each(|net| net.sort_unstable());
    nets.sort_unstable();
    nets
}

/// Whether each net of `fine` is a part of one of `coarse`.
fn refines(fine: &Pins, coarse: &Pins) -> bool {
    let coarse = nets(coarse);
    nets(fine).iter().all(|net| {
        let count =
            |list: &[(Point, &str, usize)], pin| list.iter().filter(|&own| own == pin).count();
        coarse.iter().any(|all| net.iter().all(|pin| count(net, pin) <= count(all, pin)))
    })
}

#[derive(Debug, Default, Clone, Copy)]
struct Seen {
    refused: usize,
    open: usize,
    whole: usize,
    devices: usize,
}

fn check(seed: u64, rules: &Rules) -> Seen {
    let (layout, alone, corners) = layouts(&mut Random(seed));
    let mut seen = Seen::default();
    let Ok(around) = found(&layout, rules, &["INN*"]) else {
        seen.refused += 1;
        return seen;
    };
    let alone: Result<Vec<_>, _> = alone.iter().map(|one| found(one, rules, &[])).collect();
    // What is wrong inside of a box is its own matter.
    let Ok(alone) = alone else { return seen };
    let whole = found(&layout, rules, &[]);
    let whole = whole.unwrap_or_else(|problems| panic!("seed {seed}: {problems:?}"));
    // Two devices with one lowest corner cannot be told apart.
    let count = |found: &Extraction| found.devices.iter().map(|device| device.nets.len()).sum();
    let count: usize = count(&whole);
    let mut all = Pins::new();
    let mut sets = Sets::new(whole.nets.len());
    pins(&whole, 0, &mut sets, &mut all);
    if corners[0] == corners[1] || all.len() < count {
        return seen;
    }
    let parts = assembled(&around, &alone, &corners);
    assert!(parts.keys().eq(all.keys()), "seed {seed}: {parts:?} {all:?}");
    assert!(refines(&parts, &all), "seed {seed}: {parts:?} {all:?}");
    let is_told = |warning: &Problem| warning.message.contains("pieces that are not connected");
    if around.unchecked.is_empty() && !around.warnings.iter().any(is_told) {
        assert!(nets(&all) == nets(&parts), "seed {seed}: {parts:?} {all:?} {:?}", around.warnings);
        seen.whole += 1;
        seen.devices += all.len();
    } else {
        seen.open += 1;
    }
    seen
}

#[test]
fn a_box_with_its_circuit_put_in_is_the_whole_layout() {
    let rules = Rules::read(SourceId(0), &format!("{RULES}{LABELS}"), &[]).unwrap();
    let count = std::env::var("BOXES").ok().and_then(|count| count.parse().ok()).unwrap_or(4000);
    let all: Vec<Seen> = (0..count).into_par_iter().map(|seed| check(seed, &rules)).collect();
    let sum = |of: fn(&Seen) -> usize| all.iter().map(of).sum::<usize>();
    let seen = [sum(|s| s.refused), sum(|s| s.open), sum(|s| s.whole), sum(|s| s.devices)];
    eprintln!("{seen:?}");
    assert!(seen.iter().all(|&count| count > 100), "{seen:?}");
}
