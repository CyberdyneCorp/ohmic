//! Sweeps a layout tile by tile, with all cores, and connects the tiles.

use rayon::prelude::*;

use crate::flat::{Flat, Label};
use crate::gds::Point;
use crate::links::{Length, Links, Sets, Touch};
use crate::parts::{ABOVE, Borders, Face, Sort, TO_THE_RIGHT};
use crate::problem::Problem;
use crate::rules::Rules;
use crate::sweep::{Node, Seam, Swept, Tile, sweep};

/// More tiles than this need more memory than they save.
const MOST_TILES: usize = 250_000;

/// A piece of a wire or of the place of a device, whole and as large as it can be.
pub(crate) struct Region {
    pub(crate) part: u8,
    pub(crate) place: Point,
}

/// All that lies in a plane, and what it is connected to. The first regions are the grounds.
pub(crate) struct Plane {
    pub(crate) regions: Vec<Region>,
    pub(crate) joined: Vec<[u32; 2]>,
    pub(crate) over: Vec<[u32; 2]>,
    pub(crate) touches: Vec<Touch>,
    pub(crate) outlines: Vec<(u32, Length)>,
    /// In quarters of a square unit.
    pub(crate) areas: Vec<(u32, i64)>,
    pub(crate) labels: Vec<(usize, u32)>,
    pub(crate) problems: Vec<Problem>,
}

/// How the plane is divided.
struct Grid {
    low: Point,
    size: Point,
    counts: [usize; 2],
}

impl Grid {
    /// Divides a plane into tiles with this many corners of outlines on average.
    fn new(flat: &Flat, corners: usize) -> Option<Self> {
        let mut outlines = flat.outlines();
        let first = outlines.next()?;
        let (low, high) = outlines.fold((first.low, first.high), |(low, high), outline| {
            let [x, y] = [0, 1].map(|axis: usize| {
                (low[axis].min(outline.low[axis]), high[axis].max(outline.high[axis]))
            });
            ([x.0, y.0], [x.1, y.1])
        });
        let sides = [0, 1].map(|axis: usize| high[axis] - low[axis]);
        let wanted = (flat.corners() / corners).clamp(1, MOST_TILES);
        let side = (sides[0] as f64 * sides[1] as f64 / wanted as f64).sqrt();
        let counts = sides.map(|length| (length as f64 / side).ceil().max(1.0) as i64);
        // Borders at even places keep the crossings of slanted edges at whole numbers.
        let size = [0, 1].map(|axis: usize| (sides[axis] / counts[axis] / 2 + 1) * 2);
        Some(Self { low, size, counts: counts.map(|count| count as usize) })
    }

    fn tile(&self, at: usize) -> Tile {
        let place = [at % self.counts[0], at / self.counts[0]];
        let low = [0, 1].map(|axis: usize| self.low[axis] + place[axis] as i64 * self.size[axis]);
        Tile { low, high: [low[0] + self.size[0], low[1] + self.size[1]] }
    }

    fn len(&self) -> usize {
        self.counts[0] * self.counts[1]
    }

    /// The tiles that share more than a border with a rectangle, or also those that share a
    /// border.
    fn around(&self, low: Point, high: Point, borders: bool) -> impl Iterator<Item = usize> {
        let border = i64::from(borders);
        let range = |axis: usize| {
            let first = (low[axis] - border - self.low[axis]).div_euclid(self.size[axis]);
            let last = (high[axis] - 1 + border - self.low[axis]).div_euclid(self.size[axis]);
            let end = self.counts[axis] as i64 - 1;
            (first.clamp(0, end) as usize, last.clamp(0, end) as usize)
        };
        let ([left, right], [bottom, top]) = (range(0).into(), range(1).into());
        let columns = self.counts[0];
        (bottom..=top).flat_map(move |row| (left..=right).map(move |column| row * columns + column))
    }
}

/// For each tile the numbers of the things in it.
struct Lists {
    ends: Vec<usize>,
    numbers: Vec<u32>,
}

