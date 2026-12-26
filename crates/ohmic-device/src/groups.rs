//! Sets of numbered things that are connected with each other.

/// Sets of the numbers below a limit, each known by its smallest member. At
/// first every number is alone.
#[derive(Clone, Debug, Default)]
pub struct Groups(Vec<usize>);

impl Groups {
    /// Groups of the numbers below `size`.
    #[must_use]
    pub fn new(size: usize) -> Self {
        Self((0..size).collect())
    }

    /// Adds one number, the next, as a group of its own.
    pub fn push(&mut self) {
        self.0.push(self.0.len());
    }

    /// The smallest member of the group of `member`.
    pub fn of(&mut self, mut member: usize) -> usize {
        while self.0[member] != member {
            // Halving the path keeps later searches short.
            self.0[member] = self.0[self.0[member]];
            member = self.0[member];
        }
        member
    }

    /// Makes one group of the groups of `a` and `b`.
    pub fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_groups_are_known_by_their_smallest_member() {
        let mut groups = Groups::new(4);
        groups.push();
        groups.join(4, 3);
        groups.join(1, 2);
        assert_eq!([0, 1, 2, 3, 4].map(|k| groups.of(k)), [0, 1, 1, 3, 3]);
        groups.join(2, 4);
        assert_eq!([0, 1, 2, 3, 4].map(|k| groups.of(k)), [0, 1, 1, 1, 1]);
    }
}
