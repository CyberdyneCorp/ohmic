//! Sweeps a layout tile by tile, with all cores, and connects the tiles.

use rayon::prelude::*;

use crate::flat::{Flat, Item, Label, Outline, Pen};
use crate::layout::Point;
use crate::links::{Area, Box2, Length, Links, Near, Sets, Touch};
use crate::parts::{Borders, Clash, Look, Sort, bits};
use crate::problem::Problem;
use crate::rules::Rules;
use crate::sweep::{Node, Seam, Spot, Swept, sweep};

/// More tiles than this need more memory than they save.
const MOST_TILES: u64 = 4_000_000;

/// How many tiles are swept before they are connected to those before them.
const AT_ONCE: usize = 2048;

/// A piece of a wire or of the place of a device, whole and as large as it can be.
pub(crate) struct Region {
    pub(crate) part: u8,
    place: [i32; 2],
}

impl Region {
    /// Its lowest corner.
    pub(crate) fn place(&self) -> Point {
        self.place.map(i64::from)
    }
}

/// All that lies in a plane, and what it is connected to. The first regions are the grounds.
pub(crate) struct Plane {
    pub(crate) regions: Vec<Region>,
    /// Regions that are connected without the help of a weak wire.
    pub(crate) firm: Sets,
    /// Regions that are connected, of which one at least is a weak wire.
    pub(crate) weak: Vec<[u32; 2]>,
    /// The same where both belong to a black box alone.
    pub(crate) boxed_wells: Vec<[u32; 2]>,
    pub(crate) over: Vec<[u32; 2]>,
    pub(crate) touches: Vec<Touch>,
    pub(crate) outlines: Vec<(u32, Length)>,
    pub(crate) near: Vec<Near>,
    pub(crate) areas: Vec<(u32, Area)>,
    pub(crate) labels: Vec<(usize, u32)>,
    /// The regions that go on around all that is drawn.
    pub(crate) outside: Vec<u32>,
    pub(crate) problems: Vec<Problem>,
    /// Places of devices, and whether they belong to a black box.
    pub(crate) owned: Vec<(u32, bool)>,
    /// Where a black box does not go together with what is around it.
    pub(crate) clashes: Vec<(Clash, Point)>,
    /// For pieces of a black box a place inside them.
    pub(crate) spots: Vec<(u32, Spot)>,
}

/// How the plane is divided.
struct Grid {
    low: Point,
    size: Point,
    counts: [usize; 2],
}

impl Grid {
    /// Divides a plane into tiles with this many corners of outlines on average.
    fn new(extent: Box2, all: u64, corners: usize) -> Self {
        // Corners are at even places and borders at odd ones, so that no corner is at a border.
        let low = extent.low.map(|value| value - 1);
        let sides = [0, 1].map(|axis: usize| extent.high[axis] - low[axis] + 1);
        let wanted = (all / corners as u64).clamp(1, MOST_TILES);
        let side = (sides[0] as f64 * sides[1] as f64 / wanted as f64).sqrt();
        let counts = sides.map(|length| (length as f64 / side).ceil().max(1.0) as i64);
        let size = [0, 1].map(|axis: usize| (sides[axis] / counts[axis] / 2 + 1) * 2);
        Self { low, size, counts: counts.map(|count| count as usize) }
    }

    fn tile(&self, at: usize) -> Box2 {
        let place = [at % self.counts[0], at / self.counts[0]];
        let low = [0, 1].map(|axis: usize| self.low[axis] + place[axis] as i64 * self.size[axis]);
        Box2 { low, high: [low[0] + self.size[0], low[1] + self.size[1]] }
    }

    fn len(&self) -> usize {
        self.counts[0] * self.counts[1]
    }

