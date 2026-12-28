//! The code models and their ports, as a netlist names them.

use ohmic_base::Unknown;

/// What the nodes of a port mean. The names are those that follow the `%` in a
/// netlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortKind {
    /// `%d`: a digital node.
    Digital,
    /// `%real`: a node of the digital part that has a number instead of a level.
    Real,
    /// `%v`: the voltage of a node.
    Voltage,
    /// `%vd`: the voltage between two nodes.
    VoltageDifference,
    /// `%i`: a current between a node and ground.
    Current,
    /// `%id`: a current between two nodes.
    CurrentDifference,
    /// `%vnam`: the current of a voltage source.
    SourceCurrent,
    /// `%g`: reads a voltage to ground and gives the current there.
    Conductance,
    /// `%gd`: the same between two nodes.
    ConductanceDifference,
    /// `%h`: reads a current to ground and gives the voltage there.
    Resistance,
    /// `%hd`: the same between two nodes.
    ResistanceDifference,
}

impl PortKind {
    /// The kind called `name`, without its `%`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "d" => Self::Digital,
            "real" => Self::Real,
            "v" => Self::Voltage,
            "vd" => Self::VoltageDifference,
            "i" => Self::Current,
            "id" => Self::CurrentDifference,
            "vnam" => Self::SourceCurrent,
            "g" => Self::Conductance,
            "gd" => Self::ConductanceDifference,
            "h" => Self::Resistance,
            "hd" => Self::ResistanceDifference,
            _ => return None,
        })
    }
}

/// One port of a code model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// The name in the documentation.
    pub name: &'static str,
    /// What the nodes can mean. The first is the default.
    pub kinds: &'static [PortKind],
    /// Whether it takes a list in brackets.
    pub list: bool,
    /// Whether it may be left open with `null`.
    pub optional: bool,
}

impl PortInfo {
    /// Whether it connects to digital nodes.
    #[must_use]
    pub fn is_digital(&self) -> bool {
        self.kinds == [PortKind::Digital]
    }

    /// Whether the device drives the nodes of a digital port.
    #[must_use]
    pub fn drives(&self) -> bool {
        matches!(self.name, "out" | "nout" | "data_out" | "freq_out" | "d")
    }

    /// Whether the device reads the nodes of a digital port. That of a `bidi_bridge` does both.
    #[must_use]
    pub fn reads(&self) -> bool {
        self.name == "d" || !self.drives()
    }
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
    /// A node with a real number, whose sign `~` changes.
    Real {
        /// The node.
        node: Unknown,
        /// Whether the device sees the opposite number.
        inverted: bool,
    },
    /// The voltage from the first to the second node: `%v` and `%vd`.
    Voltage([Unknown; 2]),
    /// The current from the first node through the device to the second one:
    /// `%i` and `%id`.
    Current([Unknown; 2]),
    /// The current that is an unknown already: `%vnam`. Only for inputs.
    Branch(Unknown),
    /// Reads the voltage and gives the current between two nodes: `%g` and
    /// `%gd`.
    Conductance([Unknown; 2]),
    /// Reads the current and gives the voltage between two nodes: `%h` and
    /// `%hd`.
    Resistance([Unknown; 2]),
}

const fn port(name: &'static str, kinds: &'static [PortKind]) -> PortInfo {
    PortInfo { name, kinds, list: false, optional: false }
}

const fn digital(name: &'static str) -> PortInfo {
    port(name, &[PortKind::Digital])
}

const fn real(name: &'static str) -> PortInfo {
    port(name, &[PortKind::Real])
}

/// An analog input.
const fn input(name: &'static str) -> PortInfo {
    use PortKind::{Current, CurrentDifference, SourceCurrent, Voltage, VoltageDifference};
    port(name, &[Voltage, VoltageDifference, Current, CurrentDifference, SourceCurrent])
}

/// An analog output.
const fn output(name: &'static str) -> PortInfo {
    use PortKind::{Current, CurrentDifference, Voltage, VoltageDifference};
    port(name, &[Voltage, VoltageDifference, Current, CurrentDifference])
}

/// The same where a node alone means a current.
const fn current(name: &'static str) -> PortInfo {
    use PortKind::{Current, CurrentDifference, Voltage, VoltageDifference};
    port(name, &[Current, CurrentDifference, Voltage, VoltageDifference])
}

