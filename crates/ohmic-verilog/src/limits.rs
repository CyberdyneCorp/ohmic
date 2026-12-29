//! How large a module may be, and how long it may run.

/// Bounds for one instance in a netlist, with all modules inside it. They keep a module from an
/// unknown source from using up memory or time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bits of all signals and memories together.
    pub bits: usize,
    /// Statements, operators and instances after the hierarchy, tasks and generated parts are
    /// written out.
    pub parts: usize,
    /// Calculations at one point of time. A model that needs more has probably no end there.
    pub work: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { bits: 1 << 28, parts: 4_000_000, work: 200_000_000 }
    }
}

/// The widest vector, in bits.
pub(crate) const WIDEST: u32 = 1 << 16;
/// The widest vector that is multiplied or divided, as this takes the square of the width.
pub(crate) const WIDEST_PRODUCT: u32 = 1 << 12;
/// How deep statements, expressions and parts of modules may be nested in the text.
pub(crate) const NESTING: usize = 100;
/// How many operators may depend on each other, as in a sum of so many terms.
pub(crate) const HEIGHT: u16 = 400;
/// How deep instances, tasks and functions may lie in each other.
pub(crate) const HIERARCHY: usize = 50;
/// The depth of all expressions in functions that call each other, together.
pub(crate) const CALL_HEIGHT: u32 = 1200;
/// Bytes of texts that a module may write at one point of time.
pub(crate) const TEXT: usize = 1 << 20;
/// How much may wait for a later time in one instance: events, and as much again for each 64 bits of
/// the values that they bring.
pub(crate) const WAITING: usize = 1 << 20;
/// How many parts of `fork` may run in one instance beside the first one of each.
pub(crate) const COPIES: usize = 1 << 16;
/// How many events one assertion may follow at the same time.
pub(crate) const ATTEMPTS: usize = 1 << 16;
/// How many mailboxes, semaphores and objects of processes one instance may make.
pub(crate) const OBJECTS: usize = 1 << 20;
/// How deep statements, expressions and the functions and tasks that they use may lie in each other,
/// all together. This bounds the stack of the compiler.
pub(crate) const LEVELS: usize = 700;