    /// The tiles that share something with a rectangle.
    fn around(&self, place: Box2) -> impl Iterator<Item = usize> {
        let range = |axis: usize| {
            let tile = |value: i64| (value - self.low[axis]).div_euclid(self.size[axis]);
            let end = self.counts[axis] as i64 - 1;
            [place.low, place.high].map(|corner| tile(corner[axis]).clamp(0, end) as usize)
        };
        let ([left, right], [bottom, top]) = (range(0), range(1));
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
    /// `place` tells where each of `count` things is.
    fn new(grid: &Grid, count: usize, place: impl Fn(usize) -> Box2) -> Self {
        let mut ends = vec![0; grid.len() + 1];
        for thing in 0..count {
            grid.around(place(thing)).for_each(|tile| ends[tile + 1] += 1);
        }
        for tile in 0..grid.len() {
            ends[tile + 1] += ends[tile];
        }
        let mut next = ends.clone();
        let mut numbers = vec![0; ends[grid.len()]];
        for thing in 0..count {
            for tile in grid.around(place(thing)) {
                numbers[next[tile]] = thing as u32;
                next[tile] += 1;
            }
        }
        Self { ends, numbers }
    }

    fn of(&self, tile: usize) -> &[u32] {
        &self.numbers[self.ends[tile]..self.ends[tile + 1]]
    }
}

impl Plane {
    pub(crate) fn new(flat: &Flat, rules: &Rules, corners: usize, look: Look) -> Option<Self> {
        let (extent, all) = flat.extent()?;
        let grid = Grid::new(extent, all, corners);
        let items: Vec<Item> = flat.items(grid.size);
        let item_tiles = Lists::new(&grid, items.len(), |item| flat.around(&items[item]));
        let borders = Borders::new(rules, look);
        let mut labels: Vec<(usize, &Label)> = flat.labels.iter().enumerate().collect();
        labels.sort_by_key(|(_, label)| label.at[1]);
        let label_tiles = Lists::new(&grid, labels.len(), |label| Box2::of(labels[label].1.at));
        let swept = |tile: usize| {
            let own = label_tiles.of(tile).iter().map(|&label| labels[label as usize]);
            let (own, place): (Vec<_>, _) = (own.collect(), grid.tile(tile));
            let draw = |out: &mut dyn FnMut(Outline)| {
                let mut pen = Pen::default();
                for &item in item_tiles.of(tile) {
                    flat.draw(&items[item as usize], place, &mut pen, &mut |outline| {
                        if look != Look::OnlyBoxes || outline.owner != 0 {
                            out(outline);
                        }
                    });
                }
            };
            sweep(place, draw, &own, rules, &borders)
        };
        let mut stitcher = Stitcher::new(rules, &grid);
        for first in (0..grid.len()).step_by(AT_ONCE) {
            let last = grid.len().min(first + AT_ONCE);
            let found: Vec<Swept> = (first..last).into_par_iter().map(swept).collect();
            found.into_iter().for_each(|tile| stitcher.add(tile));
        }
        Some(stitcher.finish())
    }
}

struct Stitcher<'a> {
    rules: &'a Rules,
    grid: &'a Grid,
    nodes: Vec<Node>,
    /// Nodes that are one region, and those that are one net.
    regions: Sets,
    nets: Sets,
    /// What a weak wire connects, which `nets` leaves out.
    weak: Vec<[u32; 2]>,
    links: Links,
    areas: Vec<(u32, Area)>,
    labels: Vec<(usize, u32)>,
    problems: Vec<Problem>,
    owned: Vec<(u32, bool)>,
    clashes: Vec<(Clash, Point)>,
    spots: Vec<(u32, Spot)>,
    /// How often each rule found something forbidden.
    reported: Vec<usize>,
    /// What lies where nothing is drawn, with its nodes.
    empty: (Sort, Vec<u32>),
    /// How many tiles there are so far.
    count: usize,
    /// The right border of the last tile, and the upper one of the last tile in each column.
    right: Seam,
    tops: Vec<Seam>,
}

/// How many places are named for each thing that is forbidden.
const MOST_PLACES: usize = 5;

