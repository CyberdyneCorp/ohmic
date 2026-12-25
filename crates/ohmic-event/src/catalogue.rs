//! The code models and their ports, as a netlist names them.

use ohmic_base::Unknown;

/// One port of a code model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// The name in the documentation.
    pub name: &'static str,
    /// Whether it connects to digital nodes.
    pub digital: bool,
    /// Whether it takes a list in brackets.
    pub list: bool,
    /// Whether it may be left open with `null`.
    pub optional: bool,
}

/// What a port, or one entry of a list, is connected to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    /// A digital node, inverted by `~`.
    Digital {
        /// The node.
        node: Unknown,
        /// Whether the device sees the opposite level.
        inverted: bool,
    },
    /// The voltage from the first to the second node: `%v` and `%vd`.
    Voltage([Unknown; 2]),
    /// The current from the first node through the device to the second one:
    /// `%i` and `%id`.
    Current([Unknown; 2]),
    /// The current that is an unknown already: `%vnam`. Only for inputs.
    Branch(Unknown),
}

const fn digital(name: &'static str) -> PortInfo {
    PortInfo { name, digital: true, list: false, optional: false }
}

const fn analog(name: &'static str) -> PortInfo {
    PortInfo { name, digital: false, list: false, optional: false }
}

const fn list(port: PortInfo) -> PortInfo {
    PortInfo { list: true, ..port }
}

const fn optional(port: PortInfo) -> PortInfo {
    PortInfo { optional: true, ..port }
}

const SINGLE: &[PortInfo] = &[digital("in"), digital("out")];
const GATE: &[PortInfo] = &[list(digital("in")), digital("out")];
const FLIP_FLOP: &[PortInfo] = &storage("clk");
const LATCH: &[PortInfo] = &storage("enable");
const FUNCTION: &[PortInfo] = &[analog("in"), analog("out")];

const fn storage(control: &'static str) -> [PortInfo; 6] {
    [
        digital("data"),
        digital(control),
        optional(digital("set")),
        optional(digital("reset")),
        optional(digital("out")),
        optional(digital("nout")),
    ]
}

/// Every code model with its ports.
const MODELS: &[(&str, &[PortInfo])] = &[
    ("d_inverter", SINGLE),
    ("d_buffer", SINGLE),
    ("d_and", GATE),
    ("d_nand", GATE),
    ("d_or", GATE),
    ("d_nor", GATE),
    ("d_xor", GATE),
    ("d_xnor", GATE),
    ("d_tristate", &[digital("in"), digital("enable"), digital("out")]),
    ("d_dff", FLIP_FLOP),
    ("d_dlatch", LATCH),
    ("d_source", &[list(digital("out"))]),
    ("adc_bridge", &[list(analog("in")), list(digital("out"))]),
    ("dac_bridge", &[list(digital("in")), list(analog("out"))]),
    ("gain", FUNCTION),
    ("limit", FUNCTION),
    ("summer", &[list(analog("in")), analog("out")]),
    ("s_xfer", FUNCTION),
];

/// The ports of a code model, or `None` when there is no such model.
#[must_use]
pub fn ports(kind: &str) -> Option<&'static [PortInfo]> {
    MODELS.iter().find(|(name, _)| *name == kind).map(|(_, ports)| *ports)
}

/// The names of all code models.
pub fn models() -> impl Iterator<Item = &'static str> {
    MODELS.iter().map(|(name, _)| *name)
}