/// Two nodes with a current that depends on their voltage.
const fn conductance(name: &'static str) -> PortInfo {
    port(name, &[PortKind::ConductanceDifference])
}

/// Two nodes with a voltage that depends on their current.
const fn resistance(name: &'static str) -> PortInfo {
    port(name, &[PortKind::ResistanceDifference])
}

/// Two nodes whose voltage is read.
const fn difference(name: &'static str) -> PortInfo {
    port(name, &[PortKind::VoltageDifference])
}

/// Two nodes, or one and ground, with such a current.
const fn either_conductance(name: &'static str) -> PortInfo {
    port(name, &[PortKind::ConductanceDifference, PortKind::Conductance])
}

/// One node and ground, or two nodes, with such a current.
const fn supply(name: &'static str) -> PortInfo {
    port(name, &[PortKind::Conductance, PortKind::ConductanceDifference])
}

const fn list(port: PortInfo) -> PortInfo {
    PortInfo { list: true, ..port }
}

const fn optional(port: PortInfo) -> PortInfo {
    PortInfo { optional: true, ..port }
}

const SINGLE: &[PortInfo] = &[digital("in"), digital("out")];
const GATE: &[PortInfo] = &[list(digital("in")), digital("out")];
const FLIP_FLOP: &[PortInfo] = &storage("data", "clk");
const LATCH: &[PortInfo] = &storage("data", "enable");
const TOGGLE: &[PortInfo] = &storage("t", "clk");
const OUTPUT: &[PortInfo] = &[digital("out")];
const FUNCTION: &[PortInfo] = &[input("in"), output("out")];
const COMBINATION: &[PortInfo] = &[list(input("in")), output("out")];
const OSCILLATOR: &[PortInfo] = &[input("cntl_in"), output("out")];
const CLOCK: &[PortInfo] = &[input("cntl_in"), digital("out")];
const METER: &[PortInfo] =
    &[port("in", &[PortKind::Voltage, PortKind::VoltageDifference]), output("out")];
const CAPACITOR: &[PortInfo] = &[port("cap", &[PortKind::ResistanceDifference])];
const INDUCTOR: &[PortInfo] = &[conductance("ind")];
/// What `seegen` can read.
const CONTROL: [PortKind; 4] = [
    PortKind::Voltage,
    PortKind::VoltageDifference,
    PortKind::Current,
    PortKind::CurrentDifference,
];
/// Both ends of a line, each with a second port that measures its voltage.
const LINE: &[PortInfo] =
    &[resistance("in"), resistance("out"), difference("V1sens"), difference("V2sens")];
/// The near and the far end of the first line, the far and the near end of the
/// second one, and the ports that measure there.
const PAIR: &[PortInfo] = &[
    resistance("p1"),
    resistance("p2"),
    resistance("p3"),
    resistance("p4"),
    difference("p1s"),
    difference("p2s"),
    difference("p3s"),
    difference("p4s"),
];
/// `spice2poly` has nodes in pairs, as the sources of SPICE2.
const POLYNOMIAL: &[PortInfo] = &[
    list(port(
        "in",
        &[PortKind::VoltageDifference, PortKind::CurrentDifference, PortKind::SourceCurrent],
    )),
    port("out", &[PortKind::VoltageDifference, PortKind::CurrentDifference]),
];
/// `multi_input_pwl` measures between two nodes only.
const GATE_CURVE: &[PortInfo] = &[
    list(port("in", &[PortKind::VoltageDifference, PortKind::CurrentDifference])),
    port("out", &[PortKind::VoltageDifference, PortKind::CurrentDifference]),
];

const fn storage(data: &'static str, control: &'static str) -> [PortInfo; 6] {
    let [set, reset, out, nout] = STORAGE_END;
    [digital(data), digital(control), set, reset, out, nout]
}

