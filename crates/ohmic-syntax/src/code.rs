//! Stable codes of the diagnostics this crate reports.
//!
//! Codes are never reused for another meaning. `E` codes are errors and `W`
//! codes are warnings.

/// A line starts with `+` but there is no statement to continue.
pub const STRAY_CONTINUATION: &str = "E0101";
/// A quote or brace is not closed.
pub const UNCLOSED_QUOTE: &str = "E0103";
/// Parentheses do not match.
pub const UNBALANCED: &str = "E0104";
/// An expression is glued to a word, as in `n{i}`.
pub const GLUED_EXPRESSION: &str = "E0105";
/// An `=` has no name before it or no value after it.
pub const BAD_ASSIGNMENT: &str = "E0106";
/// A statement lacks its name or its arguments are malformed.
pub const MALFORMED_STATEMENT: &str = "E0107";
/// A `.data` block has no `.enddata`.
pub const UNCLOSED_TABLE: &str = "E0108";
/// A `.control` script was found; scripts are not run.
pub const SCRIPT_SKIPPED: &str = "W0101";
/// Statements follow `.end` and are not read.
pub const TEXT_AFTER_END: &str = "W0102";
/// The title line looks like a statement.
pub const TITLE_IS_STATEMENT: &str = "W0103";
/// A parenthesis at the end of a statement is missing or left over.
pub const LOOSE_PARENTHESIS: &str = "W0104";
/// `/OP` of `PSpice` asks for a listing that is not made.
pub const DETAILS_IGNORED: &str = "W0105";
/// A `.control` block has no `.endc`.
pub const UNCLOSED_SCRIPT: &str = "W0106";
/// An `.endc` closes no block.
pub const STRAY_SCRIPT_END: &str = "W0107";

/// An expression has a syntax error.
pub const EXPRESSION_SYNTAX: &str = "E0201";
/// A number is malformed.
pub const BAD_NUMBER: &str = "E0202";
/// An expression uses a name that has no value here.
pub const UNKNOWN_NAME: &str = "E0203";
/// An expression calls a function that does not exist.
pub const UNKNOWN_FUNCTION: &str = "E0204";
/// A function is called with the wrong number or kind of arguments.
pub const BAD_ARGUMENTS: &str = "E0205";
/// The value of an expression is not a finite number.
pub const NOT_FINITE: &str = "E0206";
/// An expression is too large, or its functions call themselves.
pub const TOO_COMPLEX: &str = "E0207";
/// A voltage or current is used where only constants are allowed.
pub const PROBE_NOT_ALLOWED: &str = "E0208";
/// A known function that is not implemented.
pub const UNSUPPORTED_FUNCTION: &str = "E0209";
/// A function of `s` is not a ratio of polynomials.
pub const NOT_RATIONAL: &str = "E0210";

/// A `.subckt` or `.if` is never closed.
pub const UNCLOSED_BLOCK: &str = "E0301";
/// A closing statement matches no open block.
pub const UNMATCHED_CLOSE: &str = "E0302";
/// Blocks are nested too deeply.
pub const BLOCKS_TOO_DEEP: &str = "E0303";
/// The ports of a subcircuit have defaults, as in digital ones.
pub const UNSUPPORTED_PORTS: &str = "E0304";
/// `.ends` names another subcircuit than the one it ends.
pub const OTHER_NAME_AT_END: &str = "W0301";
