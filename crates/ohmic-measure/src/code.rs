//! Codes of the diagnostics this crate reports.

/// A `.meas` statement does not follow the grammar.
pub const MALFORMED: &str = "E0801";
/// A `.meas` statement names an analysis or function that is not supported.
pub const UNSUPPORTED: &str = "E0802";
/// A measurement window reaches past the results and was cut short.
pub const WINDOW_CLIPPED: &str = "W0801";
/// Part of a `.meas` statement has no effect.
pub const NO_EFFECT: &str = "W0802";
/// A `.meas` statement takes the real part of a complex signal.
pub const REAL_PART: &str = "W0803";
