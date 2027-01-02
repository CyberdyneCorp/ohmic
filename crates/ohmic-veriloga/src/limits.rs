//! How large a model may be.

/// Bounds for what a model may ask for before it is refused. They keep a model from
/// an unknown source from using up memory or time, and are far above real models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of all files together. A file counts again whenever it is included.
    pub bytes: usize,
    /// Files, counted in the same way.
    pub files: usize,
    /// Words, numbers and signs that the preprocessor may handle. Text from macros
    /// counts for every step that copies it.
    pub tokens: usize,
    /// Elements of all arrays together.
    pub elements: usize,
    /// Values that a device may calculate, and all devices of a circuit together that
    /// need programs of their own.
    pub values: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bytes: 16 << 20,
            files: 1000,
            tokens: 3_000_000,
            elements: 1 << 20,
            values: 4_000_000,
        }
    }
}

/// How deep files may include each other.
pub(crate) const INCLUDE_DEPTH: usize = 32;
/// How deep texts of files, macros and their arguments may lie in each other.
pub(crate) const TEXT_DEPTH: usize = 100;
/// How deep functions may call each other.
pub(crate) const CALL_DEPTH: usize = 64;
/// How deep modules may lie in each other, as in the digital languages.
pub(crate) const HIERARCHY: usize = 50;
/// How deep statements and parentheses may be nested. Everything that walks a
/// model may recurse, because of this and [`TREE_DEPTH`].
pub(crate) const NESTING: usize = 128;
/// How many operators may depend on each other, as in a sum of so many terms.
pub(crate) const TREE_DEPTH: u16 = 512;
/// How deep statements, expressions and the functions that they call may lie in each other when a
/// device is compiled, all together. [`CALL_DEPTH`] functions could each reach [`NESTING`], and that
/// needs more stack than a thread has.
pub(crate) const LEVELS: usize = 700;
/// Errors that are reported before the compiler gives up.
pub(crate) const PROBLEMS: usize = 20;
/// Warnings that are kept.
pub(crate) const WARNINGS: usize = 100;
