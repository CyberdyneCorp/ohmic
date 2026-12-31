//! Lays all cells out in one plane, with outlines of straight and slanted edges only.

use crate::gds::{Cell, FAR, Layout, Point, Reference};
use crate::problem::Problem;
use crate::rules::Rules;

/// All outlines of a cell and of the cells in it. Coordinates are doubled, so that slanted edges
/// always cross at whole numbers.
#[derive(Default)]
pub(crate) struct Flat {
    points: Vec<[i32; 2]>,
    shapes: Vec<Shape>,
    /// Texts of the cell itself, each with the number of its wire.
    pub(crate) labels: Vec<Label>,
    /// Layers that the rules do not name.
    pub(crate) unknown: std::collections::BTreeSet<(u16, u16)>,
    /// The first shape with an edge of any other angle.
    pub(crate) any_angle: Option<Point>,
}

/// A layout has millions of these, so its numbers are as short as they can be.
struct Shape {
    first: usize,
    layers: u64,
    count: u32,
    low: [i32; 2],
    high: [i32; 2],
}

/// An outline against the clock, with the layers it is on.
#[derive(Clone, Copy)]
pub(crate) struct Outline<'a> {
    pub(crate) points: &'a [[i32; 2]],
    pub(crate) layers: u64,
    pub(crate) low: Point,
    pub(crate) high: Point,
}

pub(crate) struct Label {
    pub(crate) at: Point,
    pub(crate) wire: u8,
    pub(crate) text: String,
}

/// How a cell lies in the plane: `[x, y]` goes to `turn * [x, y] + at`.
#[derive(Clone, Copy)]
struct Pose {
    turn: [[i64; 2]; 2],
    at: Point,
}

impl Pose {
    const ORIGIN: Self = Self { turn: [[1, 0], [0, 1]], at: [0, 0] };

    fn turned(&self, [x, y]: Point) -> Point {
        self.turn.map(|[a, b]| a * x + b * y)
    }

    fn place(&self, point: Point) -> Point {
        let [x, y] = self.turned(point);
        [x + self.at[0], y + self.at[1]]
    }

    /// The pose of one copy of a cell inside this one.
    fn inner(&self, turn: [[i64; 2]; 2], at: Point) -> Self {
        let columns = [0, 1].map(|column: usize| self.turned([turn[0][column], turn[1][column]]));
        let turn = [0, 1].map(|row: usize| [columns[0][row], columns[1][row]]);
        Self { turn, at: self.place(at) }
    }
}

/// The matrix of a reference, if it keeps corners on whole numbers.
fn turn_of(reference: &Reference) -> Option<[[i64; 2]; 2]> {
    let quarters = reference.angle / 90.0;
    let scale = reference.scale.round();
    let is_near = |value: f64, whole: f64| (value - whole).abs() < 1e-9;
    if !is_near(quarters, quarters.round()) || !is_near(reference.scale, scale) {
        return None;
    }
    let scale = (1.0..=1e6).contains(&scale).then_some(scale as i64)?;
    let (cos, sin) = match (quarters.round() as i64).rem_euclid(4) {
        0 => (scale, 0),
        1 => (0, scale),
        2 => (-scale, 0),
        _ => (0, -scale),
    };
    let flip = if reference.mirrored { -1 } else { 1 };
    Some([[cos, -sin * flip], [sin, cos * flip]])
}

struct Flattener<'a> {
    layout: &'a Layout,
    rules: &'a Rules,
    flat: Flat,
    /// The cells around the current one.
    around: Vec<usize>,
}

impl Flat {
    pub(crate) fn new(layout: &Layout, cell: usize, rules: &Rules) -> Result<Self, Problem> {
        let mut flattener = Flattener { layout, rules, flat: Self::default(), around: Vec::new() };
        flattener.add(cell, Pose::ORIGIN)?;
        let mut flat = flattener.flat;
        for text in &layout.cells[cell].texts {
            match rules.labels.get(&text.layer) {
                Some(&wire) => {
                    let at = text.at.map(|value| 2 * value);
                    flat.labels.push(Label { at, wire, text: text.text.trim().to_owned() });
                }
                None if rules.knows(text.layer) => {}
                None => {
                    flat.unknown.insert(text.layer);
                }
            }
        }
        flat.labels.retain(|label| !label.text.is_empty());
        Ok(flat)
    }

