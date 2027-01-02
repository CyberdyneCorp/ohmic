//! Lays all cells out in one plane, with outlines of straight and slanted edges only.
//!
//! The plane of a chip would need many times the memory of its file. So it is never made whole:
//! [`Flat`] knows which copies of which cells lie in a tile, and draws them there when asked.

use std::collections::{BTreeSet, HashSet};

use crate::layout::{Cell, FAR, Layout, Point, Reference};
use crate::links::Box2;
use crate::parts::Parts;
use crate::problem::Problem;
use crate::rules::Rules;

/// All outlines of a cell and of the cells in it. Coordinates are doubled, so that slanted edges
/// always cross at whole numbers.
pub(crate) struct Flat<'a> {
    layout: &'a Layout,
    /// For each cell of the layout what the rules say about it, if it is a part of this one.
    known: Vec<Option<Known>>,
    top: u32,
    /// Texts, each with the parts that it can name or mark.
    pub(crate) labels: Vec<Label>,
    /// The cells that are black boxes, and all of them at their places.
    boxed: HashSet<u32>,
    pub(crate) boxes: Vec<Placed>,
    /// Layers that the rules do not name. Those in a black box do not count.
    pub(crate) unknown: BTreeSet<(u16, u16)>,
    /// A place where a shape has an edge of any other angle.
    pub(crate) any_angle: Option<Point>,
}

/// A black box at its place.
pub(crate) struct Placed {
    pub(crate) cell: u32,
    pose: Pose,
}

/// What matters of a cell.
#[derive(Default)]
struct Known {
    /// The layers of each shape. None if the rules do not use it.
    shapes: Vec<Shape>,
    /// What it covers with all cells in it, in units of the file.
    around: Option<Box2>,
    /// How many corners it has with all cells in it, and how many copies of cells are in it.
    corners: u64,
    copies: u64,
    /// How many cells lie inside each other, with itself.
    levels: usize,
    /// A shape of its own with an edge at any other angle, or a cell in it that has one.
    any_angle: Option<AnyAngle>,
    /// Whether it or a cell in it has texts that mark devices. As with edges at other angles, those
    /// in a black box do not count.
    has_marks: bool,
    /// Whether a black box is in it.
    has_boxes: bool,
    /// Layers of its own shapes that the rules do not name.
    unknown: BTreeSet<(u16, u16)>,
}

#[derive(Clone, Copy)]
struct Shape {
    layers: u64,
    is_clockwise: bool,
}

#[derive(Clone, Copy)]
enum AnyAngle {
    Here(Point),
    Inside(usize),
}

/// An outline against the clock, with the layers it is on.
#[derive(Clone, Copy)]
pub(crate) struct Outline<'a> {
    pub(crate) points: &'a [[i32; 2]],
    pub(crate) layers: u64,
    /// The number of the black box that it belongs to, counted from 1, or 0.
    pub(crate) owner: u32,
}

pub(crate) struct Label {
    pub(crate) at: Point,
    pub(crate) parts: Parts,
    pub(crate) text: String,
    pub(crate) use_of: Use,
}

/// What a label is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Use {
    /// It names a net.
    Name,
    /// It marks devices.
    Mark,
    /// It is no text, but a place in a piece of a black box, with the number of the piece.
    Piece(u32),
}

/// A shape of a cell, or a whole cell, at its place.
pub(crate) struct Item {
    cell: u32,
    /// The number of the shape, or `WHOLE`.
    shape: u32,
    pose: Pose,
    owner: u32,
}

const WHOLE: u32 = u32::MAX;

/// How many cells can lie inside each other. Chips have a few dozen, and each needs a part of the
/// stack.
const MOST_LEVELS: usize = 500;

/// How many corners and copies of cells a layout can have, which is a few hundred million shapes.
/// A small file can have any number by arrays of arrays.
const MOST_CORNERS: u64 = 2_000_000_000;

/// How a cell lies in the plane: `[x, y]` goes to `turn * [x, y] + at`.
#[derive(Clone, Copy)]
struct Pose {
    turn: [[i32; 2]; 2],
    at: Point,
}

impl Pose {
    const ORIGIN: Self = Self { turn: [[1, 0], [0, 1]], at: [0, 0] };

    fn turned(&self, [x, y]: Point) -> Point {
        self.turn.map(|[a, b]| i64::from(a) * x + i64::from(b) * y)
    }