impl Lists {
    fn new<I: Iterator<Item = usize>>(
        tiles: usize,
        things: impl Fn() -> I,
        tiles_of: impl Fn(usize) -> Vec<usize>,
    ) -> Self {
        let mut ends = vec![0; tiles + 1];
        things().for_each(|thing| tiles_of(thing).iter().for_each(|&tile| ends[tile + 1] += 1));
        for tile in 0..tiles {
            ends[tile + 1] += ends[tile];
        }
        let mut next = ends.clone();
        let mut numbers = vec![0; ends[tiles]];
        things().for_each(|thing| {
            for tile in tiles_of(thing) {
                numbers[next[tile]] = thing as u32;
                next[tile] += 1;
            }
        });
        Self { ends, numbers }
    }

    fn of(&self, tile: usize) -> &[u32] {
        &self.numbers[self.ends[tile]..self.ends[tile + 1]]
    }
}

impl Plane {
    pub(crate) fn new(flat: &Flat, rules: &Rules, corners: usize) -> Option<Self> {
        let grid = Grid::new(flat, corners)?;
        let shapes = Lists::new(
            grid.len(),
            || 0..flat.len(),
            |shape| {
                let outline = flat.outline(shape);
                grid.around(outline.low, outline.high, false).collect()
            },
        );
        let borders = Borders::new(rules);
        let mut labels: Vec<(usize, &Label)> = flat.labels.iter().enumerate().collect();
        labels.sort_by_key(|(_, label)| label.at[1]);
        let label_tiles = Lists::new(
            grid.len(),
            || 0..labels.len(),
            |label| {
                let at = labels[label].1.at;
                grid.around(at, at, true).collect()
            },
        );
        let swept: Vec<Swept> = (0..grid.len())
            .into_par_iter()
            .map(|tile| {
                let outlines = shapes.of(tile).iter().map(|&shape| flat.outline(shape as usize));
                let labels = label_tiles.of(tile).iter().map(|&label| labels[label as usize]);
                let labels: Vec<_> = labels.collect();
                sweep(grid.tile(tile), outlines, &labels, rules, &borders)
            })
            .collect();
        Some(Stitcher::new(rules, &borders, &grid).stitch(swept))
    }
}

struct Stitcher<'a> {
    rules: &'a Rules,
    borders: &'a Borders,
    grid: &'a Grid,
    nodes: Vec<Node>,
    links: Links,
    areas: Vec<(u32, i64)>,
    labels: Vec<(usize, u32)>,
    problems: Vec<Problem>,
    /// Rules whose place was already forbidden once.
    reported: Vec<usize>,
}

/// How many places are named for each thing that is forbidden.
const MOST_PLACES: usize = 5;

impl<'a> Stitcher<'a> {
    fn new(rules: &'a Rules, borders: &'a Borders, grid: &'a Grid) -> Self {
        let grounds = rules.grounds.iter();
        Self {
            rules,
            borders,
            grid,
            nodes: grounds.map(|ground| Node { part: ground.wire, place: grid.low }).collect(),
            links: Links::default(),
            areas: Vec::new(),
            labels: Vec::new(),
            problems: Vec::new(),
            reported: vec![0; rules.forbidden.len()],
        }
    }

    fn stitch(mut self, swept: Vec<Swept>) -> Plane {
        let seams: Vec<[Seam; 4]> = swept.into_iter().map(|tile| self.add(tile)).collect();
        self.connect(&seams);
        drop(seams);
        let mut sets = Sets::new(self.nodes.len());
        self.links.same.iter().for_each(|&pair| sets.join(pair));
        let mut numbers = vec![0; self.nodes.len()];
        let mut regions: Vec<Region> = Vec::new();
        for (at, node) in self.nodes.iter().enumerate() {
            let first = sets.find(at as u32) as usize;
            if first == at {
                numbers[at] = regions.len() as u32;
                regions.push(Region { part: node.part, place: node.place });
            }
            // The lowest place does not depend on how the plane was divided.
            let place = &mut regions[numbers[first] as usize].place;
            *place =
                [node.place, *place].into_iter().min_by_key(|&[x, y]| (y, x)).unwrap_or(*place);
        }
        let mut number = |node: u32| numbers[sets.find(node) as usize];
        self.links.renumber(&mut number);
        self.areas.iter_mut().for_each(|(node, _)| *node = number(*node));
        self.labels.iter_mut().for_each(|(_, node)| *node = number(*node));
        self.labels.sort_unstable();
        self.labels.dedup();
        let Links { joined, over, touches, outlines, .. } = self.links;
        let (areas, labels, problems) = (self.areas, self.labels, self.problems);
        Plane { regions, joined, over, touches, outlines, areas, labels, problems }
    }

