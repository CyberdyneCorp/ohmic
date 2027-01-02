//! Finds what is where in one tile of a layout, from bottom to top.
//!
//! All layers are swept at once. The heights at which an outline has a corner, or two outlines
//! cross, cut the tile into bands. Inside a band no edges cross, so they cut it into pieces from
//! left to right, and in each piece the drawn layers are the same everywhere.

use crate::flat::{Label, Outline};
use crate::layout::Point;
use crate::links::{Area, Box2, Length, Links, Sets};
use crate::parts::{
    ABOVE, Borders, Clash, Face, NONE, Parts, Sort, Sorter, TO_THE_RIGHT, bits, index,
};
use crate::rules::Rules;

/// A side of an outline that goes up, or down if `winding` is -1. `slope` is how far it goes to
/// the right for each step up: -1, 0 or 1.
#[derive(Clone, Copy, Debug)]
struct Edge {
    low: i64,
    high: i64,
    x: i64,
    slope: i64,
    layers: u64,
    winding: i32,
    /// As in [`Outline`].
    owner: u32,
}

impl Edge {
    const fn at(&self, y: i64) -> i64 {
        self.x + self.slope * (y - self.low)
    }
}

/// A part of the border of a tile, or of a band: what lies there from `low` to `high`.
#[derive(Clone, Copy, Debug)]
struct Piece {
    low: i64,
    high: i64,
    parts: Parts,
    /// Where its nodes begin.
    first: usize,
}

/// What lies along a line.
#[derive(Default)]
pub(crate) struct Seam {
    pieces: Vec<Piece>,
    /// Pieces that reach the line only with a tip, from left to right.
    tips: Vec<Piece>,
    nodes: Vec<u32>,
}

impl Seam {
    /// A line along which one place lies.
    pub(crate) fn whole(low: i64, high: i64, parts: Parts, nodes: Vec<u32>) -> Self {
        Self { pieces: vec![Piece { low, high, parts, first: 0 }], tips: Vec::new(), nodes }
    }

    fn face(&self, piece: &Piece) -> Face<'_> {
        let count = piece.parts.count_ones() as usize;
        Face { parts: piece.parts, nodes: &self.nodes[piece.first..piece.first + count] }
    }

    pub(crate) fn renumber(&mut self, number: impl FnMut(&mut u32)) {
        self.nodes.iter_mut().for_each(number);
    }

    fn push(&mut self, low: i64, high: i64, face: Face) {
        // Pieces of many bands that are alike become one.
        if low < high
            && let Some(last) = self.pieces.last_mut()
        {
            let nodes = &self.nodes[last.first..];
            if last.high == low && last.parts == face.parts && nodes == face.nodes {
                last.high = high;
                return;
            }
        }
        let first = self.nodes.len();
        self.nodes.extend_from_slice(face.nodes);
        let list = if low < high { &mut self.pieces } else { &mut self.tips };
        list.push(Piece { low, high, parts: face.parts, first });
    }

    /// Calls `meet` with the pieces of both sides that share a part of the line, and its length.
    fn pairs(&self, other: &Self, mut meet: impl FnMut(&Piece, &Piece, i64)) {
        let (mut own, mut there) = (self.pieces.iter().peekable(), other.pieces.iter().peekable());
        while let (Some(one), Some(two)) = (own.peek(), there.peek()) {
            let length = one.high.min(two.high) - one.low.max(two.low);
            if length > 0 {
                meet(one, two, length);
            }
            if one.high <= two.high {
                own.next();
            } else {
                there.next();
            }
        }
    }

    /// Joins the nodes that go on across the border of two tiles. No edge can lie on it, so the
    /// same parts are on both sides.
    pub(crate) fn link(&self, other: &Self, links: &mut Links) {
        self.pairs(other, |one, two, _| {
            debug_assert_eq!(one.parts, two.parts);
            let faces = [self.face(one), other.face(two)];
            for part in bits(one.parts & two.parts) {
                let pair = faces.map(|face| face.node(part));
                if pair[0] != pair[1] {
                    links.same.push(pair);
                }
            }
        });
    }
}