    fn place(&self, point: Point) -> Point {
        let [x, y] = self.turned(point);
        [x + self.at[0], y + self.at[1]]
    }

    /// The pose of one copy of a cell inside this one.
    fn inner(&self, turn: [[i32; 2]; 2], at: Point) -> Self {
        let product = |row: usize, column: usize| {
            self.turn[row][0] * turn[0][column] + self.turn[row][1] * turn[1][column]
        };
        let turn = [0, 1].map(|row: usize| [product(row, 0), product(row, 1)]);
        Self { turn, at: self.place(at) }
    }

    const fn is_mirrored(&self) -> bool {
        let [[a, b], [c, d]] = self.turn;
        // One of both products is zero, and no scale is.
        (a as i64) * (d as i64) < (b as i64) * (c as i64)
    }

    fn cover(&self, inner: Box2) -> Box2 {
        Box2::of(self.place(inner.low)).with(self.place(inner.high))
    }
}

/// The largest scale of a cell, which keeps a product of scales in range.
const LARGEST_SCALE: f64 = 1000.0;

/// The matrix of a reference, if it keeps corners on whole numbers.
fn turn_of(reference: &Reference) -> Option<[[i32; 2]; 2]> {
    let quarters = reference.angle / 90.0;
    let scale = reference.scale.round();
    let is_near = |value: f64, whole: f64| (value - whole).abs() < 1e-9;
    if !is_near(quarters, quarters.round()) || !is_near(reference.scale, scale) {
        return None;
    }
    let scale = (1.0..=LARGEST_SCALE).contains(&scale).then_some(scale as i32)?;
    let (cos, sin) = match (quarters.round() as i64).rem_euclid(4) {
        0 => (scale, 0),
        1 => (0, scale),
        2 => (-scale, 0),
        _ => (0, -scale),
    };
    let flip = if reference.mirrored { -1 } else { 1 };
    Some([[cos, -sin * flip], [sin, cos * flip]])
}

/// The place of each copy of a reference.
fn places(reference: &Reference) -> impl Iterator<Item = Point> + '_ {
    let counts = reference.grid.as_ref().map_or([1, 1], |grid| grid.counts);
    (0..counts[0])
        .flat_map(move |column| (0..counts[1]).map(move |row| place(reference, [column, row])))
}

fn place(reference: &Reference, place: [u32; 2]) -> Point {
    let Some(grid) = &reference.grid else { return reference.at };
    [0, 1].map(|axis: usize| {
        let at = reference.at[axis];
        let moved = [0, 1].map(|way: usize| {
            let step = (grid.ends[way][axis] - at) as f64 / f64::from(grid.counts[way]);
            f64::from(place[way]) * step
        });
        at + (moved[0] + moved[1]).round() as i64
    })
}

/// Learns what matters of each cell, from the inside out.
struct Scout<'a> {
    layout: &'a Layout,
    rules: &'a Rules,
    /// The numbers of the cells that are black boxes.
    boxes: &'a HashSet<u32>,
    known: Vec<Option<Known>>,
    /// The cells around the current one.
    around: Vec<u32>,
}

