//! Divides the corners of two graphs into cells that may belong together.
//!
//! This is the refinement of colours that all programs for LVS use, in the form of Hopcroft:
//! a cell is only divided when something changed beside it, so that one more decision costs
//! as much as it changes. Both graphs are divided in step. Every cell has as many corners on
//! one side as on the other, at the same places of both orders; where that fails, the
//! graphs differ.

use std::collections::VecDeque;

use crate::graph::Graph;

/// The corners do not fit together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Conflict;

type Outcome = Result<(), Conflict>;

/// A range of both orders.
#[derive(Clone, Copy, Debug)]
struct Cell {
    start: usize,
    len: usize,
}

/// One division, to take it back.
struct Split {
    parent: usize,
    len: usize,
    /// How many cells there were before.
    cells: usize,
}

/// One side: which corner is where.
#[derive(Default)]
struct Order {
    corners: Vec<usize>,
    places: Vec<usize>,
    cells: Vec<usize>,
    /// What each corner has gathered from the cell at work.
    sums: Vec<u64>,
    is_touched: Vec<bool>,
    touched: Vec<usize>,
}

impl Order {
    fn swap(&mut self, a: usize, b: usize) {
        self.corners.swap(a, b);
        self.places[self.corners[a]] = a;
        self.places[self.corners[b]] = b;
    }
}

/// Decides whether two devices may be a pair.
pub(crate) type Agree<'a> = &'a dyn Fn(usize, usize) -> bool;

pub(crate) struct Partition<'g, 'c> {
    graphs: [&'g Graph<'c>; 2],
    agree: Agree<'g>,
    orders: [Order; 2],
    cells: Vec<Cell>,
    queue: VecDeque<usize>,
    is_queued: Vec<bool>,
    splits: Vec<Split>,
}