/// The pieces of a node are one part.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub(crate) part: u8,
    /// The first corner that was found.
    pub(crate) place: [i32; 2],
}

/// What was found in a tile. The first nodes are the grounds, and `nodes` begins behind them.
pub(crate) struct Swept {
    pub(crate) nodes: Vec<Node>,
    pub(crate) links: Links,
    /// The area of the pieces that are measured.
    pub(crate) areas: Vec<(u32, Area)>,
    /// Labels by number, with the node at their place.
    pub(crate) labels: Vec<(usize, u32)>,
    /// Places where something is forbidden, with the number of the rule.
    pub(crate) forbidden: Vec<(usize, Point)>,
    /// A place where an outline winds around in both directions.
    pub(crate) twisted: Option<Point>,
    /// The borders: left, right, bottom, top.
    pub(crate) seams: [Seam; 4],
    /// Places of devices, and whether they belong to a black box. One can have pieces of both.
    pub(crate) owned: Vec<(u32, bool)>,
    /// Where a black box does not go together with what is around it.
    pub(crate) clashes: Vec<(Clash, Point)>,
    /// For pieces of a black box a place inside them, with the size of what is around it.
    pub(crate) spots: Vec<(u32, Spot)>,
    /// With more than this only the largest ones are kept.
    most_spots: usize,
}

/// The places in a tile that are kept at first.
const MOST_SPOTS: usize = 1 << 14;

/// A place inside a piece. That in the largest part of it is the best one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Spot {
    size: i64,
    pub(crate) at: Point,
}

/// How many outlines of each layer a black box has around the current place.
struct Inside {
    owner: u32,
    depths: [i32; 64],
    layers: u64,
}

/// One piece of a band.
#[derive(Clone, Copy)]
struct Cut {
    /// The left and right end at the bottom of the band, and at its top.
    bottom: [i64; 2],
    top: [i64; 2],
    sort: u32,
    /// Whether the edge to its left is slanted.
    is_slanted: bool,
    first: usize,
}

impl Swept {
    /// Notes what a piece of a band has to do with black boxes.
    fn note_boxes(&mut self, sort: &Sort, own: Face, cut: &Cut, borders: &Borders, band: [i64; 2]) {
        self.clashes.extend(sort.clash.map(|clash| (clash, [cut.bottom[0], band[0]])));
        for part in bits(sort.parts & borders.owned) {
            let owned = (own.node(part), sort.boxed >> part & 1 == 1);
            if self.owned.last() != Some(&owned) {
                self.owned.push(owned);
            }
        }
        if let Some(spot) = cut.spot(band).filter(|_| borders.probed != 0) {
            let spots = bits(sort.parts & borders.probed).map(|part| (own.node(part), spot));
            self.spots.extend(spots);
        }
        // There are many more places than pieces.
        if self.spots.len() > self.most_spots {
            self.keep_largest_spots();
            self.most_spots = 2 * self.spots.len().max(MOST_SPOTS);
        }
    }

    /// Keeps the largest place of each piece.
    fn keep_largest_spots(&mut self) {
        self.spots.sort_unstable_by_key(|&(node, spot)| (node, std::cmp::Reverse(spot)));
        self.spots.dedup_by_key(|(node, _)| *node);
    }
}

struct Sweep<'a> {
    tile: Box2,
    borders: &'a Borders,
    sorter: Sorter<'a>,
    found: Swept,
    /// How many outlines of each layer are around the current place.
    depths: [i32; 64],
    /// The same for what is outside of black boxes, and for each box.
    insides: Vec<Inside>,
    /// The layers of these.
    drawn: Vec<u64>,
    cuts: Vec<Cut>,
    nodes: Vec<u32>,
    /// The line along the top of the band below.
    below: Seam,
}