impl Scout<'_> {
    fn learn(&mut self, number: u32) -> Result<(), String> {
        if self.known[number as usize].is_some() {
            return Ok(());
        }
        let Some(cell) = &self.layout.cells[number as usize] else { return Ok(()) };
        if self.around.contains(&number) {
            return Err(format!("the cell `{}` contains itself", cell.name));
        }
        if self.around.len() >= MOST_LEVELS {
            return Err(too_deep(&cell.name));
        }
        self.around.push(number);
        let mut known = Known { levels: 1, ..Known::default() };
        self.shapes(cell, &mut known);
        known.has_marks = cell.texts.iter().any(|text| self.rules.marked(text).is_some());
        for (at, reference) in cell.references.iter().enumerate() {
            self.learn(reference.cell)?;
            self.copies(cell, at, &mut known)?;
        }
        self.around.pop();
        if known.levels > MOST_LEVELS {
            return Err(too_deep(&cell.name));
        }
        if known.corners.saturating_add(known.copies) > MOST_CORNERS {
            return Err(format!(
                "`{}` has {} corners in {} copies of cells; at most {MOST_CORNERS} of both can be read",
                cell.name, known.corners, known.copies
            ));
        }
        self.known[number as usize] = Some(known);
        Ok(())
    }

    fn shapes(&mut self, cell: &Cell, known: &mut Known) {
        known.shapes.reserve_exact(cell.len());
        for at in 0..cell.len() {
            let (layer, points) = cell.shape(at);
            let layers = self.rules.layers.get(&layer).copied().unwrap_or_default();
            if layers == 0 && !self.rules.knows(layer) {
                known.unknown.insert(layer);
            }
            let area = double_area(points);
            let layers = if area == 0 { 0 } else { layers };
            known.shapes.push(Shape { layers, is_clockwise: area < 0 });
            if layers == 0 {
                continue;
            }
            for (at, &point) in points.iter().enumerate() {
                let [from, to] = [point, points[(at + 1) % points.len()]].map(wide);
                let stairs = stairs(from, to);
                known.corners += 1 + stairs;
                if stairs > 0 && known.any_angle.is_none() {
                    known.any_angle = Some(AnyAngle::Here(from));
                }
                known.around = Some(known.around.map_or(Box2::of(from), |all| all.with(from)));
            }
        }
    }

    /// Adds what the copies of a cell contribute to the cell around them.
    fn copies(&self, cell: &Cell, at: usize, known: &mut Known) -> Result<(), String> {
        let (name, reference) = (&cell.name, &cell.references[at]);
        let Some(inner) = &self.known[reference.cell as usize] else {
            let missing = self.layout.name_of(reference.cell);
            return Err(format!("`{name}` uses the cell `{missing}`, which is not in the file"));
        };
        let of = || self.layout.name_of(reference.cell);
        let Some(turn) = turn_of(reference) else {
            return Err(format!(
                "`{}` in `{name}` is turned by {} degrees and scaled by {}; only quarter turns \
                 and whole scales can be read",
                of(),
                reference.angle,
                reference.scale
            ));
        };
        let counts = reference.grid.as_ref().map_or([1, 1], |grid| grid.counts);
        if counts.contains(&0) {
            return Err(format!("an array of `{}` in `{name}` is empty", of()));
        }
        let is_box = self.boxes.contains(&reference.cell);
        known.has_marks |= inner.has_marks && !is_box;
        known.has_boxes |= inner.has_boxes || is_box;
        known.levels = known.levels.max(1 + inner.levels);
        let count = u64::from(counts[0]) * u64::from(counts[1]);
        let all = |of_one: u64| of_one.saturating_mul(count);
        known.corners = known.corners.saturating_add(all(inner.corners));
        known.copies = known.copies.saturating_add(all(1 + inner.copies));
        if inner.any_angle.is_some() && known.any_angle.is_none() && !is_box {
            known.any_angle = Some(AnyAngle::Inside(at));
        }
        let Some(around) = inner.around else { return Ok(()) };
        let last = counts.map(|count| count - 1);
        for corner in [[0, 0], [last[0], 0], [0, last[1]], last] {
            let pose = Pose::ORIGIN.inner(turn, place(reference, corner));
            let around = pose.cover(around);
            if around.low.iter().chain(&around.high).any(|value| value.abs() > FAR) {
                return Err(format!("a copy of `{}` in `{name}` is too far from the origin", of()));
            }
            known.around = Some(known.around.map_or(around, |all| all.and(around)));
        }
        Ok(())
    }
}

fn too_deep(name: &str) -> String {
    format!("more than {MOST_LEVELS} cells lie inside each other around `{name}`")
}

impl Placed {
    /// How much larger it is than its cell.
    pub(crate) fn scale(&self) -> i64 {
        self.pose.turn[0].iter().map(|value| i64::from(value.abs())).sum()
    }

    /// Where a place of the cell lies, both in half units.
    pub(crate) fn place(&self, point: Point) -> Point {
        let [x, y] = self.pose.turned(point);
        [x + 2 * self.pose.at[0], y + 2 * self.pose.at[1]]
    }
}