impl<'a> Stitcher<'a> {
    fn new(rules: &'a Rules, grid: &'a Grid) -> Self {
        let place = grid.low.map(|value| value as i32);
        let mut nodes: Vec<Node> =
            rules.grounds.iter().map(|ground| Node { part: ground.wire, place }).collect();
        let sort = Sort::new(rules, 0);
        let mut own = Vec::new();
        for part in bits(sort.parts) {
            let ground = sort.grounds.iter().find(|(wire, _)| *wire == part);
            own.push(ground.map_or(nodes.len() as u32, |&(_, ground)| ground));
            if ground.is_none() {
                nodes.push(Node { part, place });
            }
        }
        let mut links = Links::default();
        sort.link(&own, &mut links);
        let (regions, nets) = (Sets::new(nodes.len()), Sets::new(nodes.len()));
        let joined = std::mem::take(&mut links.joined);
        let mut stitcher = Self {
            rules,
            grid,
            nodes,
            regions,
            nets,
            weak: Vec::new(),
            links,
            areas: Vec::new(),
            labels: Vec::new(),
            problems: Vec::new(),
            owned: Vec::new(),
            clashes: Vec::new(),
            spots: Vec::new(),
            reported: vec![0; rules.forbidden.len()],
            empty: (sort, own),
            count: 0,
            right: Seam::default(),
            tops: std::iter::repeat_with(Seam::default).take(grid.counts[0]).collect(),
        };
        joined.into_iter().for_each(|pair| stitcher.join(pair));
        stitcher
    }

    /// Makes two nodes one net.
    fn join(&mut self, pair: [u32; 2]) {
        let is_weak = |node: u32| self.rules.weak >> self.nodes[node as usize].part & 1 == 1;
        if pair.into_iter().any(is_weak) {
            self.weak.push(pair);
        } else {
            self.nets.join(pair);
        }
    }

    /// Takes over what the next tile has, with numbers for the whole plane.
    fn add(&mut self, mut tile: Swept) {
        let grounds = self.rules.grounds.len() as u32;
        let first = self.nodes.len() as u32;
        let number = |node: u32| if node < grounds { node } else { node - grounds + first };
        self.nodes.extend_from_slice(&tile.nodes[grounds as usize..]);
        self.regions.grow(self.nodes.len());
        self.nets.grow(self.nodes.len());
        for pair in tile.links.joined {
            self.join(pair.map(number));
        }
        let boxed = tile.links.boxed_wells.into_iter().map(|pair| pair.map(number));
        self.links.boxed_wells.extend(boxed);
        self.links.over.extend(tile.links.over.into_iter().map(|pair| pair.map(number)));
        self.links.touches.extend(tile.links.touches.into_iter().map(|touch| Touch {
            body: number(touch.body),
            wire: number(touch.wire),
            ..touch
        }));
        let outlines = tile.links.outlines.into_iter();
        self.links.outlines.extend(outlines.map(|(node, length)| (number(node), length)));
        let near = tile.links.near.into_iter();
        self.links.near.extend(near.map(|near| Near { nodes: near.nodes.map(number), ..near }));
        self.areas.extend(tile.areas.into_iter().map(|(node, area)| (number(node), area)));
        self.labels.extend(tile.labels.into_iter().map(|(label, node)| (label, number(node))));
        self.owned.extend(tile.owned.into_iter().map(|(node, is_box)| (number(node), is_box)));
        self.clashes.extend(tile.clashes);
        self.spots.extend(tile.spots.into_iter().map(|(node, spot)| (number(node), spot)));
        self.report(tile.forbidden, tile.twisted);
        tile.seams.iter_mut().for_each(|seam| seam.renumber(|node| *node = number(*node)));
        self.connect(tile.seams);
    }