/// Sweeps one tile. Its borders are at odd places, where no corner can be. `draw` calls its
/// argument with every outline in the tile, and `labels` are those in it from bottom to top.
pub(crate) fn sweep(
    tile: Box2,
    draw: impl FnOnce(&mut dyn FnMut(Outline)),
    labels: &[(usize, &Label)],
    rules: &Rules,
    borders: &Borders,
) -> Swept {
    let mut edges = Vec::new();
    draw(&mut |outline| clip(tile, outline, &mut edges));
    edges.sort_unstable_by_key(|edge| edge.low);
    let heights = heights(tile, &edges);
    let mut sweep = Sweep {
        tile,
        borders,
        sorter: Sorter::new(rules),
        found: Swept {
            nodes: Vec::new(),
            links: Links::default(),
            areas: Vec::new(),
            labels: Vec::new(),
            forbidden: Vec::new(),
            twisted: None,
            seams: std::array::from_fn(|_| Seam::default()),
            owned: Vec::new(),
            clashes: Vec::new(),
            spots: Vec::new(),
            most_spots: MOST_SPOTS,
        },
        depths: [0; 64],
        insides: Vec::new(),
        drawn: Vec::new(),
        cuts: Vec::new(),
        nodes: Vec::new(),
        below: Seam::default(),
    };
    let grounds = rules.grounds.iter();
    sweep.found.nodes.extend(grounds.map(|ground| Node { part: ground.wire, place: [0, 0] }));
    let mut waiting = edges.into_iter().peekable();
    let mut active: Vec<Edge> = Vec::new();
    for band in heights.windows(2) {
        let band = [band[0], band[1]];
        active.retain(|edge| edge.high > band[0]);
        while let Some(edge) = waiting.next_if(|edge| edge.low <= band[0]) {
            active.push(edge);
        }
        // Edges do not cross inside the band, so their middles are in the right order.
        active.sort_unstable_by_key(|edge| edge.at(band[0]) + edge.at(band[1]));
        sweep.band(band, &active, labels);
    }
    sweep.finish()
}

/// Adds the edges of an outline that matter inside the tile. What lies to its left counts from
/// its left border on.
fn clip(tile: Box2, outline: Outline, edges: &mut Vec<Edge>) {
    let ([left, bottom], [right, top]) = (tile.low, tile.high);
    let count = outline.points.len();
    for at in 0..count {
        let [from, to] =
            [outline.points[at], outline.points[(at + 1) % count]].map(|p| p.map(i64::from));
        if from[1] == to[1] {
            continue;
        }
        // The inside is to the left of an edge that goes up, as outlines run against the clock.
        let winding = if from[1] < to[1] { -1 } else { 1 };
        let (start, end) = if winding < 0 { (from, to) } else { (to, from) };
        let slope = (end[0] - start[0]).signum();
        let Outline { layers, owner, .. } = outline;
        let whole =
            Edge { low: start[1], high: end[1], x: start[0], slope, layers, winding, owner };
        let mut heights = [start[1].max(bottom), end[1].min(top), 0, 0];
        if heights[0] >= heights[1] {
            continue;
        }
        let mut cuts = 2;
        if slope != 0 {
            for border in [left, right] {
                let height = start[1] + (border - start[0]) * slope;
                if height > heights[0] && height < end[1].min(top) {
                    heights[cuts] = height;
                    cuts += 1;
                }
            }
        }
        heights[..cuts].sort_unstable();
        for pair in heights[..cuts].windows(2) {
            let ends = [whole.at(pair[0]), whole.at(pair[1])];
            if ends[0].min(ends[1]) >= right {
                continue;
            }
            let is_left = ends[0].max(ends[1]) <= left;
            let (x, slope) = if is_left { (left, 0) } else { (ends[0], slope) };
            edges.push(Edge { low: pair[0], high: pair[1], x, slope, ..whole });
        }
    }
}