impl<'a> Flat<'a> {
    /// `boxed` are the cells to treat as black boxes, which do not count inside each other.
    pub(crate) fn new(
        layout: &'a Layout,
        top: u32,
        rules: &'a Rules,
        boxed: HashSet<u32>,
    ) -> Result<Self, Problem> {
        let known = layout.cells.iter().map(|_| None).collect();
        let mut scout = Scout { layout, rules, boxes: &boxed, known, around: Vec::new() };
        scout.learn(top).map_err(|message| Problem::error(message, None))?;
        let Scout { known, .. } = scout;
        let (labels, unknown, any_angle) = (Vec::new(), BTreeSet::new(), None);
        let boxes = Vec::new();
        let mut flat = Self { layout, known, top, labels, boxed, boxes, unknown, any_angle };
        flat.find_unknown(top);
        flat.find_boxes(top, Pose::ORIGIN);
        flat.any_angle = flat.find_any_angle(top, Pose::ORIGIN);
        for text in layout.cells[top as usize].iter().flat_map(|cell| &cell.texts) {
            match rules.labels.get(&text.layer) {
                Some(&parts) => {
                    let (at, text) = (text.at.map(|value| 2 * value), text.text.trim().to_owned());
                    flat.labels.push(Label { at, parts, text, use_of: Use::Name });
                }
                None if rules.knows(text.layer) => {}
                None => {
                    flat.unknown.insert(text.layer);
                }
            }
        }
        flat.labels.retain(|label| !label.text.is_empty());
        flat.find_marks(top, Pose::ORIGIN, rules);
        Ok(flat)
    }

    /// What all shapes cover, and how many corners they have.
    pub(crate) fn extent(&self) -> Option<(Box2, u64)> {
        let known = self.known[self.top as usize].as_ref()?;
        known.around.map(|around| (around.doubled(), known.corners))
    }

    fn find_any_angle(&self, number: u32, pose: Pose) -> Option<Point> {
        match self.known[number as usize].as_ref()?.any_angle? {
            AnyAngle::Here(at) => Some(pose.place(at)),
            AnyAngle::Inside(at) => {
                let reference = &self.layout.cells[number as usize].as_ref()?.references[at];
                let pose = pose.inner(turn_of(reference)?, reference.at);
                self.find_any_angle(reference.cell, pose)
            }
        }
    }

    /// Collects the layers without a name of all cells outside of black boxes.
    fn find_unknown(&mut self, top: u32) {
        let (mut seen, mut open) = (HashSet::from([top]), vec![top]);
        while let Some(number) = open.pop() {
            if let Some(known) = &self.known[number as usize] {
                self.unknown.extend(&known.unknown);
            }
            let references = self.layout.cells[number as usize].iter();
            let inner = references.flat_map(|cell| &cell.references).map(|inner| inner.cell);
            open.extend(inner.filter(|cell| !self.boxed.contains(cell) && seen.insert(*cell)));
        }
    }

    /// Collects the places of all black boxes.
    fn find_boxes(&mut self, number: u32, pose: Pose) {
        let layout = self.layout;
        let has_boxes = |number: u32, known: &[Option<Known>]| {
            known[number as usize].as_ref().is_some_and(|known| known.has_boxes)
        };
        let cell = layout.cells[number as usize].as_ref();
        for reference in cell.iter().flat_map(|cell| &cell.references) {
            let (cell, Some(turn)) = (reference.cell, turn_of(reference)) else { continue };
            let is_box = self.boxed.contains(&cell);
            if !is_box && !has_boxes(cell, &self.known) {
                continue;
            }
            for at in places(reference) {
                let pose = pose.inner(turn, at);
                if is_box {
                    self.boxes.push(Placed { cell, pose });
                } else {
                    self.find_boxes(cell, pose);
                }
            }
        }
    }

    /// What a black box covers, in half units.
    pub(crate) fn around_box(&self, placed: &Placed) -> Box2 {
        let around = self.known[placed.cell as usize].as_ref().and_then(|known| known.around);
        placed.pose.cover(around.unwrap_or(Box2::of([0, 0]))).doubled()
    }

    /// Collects the texts that mark devices, in all cells outside of black boxes.
    fn find_marks(&mut self, number: u32, pose: Pose, rules: &Rules) {
        let layout = self.layout;
        let has_marks = self.known[number as usize].as_ref().is_some_and(|known| known.has_marks);
        let Some(cell) = layout.cells[number as usize].as_ref().filter(|_| has_marks) else {
            return;
        };
        for text in &cell.texts {
            let Some(parts) = rules.marked(text) else { continue };
            let at = pose.place(text.at).map(|value| 2 * value);
            let text = text.text.trim().to_lowercase();
            self.labels.push(Label { at, parts, text, use_of: Use::Mark });
        }
        for reference in &cell.references {
            let (Some(turn), false) = (turn_of(reference), self.boxed.contains(&reference.cell))
            else {
                continue;
            };
            for at in places(reference) {
                self.find_marks(reference.cell, pose.inner(turn, at), rules);
            }
        }
    }