    pub(crate) fn len(&self) -> usize {
        self.shapes.len()
    }

    /// How many corners all outlines have.
    pub(crate) fn corners(&self) -> usize {
        self.points.len()
    }

    pub(crate) fn outline(&self, shape: usize) -> Outline<'_> {
        let Shape { first, count, layers, low, high } = self.shapes[shape];
        let points = &self.points[first..first + count as usize];
        Outline { points, layers, low: low.map(i64::from), high: high.map(i64::from) }
    }

    pub(crate) fn outlines(&self) -> impl Iterator<Item = Outline<'_>> {
        (0..self.len()).map(|shape| self.outline(shape))
    }

    fn push(&mut self, points: &[Point], layers: u64) {
        let ends = |axis: usize| {
            let values = points.iter().map(|point| 2 * point[axis]);
            values
                .fold((i64::MAX, i64::MIN), |(low, high), value| (low.min(value), high.max(value)))
        };
        let [(left, right), (bottom, top)] = [ends(0), ends(1)];
        let area = double_area(points);
        if area == 0 {
            return;
        }
        let first = self.points.len();
        let count = points.len();
        for (at, &point) in points.iter().enumerate() {
            let next = points[(at + 1) % count];
            self.points.push(point.map(|value| (2 * value) as i32));
            if steps(point, next, |corner| {
                self.points.push(corner.map(|value| (2 * value) as i32));
            }) {
                self.any_angle.get_or_insert(point);
            }
        }
        if area < 0 {
            self.points[first..].reverse();
        }
        let count = (self.points.len() - first) as u32;
        let [low, high] = [[left, bottom], [right, top]].map(|at| at.map(|value| value as i32));
        self.shapes.push(Shape { first, count, layers, low, high });
    }
}

/// Twice the area inside an outline, negative if it runs with the clock.
fn double_area(points: &[Point]) -> i128 {
    let next = points.iter().cycle().skip(1);
    let cross = |([ax, ay], [bx, by]): (&Point, &Point)| {
        i128::from(*ax) * i128::from(*by) - i128::from(*bx) * i128::from(*ay)
    };
    points.iter().zip(next).map(cross).sum()
}

/// Replaces an edge that is neither straight nor slanted by 45 degrees by a stair of such edges
/// that stays within a unit of it, or within 1/10000 of its height if it is very long. Tells
/// whether it had to, and gives the corners between the ends. Both directions of an edge give the
/// same corners, so that shapes that touched there still do.
fn steps(from: Point, to: Point, mut corner: impl FnMut(Point)) -> bool {
    let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
    if dx == 0 || dy == 0 || dx.abs() == dy.abs() {
        return false;
    }
    let is_back = to < from;
    let (start, end) = if is_back { (to, from) } else { (from, to) };
    let [dx, dy] = [end[0] - start[0], end[1] - start[1]];
    let (short, long) = (dx.abs().min(dy.abs()), dx.abs().max(dy.abs()));
    let place = |along: i64, across: i64| {
        let steps = if dx.abs() >= dy.abs() { [along, across] } else { [across, along] };
        [start[0] + steps[0] * dx.signum(), start[1] + steps[1] * dy.signum()]
    };
    let size = 1 + short / 10_000;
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
    true
}