/// The heights at which something changes, with the top and bottom of the tile. The edges are in
/// the order of their lower ends.
fn heights(tile: Box2, edges: &[Edge]) -> Vec<i64> {
    let mut heights = vec![tile.low[1], tile.high[1]];
    heights.extend(edges.iter().flat_map(|edge| [edge.low, edge.high]));
    // The edges at the height of the current one, of each slope.
    let mut beside: [Vec<Edge>; 3] = Default::default();
    for edge in edges {
        for others in &mut beside {
            others.retain(|other| other.high > edge.low);
            for other in others.iter().filter(|other| other.slope != edge.slope) {
                let (low, high) = (edge.low, edge.high.min(other.high));
                // All corners are at even places. So where an edge is at an odd height, its place is
                // odd if it is slanted, and this has no remainder.
                let height = low + (other.at(low) - edge.at(low)) / (edge.slope - other.slope);
                if height > low && height < high {
                    heights.push(height);
                }
            }
        }
        beside[(edge.slope + 1) as usize].push(*edge);
    }
    heights.sort_unstable();
    heights.dedup();
    heights
}

impl Sweep<'_> {
    fn band(&mut self, band: [i64; 2], edges: &[Edge], labels: &[(usize, &Label)]) {
        self.cut(band, edges);
        self.number(band);
        self.note(band, labels);
        let mut above = Seam::default();
        std::mem::swap(&mut above, &mut self.below);
        above.pieces.clear();
        above.tips.clear();
        above.nodes.clear();
        for cut in &self.cuts {
            let face = face(&self.sorter, &self.nodes, cut);
            above.push(cut.top[0], cut.top[1], face);
        }
        self.below = above;
    }

    /// Divides a band into pieces that mean the same everywhere.
    fn cut(&mut self, [low, high]: [i64; 2], edges: &[Edge]) {
        self.cuts.clear();
        let mut layers = 0;
        let ([left, _], [right, _]) = (self.tile.low, self.tile.high);
        let mut start = [left, left];
        let mut is_slanted = false;
        // The layers whose outlines have an edge at the current place.
        let mut changed = 0;
        let has_boxes = edges.iter().any(|edge| edge.owner != 0);
        let mut at = 0;
        loop {
            let here = edges.get(at).map_or([right, right], |edge| [edge.at(low), edge.at(high)]);
            if here != start {
                let sort = if has_boxes { self.mixed_sort() } else { self.sorter.sort(layers) };
                match self.cuts.last_mut() {
                    Some(last) if last.sort == sort => {
                        [last.bottom[1], last.top[1]] = here;
                    }
                    _ => self.cuts.push(Cut {
                        bottom: [start[0], here[0]],
                        top: [start[1], here[1]],
                        sort,
                        is_slanted,
                        first: 0,
                    }),
                }
                start = here;
                changed = 0;
            }
            let Some(edge) = edges.get(at) else { break };
            is_slanted = edge.slope != 0;
            changed |= edge.layers;
            for layer in bits(edge.layers.into()) {
                let depth = &mut self.depths[usize::from(layer)];
                *depth += edge.winding;
                let bit = 1 << layer;
                layers = if *depth == 0 { layers & !bit } else { layers | bit };
            }
            if has_boxes {
                self.enter(edge);
            }
            at += 1;
            let is_last_here =
                edges.get(at).is_none_or(|next| [next.at(low), next.at(high)] != start);
            if is_last_here && self.found.twisted.is_none() {
                let is_twisted =
                    bits(changed.into()).any(|layer| self.depths[usize::from(layer)] < 0);
                self.found.twisted = is_twisted.then_some([start[0], low]);
            }
        }
        // What is open at the right border ends there.
        self.depths = [0; 64];
        self.insides.clear();
    }

    /// Notes an edge of a black box, or of what is outside.
    fn enter(&mut self, edge: &Edge) {
        let found = self.insides.iter().position(|inside| inside.owner == edge.owner);
        let at = found.unwrap_or_else(|| {
            self.insides.push(Inside { owner: edge.owner, depths: [0; 64], layers: 0 });
            self.insides.len() - 1
        });
        let inside = &mut self.insides[at];
        for layer in bits(edge.layers.into()) {
            let depth = &mut inside.depths[usize::from(layer)];
            *depth += edge.winding;
            let bit = 1 << layer;
            inside.layers = if *depth == 0 { inside.layers & !bit } else { inside.layers | bit };
        }
    }

    /// The sort of a place with black boxes.
    fn mixed_sort(&mut self) -> u32 {
        let of = |inside: &Inside| inside.layers;
        let outside = self.insides.iter().find(|inside| inside.owner == 0).map_or(0, of);
        self.drawn.clear();
        self.drawn.push(outside);
        let boxes = self.insides.iter().filter(|inside| inside.owner != 0);
        self.drawn.extend(boxes.map(of).filter(|layers| *layers != 0));
        self.drawn[1..].sort_unstable();
        self.sorter.sort_mixed(&self.drawn)
    }

    /// Gives each part of each piece a node: that of the piece below or beside it, or a new one.
    fn number(&mut self, band: [i64; 2]) {
        self.nodes.clear();
        let mut bottom = Seam::default();
        for cut in &mut self.cuts {
            let sort = &self.sorter.sorts[cut.sort as usize];
            cut.first = self.nodes.len();
            let count = sort.parts.count_ones() as usize;
            self.nodes.resize(cut.first + count, NONE);
            for &(wire, ground) in &sort.grounds {
                self.nodes[cut.first + index(sort.parts, wire)] = ground;
            }
            let [low, high] = cut.bottom;
            if low < high {
                bottom.pieces.push(Piece { low, high, parts: sort.parts, first: cut.first });
            }
        }
        let (below, nodes, same) = (&self.below, &mut self.nodes, &mut self.found.links.same);
        let mut give = |place: usize, node: u32| {
            let own = nodes[place];
            if own == NONE {
                nodes[place] = node;
            } else if own != node && same.last() != Some(&[own, node]) {
                same.push([own, node]);
            }
        };
        below.pairs(&bottom, |under, piece, _| {
            for part in bits(under.parts & piece.parts) {
                let node = below.nodes[under.first + index(under.parts, part)];
                give(piece.first + index(piece.parts, part), node);
            }
        });
        // From right to left only to fill gaps, then from left to right for all.
        for at in (1..self.cuts.len()).rev() {
            self.spread(at, at - 1);
        }
        for at in 0..self.cuts.len() {
            if at > 0 {
                self.spread(at - 1, at);
            }
            let cut = self.cuts[at];
            let parts = self.sorter.sorts[cut.sort as usize].parts;
            for (place, part) in bits(parts).enumerate() {
                let node = &mut self.nodes[cut.first + place];
                if *node == NONE {
                    *node = self.found.nodes.len() as u32;
                    let place = [cut.bottom[0] as i32, band[0] as i32];
                    self.found.nodes.push(Node { part, place });
                }
            }
        }
    }

    /// Gives the nodes of one piece to its neighbour, for the parts that both have.
    fn spread(&mut self, from: usize, to: usize) {
        let [from, to] = [from, to].map(|at| {
            let cut = self.cuts[at];
            (cut.first, self.sorter.sorts[cut.sort as usize].parts)
        });
        for part in bits(from.1 & to.1) {
            let node = self.nodes[from.0 + index(from.1, part)];
            let own = &mut self.nodes[to.0 + index(to.1, part)];
            if *own == NONE {
                *own = node;
            } else if node != NONE && *own != node {
                self.found.links.same.push([*own, node]);
            }
        }
    }

    /// Notes what the pieces of a band connect, where labels are, and what is at the borders.
    fn note(&mut self, [low, high]: [i64; 2], labels: &[(usize, &Label)]) {
        let mut bottom = Seam::default();
        let height = high - low;
        for (at, cut) in self.cuts.iter().enumerate() {
            let sort = &self.sorter.sorts[cut.sort as usize];
            let own = face(&self.sorter, &self.nodes, cut);
            sort.link(own.nodes, &mut self.found.links);
            if let Some(rule) = sort.forbidden {
                self.found.forbidden.push((rule, [cut.bottom[0], low]));
            }
            for part in bits(sort.parts & self.borders.measured) {
                let widths = cut.bottom[1] - cut.bottom[0] + cut.top[1] - cut.top[0];
                let left = cut.bottom[0].min(cut.top[0]);
                let right = cut.bottom[1].max(cut.top[1]);
                let around = Box2 { low: [left, low], high: [right, high] };
                self.found.areas.push((own.node(part), Area::new(height * widths, around)));
            }
            self.found.note_boxes(sort, own, cut, self.borders, [low, high]);
            if at > 0 {
                let before = face(&self.sorter, &self.nodes, &self.cuts[at - 1]);
                let mut length = Length::default();
                *(if cut.is_slanted { &mut length.slanted } else { &mut length.straight }) = height;
                let at = (length, [cut.bottom[0], low]);
                self.borders.meet([before, own], at, TO_THE_RIGHT, &mut self.found.links);
            }
            bottom.push(cut.bottom[0], cut.bottom[1], own);
        }
        let first = labels.partition_point(|(_, label)| label.at[1] < low);
        for &(number, label) in labels[first..].iter().take_while(|(_, label)| label.at[1] <= high)
        {
            for cut in &self.cuts {
                let own = face(&self.sorter, &self.nodes, cut);
                if own.parts & label.parts != 0 && cut.holds(label.at, [low, high]) {
                    let nodes = bits(own.parts & label.parts).map(|part| (number, own.node(part)));
                    self.found.labels.extend(nodes);
                }
            }
        }
        for (seam, cut) in [(0, self.cuts.first()), (1, self.cuts.last())] {
            if let Some(cut) = cut {
                self.found.seams[seam].push(low, high, face(&self.sorter, &self.nodes, cut));
            }
        }
        if low == self.tile.low[1] {
            self.found.seams[2] = bottom;
        } else {
            self.below.link_edges(&bottom, low, self.borders, &mut self.found.links);
        }
    }

    /// Joins the nodes that are one, and numbers them again without gaps.
    fn finish(mut self) -> Swept {
        let mut found = self.found;
        found.seams[3] = std::mem::take(&mut self.below);
        let mut sets = Sets::new(found.nodes.len());
        found.links.same.iter().for_each(|&pair| sets.join(pair));
        let mut numbers = vec![NONE; found.nodes.len()];
        let mut kept = Vec::new();
        for (at, node) in found.nodes.iter().enumerate() {
            // The smallest number of a set comes first.
            if sets.find(at as u32) == at as u32 {
                numbers[at] = kept.len() as u32;
                kept.push(*node);
            }
        }
        let mut number = |node: u32| numbers[sets.find(node) as usize];
        found.nodes = kept;
        found.links.renumber(&mut number);
        found.seams.iter_mut().for_each(|seam| seam.renumber(|node| *node = number(*node)));
        found.areas.iter_mut().for_each(|(node, _)| *node = number(*node));
        found.areas.sort_unstable_by_key(|(node, _)| *node);
        found.areas.dedup_by(|next, kept| {
            let is_same = next.0 == kept.0;
            if is_same {
                kept.1.add(next.1);
            }
            is_same
        });
        found.labels.iter_mut().for_each(|(_, node)| *node = number(*node));
        found.owned.iter_mut().for_each(|(node, _)| *node = number(*node));
        found.owned.sort_unstable();
        found.owned.dedup();
        found.spots.iter_mut().for_each(|(node, _)| *node = number(*node));
        found.keep_largest_spots();
        found
    }
}