    /// Divides the plane into shapes and cells that are no larger than `size`.
    pub(crate) fn items(&self, size: Point) -> Vec<Item> {
        let mut items = Vec::new();
        self.divide((self.top, Pose::ORIGIN, 0), size, &mut items);
        for (at, &Placed { cell, pose }) in self.boxes.iter().enumerate() {
            self.divide((cell, pose, at as u32 + 1), size, &mut items);
        }
        items
    }

    /// Divides a cell at its place, with the number of the black box that it belongs to. The black
    /// boxes in it are left out.
    fn divide(&self, (number, pose, owner): (u32, Pose, u32), size: Point, items: &mut Vec<Item>) {
        let number = number as usize;
        let (Some(cell), Some(known)) = (&self.layout.cells[number], &self.known[number]) else {
            return;
        };
        for (shape, _) in known.shapes.iter().enumerate().filter(|(_, shape)| shape.layers != 0) {
            items.push(Item { cell: number as u32, shape: shape as u32, pose, owner });
        }
        // Inside of a black box no other one counts.
        let is_box = |cell: u32| owner == 0 && self.boxed.contains(&cell);
        for reference in cell.references.iter().filter(|inner| !is_box(inner.cell)) {
            let inner = self.known[reference.cell as usize].as_ref();
            let has_boxes = owner == 0 && inner.is_some_and(|cell| cell.has_boxes);
            let inner = inner.and_then(|cell| cell.around);
            let (Some(inner), Some(turn)) = (inner, turn_of(reference)) else { continue };
            for at in places(reference) {
                let pose = pose.inner(turn, at);
                let Box2 { low, high } = pose.cover(inner).doubled();
                if has_boxes || (0..2).any(|axis| high[axis] - low[axis] > size[axis]) {
                    self.divide((reference.cell, pose, owner), size, items);
                } else {
                    items.push(Item { cell: reference.cell, shape: WHOLE, pose, owner });
                }
            }
        }
    }

    /// What an item covers.
    pub(crate) fn around(&self, item: &Item) -> Box2 {
        let number = item.cell as usize;
        let inner = match (&self.layout.cells[number], &self.known[number]) {
            (Some(cell), _) if item.shape != WHOLE => {
                let (_, points) = cell.shape(item.shape as usize);
                let mut points = points.iter().map(|&point| wide(point));
                let first = points.next().map(Box2::of);
                first.map(|first| points.fold(first, Box2::with))
            }
            (_, Some(known)) => known.around,
            _ => None,
        };
        item.pose.cover(inner.unwrap_or(Box2::of([0, 0]))).doubled()
    }

    /// Draws the outlines of an item that reach into a part of the plane.
    pub(crate) fn draw(
        &self,
        item: &Item,
        tile: Box2,
        pen: &mut Pen,
        out: &mut impl FnMut(Outline),
    ) {
        let number = item.cell as usize;
        pen.owner = item.owner;
        if item.shape == WHOLE {
            self.draw_cell(number, item.pose, tile, pen, out);
        } else if let Some(cell) = &self.layout.cells[number]
            && let Some(known) = &self.known[number]
        {
            let shape = item.shape as usize;
            pen.draw(cell.shape(shape).1, known.shapes[shape], item.pose, tile, out);
        }
    }

    /// Draws all outlines that reach into a part of the plane.
    pub(crate) fn draw_all(&self, tile: Box2, pen: &mut Pen, out: &mut impl FnMut(Outline)) {
        self.draw_cell(self.top as usize, Pose::ORIGIN, tile, pen, out);
    }