    fn report(&mut self, forbidden: Vec<(usize, Point)>, twisted: Option<Point>) {
        let half = |at: Point| at.map(|value| value.div_euclid(2));
        for (rule, at) in forbidden {
            self.reported[rule] += 1;
            if self.reported[rule] <= MOST_PLACES {
                let message = self.rules.forbidden[rule].1.clone();
                self.problems.push(Problem::error(message, Some(half(at))));
            }
        }
        if let Some(at) = twisted {
            let message = "the outline of a shape crosses itself, so its inside is not clear";
            self.problems.push(Problem::error(message, Some(half(at))));
        }
    }

    /// Connects a tile with those before it, and the outermost ones with the empty plane.
    fn connect(&mut self, seams: [Seam; 4]) {
        let [left, right, bottom, top] = seams;
        let [columns, rows] = self.grid.counts;
        let (column, row) = (self.count % columns, self.count / columns);
        let Box2 { low, high } = self.grid.tile(self.count);
        self.count += 1;
        let (sort, nodes) = &self.empty;
        let empty = |axis: usize| Seam::whole(low[axis], high[axis], sort.parts, nodes.clone());
        let links = &mut self.links;
        let before = if column == 0 { empty(1) } else { std::mem::take(&mut self.right) };
        before.link(&left, links);
        let below = if row == 0 { empty(0) } else { std::mem::take(&mut self.tops[column]) };
        below.link(&bottom, links);
        if column + 1 == columns {
            right.link(&empty(1), links);
        } else {
            self.right = right;
        }
        if row + 1 == rows {
            top.link(&empty(0), links);
        } else {
            self.tops[column] = top;
        }
        for pair in links.same.drain(..) {
            self.regions.join(pair);
            self.nets.join(pair);
        }
    }

    /// Gives the regions their numbers.
    fn finish(mut self) -> Plane {
        let mut numbers = vec![0; self.nodes.len()];
        let mut regions: Vec<Region> = Vec::new();
        for (at, node) in self.nodes.iter().enumerate() {
            let first = self.regions.find(at as u32) as usize;
            if first == at {
                numbers[at] = regions.len() as u32;
                regions.push(Region { part: node.part, place: node.place });
            }
            numbers[at] = numbers[first];
            // The lowest place does not depend on how the plane was divided.
            let place = &mut regions[numbers[first] as usize].place;
            *place =
                [node.place, *place].into_iter().min_by_key(|&[x, y]| (y, x)).unwrap_or(*place);
        }
        drop((self.nodes, self.regions));
        let mut firm = Sets::new(regions.len());
        for (at, &region) in numbers.iter().enumerate() {
            firm.join([region, numbers[self.nets.find(at as u32) as usize]]);
        }
        drop(self.nets);
        let mut number = |node: u32| numbers[node as usize];
        self.links.renumber(&mut number);
        let mut weak = self.weak;
        weak.iter_mut().flatten().for_each(|node| *node = number(*node));
        weak.sort_unstable();
        weak.dedup();
        self.areas.iter_mut().for_each(|(node, _)| *node = number(*node));
        self.labels.iter_mut().for_each(|(_, node)| *node = number(*node));
        self.labels.sort_unstable();
        self.labels.dedup();
        self.owned.iter_mut().for_each(|(node, _)| *node = number(*node));
        self.spots.iter_mut().for_each(|(node, _)| *node = number(*node));
        self.spots.sort_unstable_by_key(|&(node, spot)| (node, std::cmp::Reverse(spot)));
        self.spots.dedup_by_key(|(node, _)| *node);
        let outside = self.empty.1.iter().map(|&node| numbers[node as usize]).collect();
        let Links { boxed_wells, over, touches, outlines, near, .. } = self.links;
        let (areas, labels, problems) = (self.areas, self.labels, self.problems);
        let (owned, clashes, spots) = (self.owned, self.clashes, self.spots);
        Plane {
            regions,
            firm,
            weak,
            boxed_wells,
            over,
            touches,
            outlines,
            near,
            areas,
            labels,
            outside,
            problems,
            owned,
            clashes,
            spots,
        }
    }
}
