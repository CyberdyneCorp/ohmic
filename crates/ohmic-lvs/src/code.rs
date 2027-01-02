//! Stable codes of the errors about netlists and rules.

/// The circuit to compare cannot be found.
pub const NO_CELL: &str = "E1601";
/// An element that no layout has, or that is not understood.
pub const NOT_A_DEVICE: &str = "E1602";
/// A subcircuit without a definition, about which no rule says what it is.
pub const UNKNOWN_DEVICE: &str = "E1603";
/// The two netlists, or two places of one, do not agree on what a device is.
pub const UNLIKE_DEVICES: &str = "E1604";
/// An instance has another number of nodes than its subcircuit has ports.
pub const WRONG_PORTS: &str = "E1605";
/// A size that cannot be computed.
pub const BAD_SIZE: &str = "E1606";
/// Two different subcircuits with one name.
pub const DUPLICATE: &str = "E1607";
/// The circuit is too large, or a subcircuit contains itself.
pub const TOO_LARGE: &str = "E1608";
/// Part of a statement that is not read, so that a comparison would miss it.
pub const NOT_READ: &str = "E1609";
/// A statement with rules is wrong.
pub const BAD_RULE: &str = "E1610";
/// A supply pin that Verilog leaves open, or connects in a way that is not clear.
pub const OPEN_SUPPLY: &str = "E1611";
/// A constant in Verilog without a rule that says which net has this level.
pub const NO_LEVEL: &str = "E1612";
/// A pin that the Verilog does not mention.
pub const OPEN_PIN: &str = "W1601";
/// Something that no file tells, such as the order of the bits of a port.
pub const GUESSED: &str = "W1602";