/// Spreads a label over all bits, so that sums of different labels differ. A collision only
/// leaves a cell too large, which the search then divides.
fn spread(label: u32) -> u64 {
    let mut bits = (u64::from(label) + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    bits ^ (bits >> 31)
}

impl<'g, 'c> Partition<'g, 'c> {
    /// Begins with one cell for each key. Different numbers of corners with one key are a
    /// conflict.
    pub(crate) fn new<K: Ord>(
        graphs: [&'g Graph<'c>; 2],
        keys: &[Vec<K>; 2],
        agree: Agree<'g>,
    ) -> Result<Self, Conflict> {
        let size = graphs[0].len();
        if graphs[1].len() != size || graphs[0].devices != graphs[1].devices {
            return Err(Conflict);
        }
        let orders = [0, 1].map(|side: usize| {
            let mut corners: Vec<usize> = (0..size).collect();
            corners.sort_by(|&a, &b| keys[side][a].cmp(&keys[side][b]));
            let mut places = vec![0; size];
            corners.iter().enumerate().for_each(|(place, &corner)| places[corner] = place);
            Order {
                corners,
                places,
                cells: vec![0; size],
                sums: vec![0; size],
                is_touched: vec![false; size],
                touched: Vec::new(),
            }
        });
        let mut found = Self {
            graphs,
            agree,
            orders,
            cells: Vec::new(),
            queue: VecDeque::new(),
            is_queued: Vec::new(),
            splits: Vec::new(),
        };
        let mut start = 0;
        for place in 0..size {
            let key = |side: usize, place: usize| &keys[side][found.orders[side].corners[place]];
            if key(0, place) != key(1, place) {
                return Err(Conflict);
            }
            if place + 1 == size || key(0, place) != key(0, place + 1) {
                let len = place + 1 - start;
                found.add_cell(Cell { start, len });
                start = place + 1;
            }
        }
        for cell in 0..found.cells.len() {
            found.enqueue(cell);
            found.check_pair(cell)?;
        }
        Ok(found)
    }

    fn add_cell(&mut self, cell: Cell) -> usize {
        let number = self.cells.len();
        self.cells.push(cell);
        self.is_queued.push(false);
        for order in &mut self.orders {
            for place in cell.start..cell.start + cell.len {
                order.cells[order.corners[place]] = number;
            }
        }
        number
    }

    fn enqueue(&mut self, cell: usize) {
        if !std::mem::replace(&mut self.is_queued[cell], true) {
            self.queue.push_back(cell);
        }
    }

    /// The corners of one side in a cell.
    pub(crate) fn members(&self, side: usize, cell: usize) -> &[usize] {
        let Cell { start, len } = self.cells[cell];
        &self.orders[side].corners[start..start + len]
    }

    /// The first cell from `from` on with more than one corner on each side.
    pub(crate) fn open_cell(&self, from: usize) -> Option<usize> {
        (from..self.cells.len()).find(|&cell| self.cells[cell].len > 1)
    }

    pub(crate) fn cell_of(&self, side: usize, corner: usize) -> usize {
        self.orders[side].cells[corner]
    }

    /// A pair of devices must have sizes that agree.
    fn check_pair(&self, cell: usize) -> Outcome {
        let Cell { start, len } = self.cells[cell];
        let [own, other] = [0, 1].map(|side: usize| self.orders[side].corners.get(start).copied());
        match (own, other) {
            (Some(own), Some(other))
                if len == 1 && own < self.graphs[0].devices && !(self.agree)(own, other) =>
            {
                Err(Conflict)
            }
            _ => Ok(()),
        }
    }

    /// Divides cells until all corners of each have the same neighbours. After a conflict
    /// only [`undo`](Self::undo) makes sense.
    pub(crate) fn refine(&mut self) -> Outcome {
        while let Some(cell) = self.queue.pop_front() {
            self.is_queued[cell] = false;
            self.gather(cell);
            let outcome = self.divide();
            for order in &mut self.orders {
                for corner in order.touched.drain(..) {
                    order.sums[corner] = 0;
                    order.is_touched[corner] = false;
                }
            }
            if outcome.is_err() {
                self.queue.clear();
                self.is_queued.fill(false);
                return outcome;
            }
        }
        Ok(())
    }

    /// Adds up for each corner how it is connected to a cell.
    fn gather(&mut self, cell: usize) {
        let Cell { start, len } = self.cells[cell];
        for (order, graph) in self.orders.iter_mut().zip(self.graphs) {
            for place in start..start + len {
                for &(corner, label) in graph.edges(order.corners[place]) {
                    let corner = corner as usize;
                    order.sums[corner] = order.sums[corner].wrapping_add(spread(label));
                    if !std::mem::replace(&mut order.is_touched[corner], true) {
                        order.touched.push(corner);
                    }
                }
            }
            let Order { touched, cells, sums, .. } = order;
            touched.sort_unstable_by_key(|&corner| (cells[corner], sums[corner], corner));
        }
    }

    /// Divides every cell that was touched by what its corners have gathered.
    fn divide(&mut self) -> Outcome {
        let [own, other] = [0, 1].map(|side: usize| {
            let order = &self.orders[side];
            let key = |&corner: &usize| (order.cells[corner], order.sums[corner]);
            order.touched.iter().map(key).collect::<Vec<_>>()
        });
        if own != other {
            return Err(Conflict);
        }
        let mut at = 0;
        for run in own.chunk_by(|a, b| a.0 == b.0) {
            let sizes: Vec<usize> = run.chunk_by(|a, b| a.1 == b.1).map(<[_]>::len).collect();
            self.split(run[0].0, at..at + run.len(), &sizes)?;
            at += run.len();
        }
        Ok(())
    }

    /// Divides a cell: the corners at `range` of the touched ones make groups of these sizes
    /// at its end, and the others stay.
    fn split(&mut self, cell: usize, range: std::ops::Range<usize>, sizes: &[usize]) -> Outcome {
        let Cell { start, len } = self.cells[cell];
        let is_whole = range.len() == len;
        if is_whole && sizes.len() == 1 {
            return Ok(());
        }
        let first = start + len - range.len();
        for order in &mut self.orders {
            let mut places: Vec<usize> =
                order.touched[range.clone()].iter().map(|&corner| order.places[corner]).collect();
            places.sort_unstable();
            for (end, place) in (first..start + len).rev().zip(places.into_iter().rev()) {
                order.swap(place, end);
            }
            for (place, at) in (first..start + len).zip(range.clone()) {
                let corner = order.touched[at];
                order.corners[place] = corner;
                order.places[corner] = place;
            }
        }
        self.splits.push(Split { parent: cell, len, cells: self.cells.len() });
        // The cell keeps what was not touched, or else the first group.
        let kept = if is_whole { sizes[0] } else { len - range.len() };
        self.cells[cell].len = kept;
        let mut parts = vec![cell];
        let mut place = start + kept;
        for &len in &sizes[usize::from(is_whole)..] {
            parts.push(self.add_cell(Cell { start: place, len }));
            place += len;
        }
        // What the largest part would tell follows from the whole cell and the others.
        let largest = parts.iter().copied().max_by_key(|&part| (self.cells[part].len, !part));
        let is_open = self.is_queued[cell];
        for &part in &parts {
            if is_open || Some(part) != largest {
                self.enqueue(part);
            }
        }
        parts.into_iter().try_for_each(|part| self.check_pair(part))
    }

    /// Makes a pair of one corner on each side, which must be in the same cell.
    pub(crate) fn pair(&mut self, corners: [usize; 2]) -> Outcome {
        let cell = self.cell_of(0, corners[0]);
        let Cell { start, len } = self.cells[cell];
        if self.cell_of(1, corners[1]) != cell {
            return Err(Conflict);
        }
        if len == 1 {
            return Ok(());
        }
        let last = start + len - 1;
        for (order, corner) in self.orders.iter_mut().zip(corners) {
            order.swap(order.places[corner], last);
        }
        self.splits.push(Split { parent: cell, len, cells: self.cells.len() });
        self.cells[cell].len -= 1;
        let part = self.add_cell(Cell { start: last, len: 1 });
        self.enqueue(part);
        self.check_pair(part).and_then(|()| self.check_pair(cell)).inspect_err(|_| {
            self.queue.clear();
            self.is_queued.fill(false);
        })
    }

    /// A point to go back to.
    pub(crate) fn mark(&self) -> usize {
        self.splits.len()
    }

    /// Takes all divisions back that came after a mark.
    pub(crate) fn undo(&mut self, mark: usize) {
        while self.splits.len() > mark {
            let Some(Split { parent, len, cells }) = self.splits.pop() else { return };
            let Cell { start, len: kept } = self.cells[parent];
            for order in &mut self.orders {
                for place in start + kept..start + len {
                    order.cells[order.corners[place]] = parent;
                }
            }
            self.cells[parent].len = len;
            self.cells.truncate(cells);
            self.is_queued.truncate(cells);
        }
    }

    /// The partner of each corner of the first side, once every cell is a pair.
    pub(crate) fn partners(&self) -> Vec<usize> {
        let [own, other] = &self.orders;
        own.places.iter().map(|&place| other.corners[place]).collect()
    }
}