impl Seam {
    /// As [`link`](Self::link) for bands, whose nodes already go on behind the line.
    fn link_edges(&self, above: &Self, height: i64, borders: &Borders, links: &mut Links) {
        self.pairs(above, |one, two, length| {
            let faces = [self.face(one), above.face(two)];
            let at = (Length::straight(length), [one.low.max(two.low), height]);
            borders.meet(faces, at, ABOVE, links);
        });
        self.corners(above, height, borders, links);
    }

    /// Notes wires of both bands that have only a point in common.
    fn corners(&self, above: &Self, height: i64, borders: &Borders, links: &mut Links) {
        let mut sides = [Along::new(self), Along::new(above)];
        let mut faces = Vec::new();
        while let Some(at) = sides.iter().filter_map(Along::next_end).min() {
            faces.clear();
            let [below, above] = sides.each_mut().map(|side| side.take(at, &mut faces));
            // Without a tip, only pieces across from each other have no edge in common.
            let is_edge = below.parts == above.parts || below.count == 1 || above.count == 1;
            if is_edge && !below.has_tip && !above.has_tip {
                continue;
            }
            for (place, &one) in faces.iter().enumerate() {
                for &other in &faces[place + 1..] {
                    borders.touch([one, other], [at, height], links);
                }
            }
        }
    }
}