impl Flattener<'_> {
    fn add(&mut self, cell: usize, pose: Pose) -> Result<(), Problem> {
        let Cell { name, polygons, references, .. } = &self.layout.cells[cell];
        if self.around.contains(&cell) {
            return Err(Problem::error(format!("the cell `{name}` contains itself"), None));
        }
        self.around.push(cell);
        let mut points = Vec::new();
        for polygon in polygons {
            let Some(&layers) = self.rules.layers.get(&polygon.layer) else {
                if !self.rules.knows(polygon.layer) {
                    self.flat.unknown.insert(polygon.layer);
                }
                continue;
            };
            points.clear();
            points.extend(polygon.points.iter().map(|&point| pose.place(point)));
            if points.iter().flatten().any(|value| value.abs() > FAR) {
                let message = format!("a copy of the cell `{name}` is too far from the origin");
                return Err(Problem::error(message, None));
            }
            self.flat.push(&points, layers);
        }
        for reference in references {
            self.add_copies(reference, pose, name)?;
        }
        self.around.pop();
        Ok(())
    }

    fn add_copies(&mut self, reference: &Reference, pose: Pose, name: &str) -> Result<(), Problem> {
        let at = Some(pose.place(reference.at));
        let Some(&inner) = self.layout.places.get(&reference.cell) else {
            let message =
                format!("`{name}` uses the cell `{}`, which is not in the file", reference.cell);
            return Err(Problem::error(message, at));
        };
        let Some(turn) = turn_of(reference) else {
            let message = format!(
                "`{}` in `{name}` is turned by {} degrees and scaled by {}; only quarter turns \
                 and whole scales can be read",
                reference.cell, reference.angle, reference.scale
            );
            return Err(Problem::error(message, at));
        };
        let [columns, rows] = reference.counts.map(i64::from);
        if columns == 0 || rows == 0 {
            return Err(Problem::error(format!("an array of `{}` is empty", reference.cell), at));
        }
        let step = |end: Point, count: i64| {
            [0, 1].map(|axis: usize| (end[axis] - reference.at[axis]) as f64 / count as f64)
        };
        let [across, up] = [step(reference.ends[0], columns), step(reference.ends[1], rows)];
        for column in 0..columns {
            for row in 0..rows {
                let at = [0, 1].map(|axis: usize| {
                    let moved = column as f64 * across[axis] + row as f64 * up[axis];
                    reference.at[axis] + moved.round() as i64
                });
                self.add(inner, pose.inner(turn, at))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corners(from: Point, to: Point) -> Vec<Point> {
        let mut found = Vec::new();
        assert!(steps(from, to, |point| found.push(point)));
        found
    }

    #[test]
    fn other_angles_become_stairs_close_by() {
        for to in [[70, 30], [-70, 30], [30, -70], [-7, -100], [1, 100]] {
            let mut stair = corners([0, 0], to);
            let mut back = corners(to, [0, 0]);
            back.reverse();
            assert_eq!(stair, back);
            stair.insert(0, [0, 0]);
            stair.push(to);
            for pair in stair.windows(2) {
                let [dx, dy] = [pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]];
                assert!(dx == 0 || dy == 0 || dx.abs() == dy.abs(), "{stair:?}");
                let off = (pair[1][0] * to[1] - pair[1][1] * to[0]) as f64;
                assert!(off.abs() / (to[0] as f64).hypot(to[1] as f64) <= 1.0, "{stair:?}");
            }
        }
        assert!(!steps([0, 0], [5, -5], |_| ()));
    }

    #[test]
    fn poses_follow_each_other() {
        let reference = |angle, mirrored| Reference {
            cell: String::new(),
            mirrored,
            scale: 1.0,
            angle,
            at: [0, 0],
            counts: [1, 1],
            ends: [[0, 0]; 2],
        };
        let outer = Pose::ORIGIN.inner(turn_of(&reference(90.0, false)).unwrap(), [100, 0]);
        assert_eq!(outer.place([10, 0]), [100, 10]);
        let inner = outer.inner(turn_of(&reference(270.0, true)).unwrap(), [5, 5]);
        // Mirrored to [1, -2], turned to [-2, -1], moved to [3, 4], and again.
        assert_eq!(inner.place([1, 2]), [96, 3]);
        assert_eq!(turn_of(&reference(45.0, false)), None);
    }
}
