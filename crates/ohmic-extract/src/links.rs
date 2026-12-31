//! What touches what: the facts that a sweep collects, and how sets of pieces become one.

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

    pub(crate) fn len(&self) -> usize {
        self.0.len()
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

    /// In units of the layout.
    pub(crate) fn value(self) -> f64 {
        (self.straight as f64 + self.slanted as f64 * std::f64::consts::SQRT_2) / 2.0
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

/// Facts about nodes. A node is a piece of a wire or of the place of a device.
#[derive(Default)]
pub(crate) struct Links {
    /// Pieces of one wire or device that touch.
    pub(crate) same: Vec<[u32; 2]>,
    /// Pieces of different wires that are connected.
    pub(crate) joined: Vec<[u32; 2]>,
    /// Devices, and wires at the same place.
    pub(crate) over: Vec<[u32; 2]>,
    pub(crate) touches: Vec<Touch>,
    /// Edges of devices.
    pub(crate) outlines: Vec<(u32, Length)>,
}

impl Links {
    /// Gives every node a new number and drops what is there twice.
    pub(crate) fn renumber(&mut self, mut number: impl FnMut(u32) -> u32) {
        self.same.clear();
        for pairs in [&mut self.joined, &mut self.over] {
            pairs.iter_mut().flatten().for_each(|node| *node = number(*node));
            pairs.sort_unstable();
            pairs.dedup();
        }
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
