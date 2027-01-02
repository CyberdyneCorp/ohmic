//! What touches what: the facts that a sweep collects, and how sets of pieces become one.

use crate::layout::Point;

/// Sets of numbers that can be joined.
#[derive(Clone)]
pub(crate) struct Sets(Vec<u32>);

impl Sets {
    pub(crate) fn new(count: usize) -> Self {
        Self((0..count as u32).collect())
    }

    /// The smallest number of the set.
    pub(crate) fn find(&mut self, mut of: u32) -> u32 {
        while self.0[of as usize] != of {
            let parent = self.0[of as usize];
            self.0[of as usize] = self.0[parent as usize];
            of = parent;
        }
        of
    }

    pub(crate) fn join(&mut self, [one, other]: [u32; 2]) {
        let (one, other) = (self.find(one), self.find(other));
        self.0[one.max(other) as usize] = one.min(other);
    }

    /// For each number the smallest one of its set.
    pub(crate) fn all(&mut self) -> Vec<u32> {
        (0..self.0.len() as u32).map(|number| self.find(number)).collect()
    }

    /// Adds numbers until there are `count`, each of them a set of its own.
    pub(crate) fn grow(&mut self, count: usize) {
        self.0.extend(self.0.len() as u32..count as u32);
    }
}

/// A rectangle of the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Box2 {
    pub(crate) low: Point,
    pub(crate) high: Point,
}

impl Box2 {
    pub(crate) const fn of(point: Point) -> Self {
        Self { low: point, high: point }
    }

    /// The smallest rectangle around this one and a point.
    pub(crate) fn with(self, point: Point) -> Self {
        let Self { low, high } = self;
        Self {
            low: [low[0].min(point[0]), low[1].min(point[1])],
            high: [high[0].max(point[0]), high[1].max(point[1])],
        }
    }

    pub(crate) fn and(self, other: Self) -> Self {
        self.with(other.low).with(other.high)
    }

    pub(crate) fn doubled(self) -> Self {
        Self { low: self.low.map(|value| 2 * value), high: self.high.map(|value| 2 * value) }
    }

    /// Whether a point is inside or on the border.
    pub(crate) fn holds(self, point: Point) -> bool {
        (0..2).all(|axis| (self.low[axis]..=self.high[axis]).contains(&point[axis]))
    }

    /// Whether both share more than a border.
    pub(crate) fn meets(self, other: Self) -> bool {
        (0..2).all(|axis| self.low[axis] < other.high[axis] && other.low[axis] < self.high[axis])
    }
}

/// A length along straight edges, and one along slanted edges, which counts the square root of
/// two times. In half units of the layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Length {
    pub(crate) straight: i64,
    pub(crate) slanted: i64,
}

impl Length {
    pub(crate) const fn straight(length: i64) -> Self {
        Self { straight: length, slanted: 0 }
    }

    pub(crate) const fn add(&mut self, other: Self) {
        self.straight += other.straight;
        self.slanted += other.slanted;
    }

    pub(crate) const fn times(self, factor: i64) -> Self {
        Self { straight: self.straight * factor, slanted: self.slanted * factor }
    }

    /// In units of the layout.
    pub(crate) fn value(self) -> f64 {
        (self.straight as f64 + self.slanted as f64 * std::f64::consts::SQRT_2) / 2.0
    }
}

/// How much a region covers, and the rectangle around it, in half units of the layout.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    /// In quarters of a square unit, twice.
    pub(crate) size: i64,
    low: [i32; 2],
    high: [i32; 2],
}

impl Area {
    pub(crate) fn new(size: i64, around: Box2) -> Self {
        let [low, high] = [around.low, around.high].map(|corner| corner.map(|value| value as i32));
        Self { size, low, high }
    }

    pub(crate) fn add(&mut self, other: Self) {
        self.size += other.size;
        for axis in 0..2 {
            self.low[axis] = self.low[axis].min(other.low[axis]);
            self.high[axis] = self.high[axis].max(other.high[axis]);
        }
    }

    pub(crate) fn around(&self) -> Box2 {
        Box2 { low: self.low.map(i64::from), high: self.high.map(i64::from) }
    }
}

/// Where a wire is, seen from a device.
pub(crate) mod side {
    pub(crate) const LEFT: u8 = 1;
    pub(crate) const RIGHT: u8 = 2;
    pub(crate) const BELOW: u8 = 4;
    pub(crate) const ABOVE: u8 = 8;
}

/// An edge between a device and a wire beside it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Touch {
    pub(crate) body: u32,
    pub(crate) wire: u32,
    pub(crate) length: Length,
    pub(crate) sides: u8,
}

/// Two nodes that touch without being connected by it, and the lowest place where they do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Near {
    pub(crate) nodes: [u32; 2],
    pub(crate) place: Point,
}

/// Facts about nodes. A node is a piece of a wire or of the place of a device.
#[derive(Default)]
pub(crate) struct Links {
    /// Pieces of one wire or device that touch.
    pub(crate) same: Vec<[u32; 2]>,
    /// Pieces of different wires that are connected.
    pub(crate) joined: Vec<[u32; 2]>,
    /// The same between a well and something else, both of a black box alone.
    pub(crate) boxed_wells: Vec<[u32; 2]>,
    /// Devices, and wires at the same place.
    pub(crate) over: Vec<[u32; 2]>,
    pub(crate) touches: Vec<Touch>,
    /// Edges of devices.
    pub(crate) outlines: Vec<(u32, Length)>,
    /// Wires side by side that are connected only where they lie over each other, and pieces of
    /// one wire that have only a corner in common.
    pub(crate) near: Vec<Near>,
}

impl Links {
    /// Gives every node a new number and drops what is there twice.
    pub(crate) fn renumber(&mut self, mut number: impl FnMut(u32) -> u32) {
        self.same.clear();
        for pairs in [&mut self.joined, &mut self.boxed_wells, &mut self.over] {
            pairs.iter_mut().flatten().for_each(|node| *node = number(*node));
            pairs.sort_unstable();
            pairs.dedup();
        }
        for near in &mut self.near {
            near.nodes = near.nodes.map(&mut number);
            near.nodes.sort_unstable();
        }
        self.near.sort_unstable_by_key(|near| (near.nodes, near.place[1], near.place[0]));
        self.near.dedup_by_key(|near| near.nodes);
        for touch in &mut self.touches {
            (touch.body, touch.wire) = (number(touch.body), number(touch.wire));
        }
        self.touches.sort_unstable_by_key(|touch| (touch.body, touch.wire));
        self.touches.dedup_by(|next, kept| {
            let is_same = (next.body, next.wire) == (kept.body, kept.wire);
            if is_same {
                kept.length.add(next.length);
                kept.sides |= next.sides;
            }
            is_same
        });
        for (body, _) in &mut self.outlines {
            *body = number(*body);
        }
        self.outlines.sort_unstable_by_key(|(body, _)| *body);
        self.outlines.dedup_by(|next, kept| {
            let is_same = next.0 == kept.0;
            if is_same {
                kept.1.add(next.1);
            }
            is_same
        });
    }
}