/// Goes along a seam from end to end of its pieces.
struct Along<'a> {
    seam: &'a Seam,
    piece: usize,
    tip: usize,
}

/// What a seam has at a point.
struct Around {
    /// The parts of the first and the last piece.
    parts: [Parts; 2],
    count: usize,
    has_tip: bool,
}

impl<'a> Along<'a> {
    const fn new(seam: &'a Seam) -> Self {
        Self { seam, piece: 0, tip: 0 }
    }

    /// The next point where a piece ends or a tip is.
    fn next_end(&self) -> Option<i64> {
        let end = self.seam.pieces.get(self.piece).map(|piece| piece.high);
        let tip = self.seam.tips.get(self.tip).map(|tip| tip.low);
        end.into_iter().chain(tip).min()
    }

    /// Adds the faces of all pieces that reach the point `at`, and goes on behind it.
    fn take(&mut self, at: i64, faces: &mut Vec<Face<'a>>) -> Around {
        let (seam, first) = (self.seam, faces.len());
        let reach = |piece: &&Piece| piece.low <= at;
        faces.extend(seam.pieces[self.piece..].iter().take_while(reach).map(|one| seam.face(one)));
        let parts = [faces.get(first), faces.last()].map(|face| face.map_or(0, |face| face.parts));
        let count = faces.len() - first;
        let tips = seam.tips[self.tip..].iter().take_while(reach).count();
        faces.extend(seam.tips[self.tip..self.tip + tips].iter().map(|tip| seam.face(tip)));
        self.tip += tips;
        self.piece += usize::from(seam.pieces.get(self.piece).is_some_and(|one| one.high == at));
        Around { parts, count, has_tip: tips > 0 }
    }
}