/// Storage with two data inputs.
const fn pair(data: [&'static str; 2], control: &'static str) -> [PortInfo; 7] {
    let [set, reset, out, nout] = STORAGE_END;
    [digital(data[0]), digital(data[1]), digital(control), set, reset, out, nout]
}

const STORAGE_END: [PortInfo; 4] = [
    optional(digital("set")),
    optional(digital("reset")),
    optional(digital("out")),
    optional(digital("nout")),
];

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
    ("d_jkff", &pair(["j", "k"], "clk")),
    ("d_tff", TOGGLE),
    ("d_srff", &pair(["s", "r"], "clk")),
    ("d_srlatch", &pair(["s", "r"], "enable")),
    ("d_pullup", OUTPUT),
    ("d_pulldown", OUTPUT),
    ("d_open_c", SINGLE),
    ("d_open_e", SINGLE),
    ("d_fdiv", &[digital("freq_in"), digital("freq_out")]),
    ("d_lut", GATE),
    ("d_genlut", &[list(digital("in")), list(digital("out"))]),
    (
        "d_state",
        &[
            optional(list(digital("in"))),
            digital("clk"),
            optional(digital("reset")),
            list(digital("out")),
        ],
    ),
    (
        "d_ram",
        &[
            list(digital("data_in")),
            list(digital("data_out")),
            list(digital("address")),
            digital("write_en"),
            list(digital("select")),
        ],
    ),
    ("d_source", &[list(digital("out"))]),
    ("adc_bridge", &[list(input("in")), list(digital("out"))]),
    ("dac_bridge", &[list(digital("in")), list(output("out"))]),
    ("bidi_bridge", &[list(supply("a")), list(digital("d")), optional(list(digital("dir")))]),
    ("d_to_real", &[digital("in"), optional(digital("enable")), real("out")]),
    ("real_delay", &[real("in"), digital("clk"), real("out")]),
    ("real_gain", &[real("in"), real("out")]),
    ("real_to_v", &[real("in"), output("out")]),
    ("d_osc", CLOCK),
    ("d_pwm", CLOCK),
    ("gain", FUNCTION),
    ("summer", COMBINATION),
    ("spice2poly", POLYNOMIAL),
    ("mult", COMBINATION),
    ("divide", &[input("num"), input("den"), output("out")]),
    ("limit", FUNCTION),
    ("climit", &[input("in"), input("cntl_upper"), input("cntl_lower"), output("out")]),
    (
        "ilimit",
        &[input("in"), optional(supply("pos_pwr")), optional(supply("neg_pwr")), supply("out")],
    ),
    ("pwl", FUNCTION),
    ("multi_input_pwl", GATE_CURVE),
    ("hyst", FUNCTION),
    ("slew", FUNCTION),
    ("int", FUNCTION),
    ("d_dt", FUNCTION),
    ("s_xfer", FUNCTION),
    ("delay", &[input("in"), output("out"), optional(input("cntrl"))]),
    ("sine", OSCILLATOR),
    ("triangle", OSCILLATOR),
    ("square", OSCILLATOR),
    (
        "oneshot",
        &[input("clk"), optional(input("cntl_in")), optional(input("clear")), output("out")],
    ),
    (
        "seegen",
        &[
            optional(port("ctrl", &CONTROL)),
            optional(port("mon", &[PortKind::Voltage])),
            list(port("out", &[PortKind::Current, PortKind::CurrentDifference])),
        ],
    ),
    ("astate", FUNCTION),
    ("xfer", FUNCTION),
    ("pwlts", &[output("out")]),
    ("filesource", &[list(output("out"))]),
    ("table2d", &[input("inx"), input("iny"), current("out")]),
    ("table3d", &[input("inx"), input("iny"), input("inz"), current("out")]),
    ("ota", &[conductance("inp"), supply("out")]),
    (
        "potentiometer",
        &[
            port("r0", &[PortKind::Conductance]),
            port("wiper", &[PortKind::Conductance]),
            port("r1", &[PortKind::Conductance]),
        ],
    ),
    ("memristor", &[conductance("memris")]),
    ("sidiode", &[conductance("ds")]),
    ("aswitch", &[input("cntl_in"), conductance("out")]),
    ("pswitch", &[either_conductance("cntl_in"), conductance("out")]),
    ("zener", &[conductance("z")]),
    ("core", &[either_conductance("mc")]),
    (
        "lcouple",
        &[
            port("l", &[PortKind::ResistanceDifference, PortKind::Resistance]),
            port("mmf_out", &[PortKind::ResistanceDifference]),
        ],
    ),
    // The second names are those of the first XSPICE.
    ("capacitoric", CAPACITOR),
    ("capacitor", CAPACITOR),
    ("inductoric", INDUCTOR),
    ("inductor", INDUCTOR),
    ("tline", LINE),
    ("cpline", PAIR),
    ("mlin", LINE),
    ("cpmlin", PAIR),
    ("msopen", &[conductance("p1")]),
    ("cmeter", METER),
    ("lmeter", METER),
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