    /// Takes over what a tile has, and returns its borders with numbers for the whole plane.
    fn add(&mut self, mut tile: Swept) -> [Seam; 4] {
        let grounds = self.rules.grounds.len() as u32;
        let first = self.nodes.len() as u32;
        let number = |node: u32| if node < grounds { node } else { node - grounds + first };
        self.nodes.extend_from_slice(&tile.nodes[grounds as usize..]);
        let pairs = |pairs: Vec<[u32; 2]>| pairs.into_iter().map(move |pair| pair.map(number));
        self.links.joined.extend(pairs(tile.links.joined));
        self.links.over.extend(pairs(tile.links.over));
        self.links.touches.extend(tile.links.touches.into_iter().map(|touch| Touch {
            body: number(touch.body),
            wire: number(touch.wire),
            ..touch
        }));
        let outlines = tile.links.outlines.into_iter();
        self.links.outlines.extend(outlines.map(|(node, length)| (number(node), length)));
        self.areas.extend(tile.areas.into_iter().map(|(node, area)| (number(node), area)));
        self.labels.extend(tile.labels.into_iter().map(|(label, node)| (label, number(node))));
        let half = |at: Point| at.map(|value| value.div_euclid(2));
        for (rule, at) in tile.forbidden {
            self.reported[rule] += 1;
            if self.reported[rule] <= MOST_PLACES {
                let message = self.rules.forbidden[rule].1.clone();
                self.problems.push(Problem::error(message, Some(half(at))));
            }
        }
        if let Some(at) = tile.twisted {
            let message = "the outline of a shape crosses itself, so its inside is not clear";
            self.problems.push(Problem::error(message, Some(half(at))));
        }
        tile.seams.iter_mut().for_each(|seam| seam.renumber(|node| *node = number(*node)));
        tile.seams
    }

    /// Connects neighbours, and the outermost tiles with the empty plane around them.
    fn connect(&mut self, seams: &[[Seam; 4]]) {
        let sort = Sort::new(self.rules, 0);
        let nodes: Vec<u32> = crate::parts::bits(sort.parts)
            .map(|part| {
                let ground = sort.grounds.iter().find(|(wire, _)| *wire == part);
                ground.map_or_else(
                    || {
                        self.nodes.push(Node { part, place: self.grid.low });
                        self.nodes.len() as u32 - 1
                    },
                    |&(_, ground)| ground,
                )
            })
            .collect();
        sort.link(Face { parts: sort.parts, nodes: &nodes }.nodes, &mut self.links);
        let [columns, rows] = self.grid.counts;
        for (at, own) in seams.iter().enumerate() {
            let Tile { low, high } = self.grid.tile(at);
            let empty = |axis: usize| Seam::whole(low[axis], high[axis], sort.parts, nodes.clone());
            let (borders, links) = (self.borders, &mut self.links);
            let [left, right, bottom, top] = own;
            if at % columns == 0 {
                empty(1).link(left, borders, TO_THE_RIGHT, links);
            }
            match seams.get(at + 1).filter(|_| (at + 1) % columns != 0) {
                Some(next) => right.link(&next[0], borders, TO_THE_RIGHT, links),
                None => right.link(&empty(1), borders, TO_THE_RIGHT, links),
            }
            if at < columns {
                empty(0).link(bottom, borders, ABOVE, links);
            }
            if at / columns + 1 < rows {
                top.link(&seams[at + columns][2], borders, ABOVE, links);
            } else {
                top.link(&empty(0), borders, ABOVE, links);
            }
        }
    }
}
