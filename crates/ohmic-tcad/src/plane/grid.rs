//! The lines of a rectangular mesh, and the boxes that cards give on it.

use crate::Problem;
use crate::card::Card;
use crate::description::Sorted;
use crate::mesh::{MOST_NODES, MeshCards};

/// The lines of a mesh. Nodes and cells count along x first, from the corner with the lowest
/// coordinates.
#[derive(Clone, Debug)]
pub(crate) struct Grid {
    /// The places of the lines along x and along y, in um.
    pub(crate) lines: [Vec<f64>; 2],
}

/// The first and the last line of a box along x and along y.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lines(pub(crate) [[usize; 2]; 2]);

/// The parameters for the ends of a box: places in um and numbers of lines.
const ENDS: [[[&str; 2]; 2]; 2] =
    [[["x.low", "ix.low"], ["x.high", "ix.high"]], [["y.low", "iy.low"], ["y.high", "iy.high"]]];

impl Grid {
    pub(crate) fn read(cards: &mut Sorted) -> Result<Self, Problem> {
        let mut read = |name: &'static str| {
            let mut mesh = MeshCards::default();
            cards.each(name, |card| mesh.add(card))?;
            mesh.finish(name, 2).map_err(|message| Problem { card: None, message })
        };
        let grid = Self { lines: [read("x.mesh")?, read("y.mesh")?] };
        if grid.count() > MOST_NODES {
            let [x, y] = grid.size();
            let message =
                format!("the mesh has {x} x {y} nodes, but {MOST_NODES} are the most in all");
            return Err(Problem { card: None, message });
        }
        Ok(grid)
    }

    /// The numbers of lines.
    pub(crate) fn size(&self) -> [usize; 2] {
        [self.lines[0].len(), self.lines[1].len()]
    }

    /// The number of nodes.
    pub(crate) fn count(&self) -> usize {
        self.lines[0].len() * self.lines[1].len()
    }

    /// The node where two lines meet.
    pub(crate) fn node(&self, x: usize, y: usize) -> usize {
        y * self.lines[0].len() + x
    }

    /// The place of a node in um.
    pub(crate) fn place(&self, node: usize) -> [f64; 2] {
        let width = self.lines[0].len();
        [self.lines[0][node % width], self.lines[1][node / width]]
    }

    /// The nodes at the corners of a cell, along x first.
    pub(crate) fn corners(&self, cell: usize) -> [usize; 4] {
        let width = self.lines[0].len();
        let first = cell + cell / (width - 1);
        [first, first + 1, first + width, first + width + 1]
    }

    /// The number of the line along an axis where a cell begins.
    pub(crate) fn line(&self, cell: usize, axis: usize) -> usize {
        let width = self.lines[0].len() - 1;
        if axis == 0 { cell % width } else { cell / width }
    }

    /// The cells before and after a way between neighbours, where the mesh has them.
    pub(crate) fn around(&self, [from, to]: [usize; 2]) -> [Option<usize>; 2] {
        let width = self.lines[0].len();
        let place = [from % width, from / width];
        let across = usize::from(to == from + 1);
        let cell = |line: usize| {
            let mut corner = place;
            corner[across] = line;
            (line + 1 < self.lines[across].len()).then(|| corner[1] * (width - 1) + corner[0])
        };
        [place[across].checked_sub(1).and_then(cell), cell(place[across])]
    }

    /// The first and the last place along both axes.
    pub(crate) fn ends(&self) -> [[f64; 2]; 2] {
        [0, 1].map(|axis| [self.lines[axis][0], self.lines[axis][self.lines[axis].len() - 1]])
    }

    /// The line closest to a place, and the later one half way between two, as in ngspice.
    fn closest(&self, axis: usize, place: f64) -> usize {
        let lines = &self.lines[axis];
        let distance = |at: &usize| (lines[*at] - place).abs();
        let closest = (0..lines.len()).rev().min_by(|a, b| distance(a).total_cmp(&distance(b)));
        closest.unwrap_or(0)
    }

    /// Reads the box of a card. Its ends move to the closest lines, and missing ones are those
    /// of the mesh.
    pub(crate) fn read_box(&self, card: &mut Card) -> Result<Lines, String> {
        let mut found = [[0, 0]; 2];
        for (axis, found) in found.iter_mut().enumerate() {
            let count = self.lines[axis].len();
            for (end, names) in ENDS[axis].into_iter().enumerate() {
                let (place, number) = (card.place(names[0]), card.count(names[1])?);
                found[end] = match (place, number) {
                    (Some(_), Some(_)) => {
                        return Err(format!("give either `{}` or `{}`", names[0], names[1]));
                    }
                    (Some(place), None) => self.closest(axis, place),
                    (None, Some(number)) => (number as usize)
                        .checked_sub(1)
                        .filter(|line| *line < count)
                        .ok_or_else(|| {
                            format!("`{}` = {number} is not among the lines 1 to {count}", names[1])
                        })?,
                    (None, None) => end * (count - 1),
                };
            }
            if found[0] > found[1] {
                let [low, high] = ENDS[axis].map(|names| names[0]);
                return Err(format!("`{low}` is above `{high}`"));
            }
        }
        Ok(Lines(found))
    }
}

impl Lines {
    /// The nodes in the box, its edges included.
    pub(crate) fn nodes(self, grid: &Grid) -> impl Iterator<Item = usize> {
        let [[left, right], [low, high]] = self.0;
        let width = grid.lines[0].len();
        (low..=high).flat_map(move |y| (left..=right).map(move |x| y * width + x))
    }

    /// Whether a node is in the box or on its edges.
    pub(crate) fn has_node(self, grid: &Grid, node: usize) -> bool {
        let width = grid.lines[0].len();
        let [x, y] = self.0;
        (x[0]..=x[1]).contains(&(node % width)) && (y[0]..=y[1]).contains(&(node / width))
    }

    /// Whether the cell after the lines `x` and `y` is in the box.
    pub(crate) fn has_cell(self, x: usize, y: usize) -> bool {
        let [[left, right], [low, high]] = self.0;
        (left..right).contains(&x) && (low..high).contains(&y)
    }
}