    fn draw_cell(
        &self,
        number: usize,
        pose: Pose,
        tile: Box2,
        pen: &mut Pen,
        out: &mut impl FnMut(Outline),
    ) {
        let (Some(cell), Some(known)) = (&self.layout.cells[number], &self.known[number]) else {
            return;
        };
        let Some(around) = known.around else { return };
        if !pose.cover(around).doubled().meets(tile) {
            return;
        }
        for (at, &shape) in known.shapes.iter().enumerate().filter(|(_, shape)| shape.layers != 0) {
            pen.draw(cell.shape(at).1, shape, pose, tile, out);
        }
        for reference in &cell.references {
            let Some(turn) = turn_of(reference) else { continue };
            for at in places(reference) {
                self.draw_cell(reference.cell as usize, pose.inner(turn, at), tile, pen, out);
            }
        }
    }
}

/// Keeps the memory for the corners of one outline.
#[derive(Default)]
pub(crate) struct Pen {
    /// The black box that the outlines belong to.
    owner: u32,
    placed: Vec<Point>,
    points: Vec<[i32; 2]>,
}

impl Pen {
    fn draw(
        &mut self,
        points: &[[i32; 2]],
        shape: Shape,
        pose: Pose,
        tile: Box2,
        out: &mut impl FnMut(Outline),
    ) {
        self.placed.clear();
        self.placed.extend(points.iter().map(|&point| pose.place(wide(point))));
        let Some((&first, others)) = self.placed.split_first() else { return };
        let around = others.iter().copied().fold(Box2::of(first), Box2::with);
        if !around.doubled().meets(tile) {
            return;
        }
        self.points.clear();
        // Coordinates are within `FAR`, so that twice of them fits.
        let corners = &mut self.points;
        let mut add = |point: Point| corners.push(point.map(|value| (2 * value) as i32));
        for (at, &point) in self.placed.iter().enumerate() {
            add(point);
            steps(point, self.placed[(at + 1) % self.placed.len()], &mut add);
        }
        if shape.is_clockwise != pose.is_mirrored() {
            self.points.reverse();
        }
        out(Outline { points: &self.points, layers: shape.layers, owner: self.owner });
    }
}

pub(crate) fn wide(point: [i32; 2]) -> Point {
    point.map(i64::from)
}

/// Twice the area inside an outline, negative if it runs with the clock.
fn double_area(points: &[[i32; 2]]) -> i128 {
    let next = points.iter().cycle().skip(1);
    let cross = |(&[ax, ay], &[bx, by]): (&[i32; 2], &[i32; 2])| {
        i128::from(ax) * i128::from(by) - i128::from(bx) * i128::from(ay)
    };
    points.iter().zip(next).map(cross).sum()
}

/// How much of the short side of an edge one step of a stair takes.
const fn step_size(short: i64) -> i64 {
    1 + short / 10_000
}

/// How many corners [`steps`] adds to an edge.
fn stairs(from: Point, to: Point) -> u64 {
    let [dx, dy] = [(to[0] - from[0]).abs(), (to[1] - from[1]).abs()];
    let short = dx.min(dy);
    if short == 0 || dx == dy { 0 } else { (2 * (short / step_size(short))) as u64 }
}

/// Replaces an edge that is neither straight nor slanted by 45 degrees by a stair of such edges
/// that stays within a unit of it, or within 1/10000 of its height if it is very long. It gives
/// the corners between the ends. Both directions of an edge give the same corners, so that shapes
/// that touched there still do.
fn steps(from: Point, to: Point, mut corner: impl FnMut(Point)) {
    let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
    if dx == 0 || dy == 0 || dx.abs() == dy.abs() {
        return;
    }
    let is_back = to < from;
    let (start, end) = if is_back { (to, from) } else { (from, to) };
    let [dx, dy] = [end[0] - start[0], end[1] - start[1]];
    let (short, long) = (dx.abs().min(dy.abs()), dx.abs().max(dy.abs()));
    let place = |along: i64, across: i64| {
        let steps = if dx.abs() >= dy.abs() { [along, across] } else { [across, along] };
        [start[0] + steps[0] * dx.signum(), start[1] + steps[1] * dy.signum()]
    };
    let size = step_size(short);
    let mut corners = Vec::new();
    let mut across = 0;
    while across < short {
        let step = size.min(short - across);
        // The slanted part lies around the place where the edge has risen by half of it.
        let along = ((2 * across + step) * long / short - step) / 2;
        corners.push(place(along, across));
        across += step;
        corners.push(place(along + step, across));
    }
    corners.retain(|&point| point != start && point != end);
    corners.dedup();
    if is_back {
        corners.reverse();
    }
    corners.into_iter().for_each(&mut corner);
}