fn face<'a>(sorter: &Sorter, nodes: &'a [u32], cut: &Cut) -> Face<'a> {
    let parts = sorter.sorts[cut.sort as usize].parts;
    Face { parts, nodes: &nodes[cut.first..cut.first + parts.count_ones() as usize] }
}

impl Cut {
    /// A place inside, if one is at whole units.
    fn spot(&self, [low, high]: [i64; 2]) -> Option<Spot> {
        let y = low.midpoint(high);
        let [left, right] = [0, 1].map(|end: usize| self.side(end, y, [low, high]));
        let x = left.midpoint(right);
        let size = (high - low) * (self.bottom[1] - self.bottom[0] + self.top[1] - self.top[0]);
        (low < y && left < x).then_some(Spot { size, at: [x, y] })
    }

    /// Where its left or right side is at a height.
    const fn side(&self, end: usize, y: i64, [low, high]: [i64; 2]) -> i64 {
        let (bottom, top) = (self.bottom[end], self.top[end]);
        // Slopes are -1, 0 or 1.
        bottom + (top - bottom) / (high - low) * (y - low)
    }

    /// Whether a point lies in the piece or on its border.
    fn holds(&self, [x, y]: Point, band: [i64; 2]) -> bool {
        self.side(0, y, band) <= x && x <= self.side(1, y, band)
    }
}
