//! Stable codes of the messages about schematics.

/// The file is damaged, or no schematic.
pub const DAMAGED: &str = "E1501";
/// The file has the format of a version of KiCad that is not read.
pub const WRONG_VERSION: &str = "E1502";
/// The file of a sheet cannot be read.
pub const MISSING_SHEET: &str = "E1503";
/// The drawing is too large, or a sheet contains itself.
pub const TOO_LARGE: &str = "E1504";
/// A symbol cannot be simulated as it is.
pub const BAD_SYMBOL: &str = "E1505";
/// A symbol has no model.
pub const NO_MODEL: &str = "E1506";
/// The library of a symbol cannot be read, or it lacks the model.
pub const MISSING_MODEL: &str = "E1507";
/// Two nets would have the same name in the netlist.
pub const SAME_NAME: &str = "E1508";
/// A label of a bus is not on a bus.
pub const BAD_BUS: &str = "E1509";
/// A part of the drawing has no effect here.
pub const IGNORED: &str = "W1501";
/// Lines that seem to be connected are not.
pub const NOT_CONNECTED: &str = "W1502";
/// The project beside the drawing cannot be read.
pub const BAD_PROJECT: &str = "W1503";
/// A net has two names, which KiCad follows in another way.
pub const TWO_NAMES: &str = "W1504";
