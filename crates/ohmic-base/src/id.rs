//! Typed indices, so a node can never be used as a matrix position.

macro_rules! index {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u32);

        impl $name {
            /// The position in the vector this identifier indexes.
            #[must_use]
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

index! {
    /// A node voltage or branch current. Index 0 is ground.
    ///
    /// Solution and residual vectors include ground, so devices stamp it
    /// without a branch. The matrix leaves it out: unknown `k` is row `k - 1`.
    Unknown
}
index! {
    /// A position in the matrix value array. Slot 0 collects entries in the
    /// row or column of ground and is never read.
    MatrixSlot
}
index! {
    /// A position in the per-iteration device state.
    StateSlot
}
index! {
    /// A position among the values that the event side of a mixed circuit sets.
    DriveSlot
}

impl Unknown {
    /// The reference node.
    pub const GROUND: Self = Self(0);

    /// Whether this is the reference node.
    #[must_use]
    pub const fn is_ground(self) -> bool {
        self.0 == 0
    }
}

impl MatrixSlot {
    /// The slot that discards what is written to it.
    pub const DISCARD: Self = Self(0);
}
