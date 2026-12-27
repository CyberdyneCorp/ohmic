//! The types of `U` devices and their nodes.

use crate::logic::Level;
use crate::model::Function;
use crate::quantizer::MOST_BITS;

use super::{Data, Trigger};

/// Most inputs of one gate, and most gates or bits of one device.
const LARGEST: f64 = 4096.0;
/// Most bits that a memory or a logic array may have.
const MOST_CONTENTS: usize = 1 << 24;

/// Gates that share a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Gates {
    pub(crate) function: Function,
    /// Whether the outputs are inverted.
    pub(crate) inverted: bool,
    /// Inputs of each gate.
    pub(crate) width: usize,
    pub(crate) count: usize,
    /// Combines the outputs of all gates into one.
    pub(crate) second: Option<Function>,
    /// Whether an input follows that switches the outputs off.
    pub(crate) has_enable: bool,
}

/// What a device is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Gates(Gates),
    /// Flip-flops or latches with common control inputs.
    Flops {
        trigger: Trigger,
        data: Data,
        count: usize,
    },
    /// Resistors to a constant level.
    Pull {
        level: Level,
        count: usize,
    },
    /// A buffer that passes every pulse on.
    DelayLine,
    /// Signals for so many nodes.
    Stimulus {
        width: usize,
    },
    /// `LOGICEXP`: outputs that are functions of the inputs.
    Expressions {
        inputs: usize,
        outputs: usize,
    },
    /// `PINDLY`: outputs that follow an input each, and more inputs that say
    /// how fast.
    Paths {
        paths: usize,
        enables: usize,
        references: usize,
    },
    /// `CONSTRAINT`: limits for the inputs.
    Checks {
        inputs: usize,
    },
    /// `ROM`, or `RAM` if one can write to it.
    Memory {
        lines: usize,
        width: usize,
        is_writable: bool,
    },
    Array(Array),
    /// `ADC`
    ToDigital {
        bits: usize,
    },
    /// `DAC`
    ToAnalog {
        bits: usize,
    },
    /// `NBTG` or `PBTG`: joins two nodes while its gate has this level.
    Transfer {
        closed: Level,
    },
}

/// A programmable logic array: gates that each have some of the inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Array {
    pub(crate) function: Function,
    pub(crate) inverted: bool,
    pub(crate) inputs: usize,
    pub(crate) outputs: usize,
    /// Whether a gate can have the complement of each input, too.
    pub(crate) has_complements: bool,
}

/// What `DATA` or a file has to fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// A memory with so many words of so many bits.
    Words {
        /// The number of words.
        count: usize,
        /// The bits of each.
        width: usize,
    },
    /// The connections of a logic array.
    Connections {
        /// The inputs of the array.
        inputs: usize,
        /// Its gates, one for each output.
        gates: usize,
        /// Whether the complement of each input follows it.
        has_complements: bool,
    },
}

impl Program {
    /// The number of bits.
    #[must_use]
    pub const fn bits(&self) -> usize {
        match *self {
            Self::Words { count, width } => count * width,
            Self::Connections { inputs, gates, has_complements } => {
                (inputs << has_complements as usize) * gates
            }
        }
    }
}

/// A type of `U` device with its parameters, such as `NAND(3)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub(crate) part: Part,
}

impl Shape {
    /// A stimulus for `width` nodes.
    #[must_use]
    pub const fn stimulus(width: usize) -> Self {
        Self { part: Part::Stimulus { width } }
    }

    /// The type `name` with the numbers in parentheses after it. The error is a
    /// reason ready to print.
    pub fn new(name: &str, params: &[f64]) -> Result<Self, String> {
        let count = |expected: &[&str]| -> Result<[usize; 2], String> {
            if params.len() != expected.len() {
                let usage = if expected.is_empty() {
                    format!("`{name}` has no parameters")
                } else {
                    format!("write `{name}({})`", expected.join(", "))
                };
                return Err(usage);
            }
            let is_good = |value: &f64| value.fract() == 0.0 && (1.0..=LARGEST).contains(value);
            if let Some(bad) = params.iter().find(|value| !is_good(value)) {
                return Err(format!(
                    "the parameters of `{name}` are whole numbers from 1 to {LARGEST}, not {bad}"
                ));
            }
            let at = |index: usize| params.get(index).map_or(1, |value| *value as usize);
            Ok([at(0), at(1)])
        };
        const BITS: &[&str] = &["number of flip-flops"];
        let flops = |trigger, data| -> Result<Part, String> {
            Ok(Part::Flops { trigger, data, count: count(BITS)?[0] })
        };
        let pull = |level| -> Result<Part, String> {
            Ok(Part::Pull { level, count: count(&["number of resistors"])?[0] })
        };
        let part = match name {
            "dff" => flops(Trigger::Edge, Data::D)?,
            "jkff" => flops(Trigger::FallingEdge, Data::Jk)?,
            "dffde" => flops(Trigger::BothEdges, Data::D)?,
            "jkffde" => flops(Trigger::BothEdges, Data::Jk)?,
            "dltch" => flops(Trigger::Gate, Data::D)?,
            "srff" => flops(Trigger::Gate, Data::Sr)?,
            "pullup" => pull(Level::One)?,
            "pulldn" => pull(Level::Zero)?,
            "dlyline" => {
                count(&[])?;
                Part::DelayLine
            }
            "constraint" => Part::Checks { inputs: count(&["number of inputs"])?[0] },
            "logicexp" => {
                let [inputs, outputs] = count(&["number of inputs", "number of outputs"])?;
                Part::Expressions { inputs, outputs }
            }
            "pindly" => paths(params)?,
            "rom" | "ram" => {
                let [lines, width] = count(&["number of address lines", "number of outputs"])?;
                memory(lines, width, name == "ram")?
            }
            "adc" => Part::ToDigital { bits: converter(count(&["number of bits"])?[0])? },
            "dac" => Part::ToAnalog { bits: converter(count(&["number of bits"])?[0])? },
            "nbtg" | "pbtg" => {
                count(&[])?;
                Part::Transfer { closed: if name == "nbtg" { Level::One } else { Level::Zero } }
            }
            "fstim" => Part::Stimulus { width: count(&["number of outputs"])?[0] },
            _ if name.starts_with("pl") && array(name).is_some() => {
                let [inputs, outputs] = count(&["number of inputs", "number of outputs"])?;
                sized_array(name, inputs, outputs)?
            }
            _ => match gates(name) {
                Some((gates, params)) => {
                    let [first, second] = count(params)?;
                    Part::Gates(gates.sized(first, second))
                }
                None => return Err(format!("there is no digital device `{name}`")),
            },
        };
        Ok(Self { part })
    }

    /// The number of inputs, which come first among the nodes.
    #[must_use]
    pub const fn inputs(&self) -> usize {
        match self.part {
            Part::Gates(gates) => gates.width * gates.count + gates.has_enable as usize,
            Part::Flops { trigger, data, count } => trigger.controls() + data.inputs() * count,
            Part::Pull { .. } | Part::Stimulus { .. } => 0,
            Part::DelayLine => 1,
            Part::Expressions { inputs, .. } | Part::Checks { inputs } => inputs,
            Part::Paths { paths, enables, references } => paths + enables + references,
            Part::Memory { lines, width, is_writable } => {
                if is_writable {
                    2 + lines + width
                } else {
                    1 + lines
                }
            }
            Part::Array(array) => array.inputs,
            Part::ToDigital { .. } | Part::Transfer { .. } => 1,
            Part::ToAnalog { bits } => bits,
        }
    }

    /// The number of analog nodes, which come before the inputs.
    #[must_use]
    pub const fn analog(&self) -> usize {
        match self.part {
            Part::ToDigital { .. } | Part::ToAnalog { .. } => 3,
            _ => 0,
        }
    }

    /// Whether it joins its two outputs instead of driving them.
    #[must_use]
    pub const fn is_transfer(&self) -> bool {
        matches!(self.part, Part::Transfer { .. })
    }

    /// Whether that happens when its gate is one, and not when it is zero.
    #[must_use]
    pub const fn closes_at_one(&self) -> bool {
        matches!(self.part, Part::Transfer { closed: Level::One })
    }

    /// Whether it plays signals from a file.
    #[must_use]
    pub const fn is_stimulus(&self) -> bool {
        matches!(self.part, Part::Stimulus { .. })
    }

    /// What `DATA` or a file has to fill, if there is anything.
    #[must_use]
    pub const fn program(&self) -> Option<Program> {
        match self.part {
            Part::Memory { lines, width, .. } => Some(Program::Words { count: 1 << lines, width }),
            Part::Array(Array { inputs, outputs, has_complements, .. }) => {
                Some(Program::Connections { inputs, gates: outputs, has_complements })
            }
            _ => None,
        }
    }

    /// The places of the enable nodes of a `PINDLY` among its inputs.
    #[must_use]
    pub const fn enables(&self) -> std::ops::Range<usize> {
        match self.part {
            Part::Paths { paths, enables, .. } => paths..paths + enables,
            _ => 0..0,
        }
    }

    /// The section that such a device cannot do without, for one that has
    /// sections at all.
    #[must_use]
    pub const fn section(&self) -> Option<&'static str> {
        match self.part {
            Part::Expressions { .. } => Some("LOGIC:"),
            Part::Paths { .. } => Some("PINDLY:` or `TRISTATE:"),
            Part::Checks { .. } => Some("SETUP_HOLD:`, `WIDTH:`, `FREQ:` or `GENERAL:"),
            _ => None,
        }
    }

    /// The number of outputs.
    #[must_use]
    pub const fn outputs(&self) -> usize {
        match self.part {
            Part::Gates(gates) if gates.second.is_some() => 1,
            Part::Gates(Gates { count, .. }) | Part::Pull { count, .. } => count,
            Part::Flops { count, .. } => 2 * count,
            Part::DelayLine => 1,
            Part::Stimulus { width } => width,
            Part::Expressions { outputs, .. } => outputs,
            Part::Paths { paths, .. } => paths,
            Part::Checks { .. } | Part::ToAnalog { .. } => 0,
            Part::Memory { width, .. } => width,
            Part::Array(array) => array.outputs,
            // The status and the range come first.
            Part::ToDigital { bits } => 2 + bits,
            Part::Transfer { .. } => 2,
        }
    }

    /// Whether it can stop driving its outputs.
    pub(crate) const fn can_switch_off(&self) -> bool {
        match self.part {
            Part::Gates(gates) => gates.has_enable,
            Part::Memory { .. } | Part::Transfer { .. } => true,
            _ => false,
        }
    }

    /// The type of its timing model, if it has one.
    #[must_use]
    pub const fn timing(&self) -> Option<&'static str> {
        match self.part {
            Part::Gates(Gates { has_enable: true, .. }) => Some("utgate"),
            Part::Gates(_) | Part::Expressions { .. } => Some("ugate"),
            Part::Flops { trigger: Trigger::Gate, .. } => Some("ugff"),
            Part::Flops { .. } => Some("ueff"),
            Part::Pull { .. }
            | Part::Stimulus { .. }
            | Part::Paths { .. }
            | Part::Checks { .. } => None,
            Part::DelayLine => Some("udly"),
            Part::Memory { is_writable: false, .. } => Some("urom"),
            Part::Memory { is_writable: true, .. } => Some("uram"),
            Part::Array(_) => Some("upld"),
            Part::ToDigital { .. } => Some("uadc"),
            Part::ToAnalog { .. } => Some("udac"),
            Part::Transfer { .. } => Some("ubtg"),
        }
    }
}

impl Gates {
    /// The same with the sizes that the parameters give, which mean the inputs
    /// of a gate only where that number is free.
    const fn sized(self, first: usize, second: usize) -> Self {
        if self.width == 0 {
            Self { width: first, count: second, ..self }
        } else {
            Self { count: first, ..self }
        }
    }
}

/// The size of a converter.
fn converter(bits: usize) -> Result<usize, String> {
    if bits <= MOST_BITS {
        return Ok(bits);
    }
    Err(format!("a converter has up to {MOST_BITS} bits, not {bits}"))
}

fn memory(lines: usize, width: usize, is_writable: bool) -> Result<Part, String> {
    // A shift would drop bits, above all where `usize` has only 32 of them.
    let words = u32::try_from(lines).ok().and_then(|lines| 1_usize.checked_shl(lines));
    let bits = words.and_then(|words| words.checked_mul(width));
    if bits.is_some_and(|bits| bits <= MOST_CONTENTS) {
        return Ok(Part::Memory { lines, width, is_writable });
    }
    Err(format!(
        "{lines} address lines and {width} outputs need too much memory; it may have \
         {MOST_CONTENTS} bits"
    ))
}

/// The gates of the logic array called `name`: `pl`, the gate, and `c` with
/// complements.
fn array(name: &str) -> Option<(Function, bool, bool)> {
    let gate = name.strip_prefix("pl")?;
    let plain = gate.strip_suffix('c');
    let (function, inverted) = match plain.unwrap_or(gate) {
        "and" => (Function::And, false),
        "nand" => (Function::And, true),
        "or" => (Function::Or, false),
        "nor" => (Function::Or, true),
        "xor" => (Function::Xor, false),
        "nxor" => (Function::Xor, true),
        _ => return None,
    };
    Some((function, inverted, plain.is_some()))
}

fn sized_array(name: &str, inputs: usize, outputs: usize) -> Result<Part, String> {
    let Some((function, inverted, has_complements)) = array(name) else {
        return Err(format!("there is no digital device `{name}`"));
    };
    let array = Array { function, inverted, inputs, outputs, has_complements };
    let shape = Shape { part: Part::Array(array) };
    if shape.program().is_some_and(|program| program.bits() > MOST_CONTENTS) {
        return Err(format!("a logic array has up to {MOST_CONTENTS} connections"));
    }
    Ok(shape.part)
}

/// A `PINDLY`, which may have no enables and no references.
fn paths(params: &[f64]) -> Result<Part, String> {
    let is_good =
        |least: f64, value: f64| value.fract() == 0.0 && (least..=LARGEST).contains(&value);
    match *params {
        [paths, enables, references]
            if is_good(1.0, paths) && is_good(0.0, enables) && is_good(0.0, references) =>
        {
            let [paths, enables, references] =
                [paths, enables, references].map(|value| value as usize);
            Ok(Part::Paths { paths, enables, references })
        }
        [_, _, _] => Err(format!(
            "the parameters of `pindly` are whole numbers up to {LARGEST}, the first one from 1"
        )),
        _ => {
            Err("write `pindly(number of paths, number of enables, number of references)`"
                .to_owned())
        }
    }
}

/// The gates called `name` and the parameters that they take. A width of zero
/// stands for a parameter.
fn gates(name: &str) -> Option<(Gates, &'static [&'static str])> {
    const WIDTH: &str = "inputs of a gate";
    const COUNT: &str = "number of gates";
    let compound = match name {
        "ao" | "aoi" => Some((Function::And, Function::Or)),
        "oa" | "oai" => Some((Function::Or, Function::And)),
        _ => None,
    };
    if let Some((function, second)) = compound {
        let (inverted, second) = (name.ends_with('i'), Some(second));
        let gates = Gates { function, inverted, width: 0, count: 1, second, has_enable: false };
        return Some((gates, &[WIDTH, COUNT]));
    }
    let array = name.strip_suffix('a');
    let name = array.unwrap_or(name);
    let enabled = name.strip_suffix('3');
    let base = enabled.unwrap_or(name);
    let (function, width) = match base {
        "and" | "nand" => (Function::And, 0),
        "or" | "nor" => (Function::Or, 0),
        "xor" | "nxor" => (Function::Xor, 2),
        "buf" | "inv" => (Function::Or, 1),
        _ => return None,
    };
    let inverted = base == "inv" || base.starts_with('n');
    let params: &[&str] = match (width, array.is_some()) {
        (0, true) => &[WIDTH, COUNT],
        (0, false) => &[WIDTH],
        (_, true) => &[COUNT],
        (_, false) => &[],
    };
    let has_enable = enabled.is_some();
    Some((Gates { function, inverted, width, count: 1, second: None, has_enable }, params))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names, the values of the parameters, then inputs, outputs and the timing
    /// model.
    const NODES: [(&str, &[f64], usize, usize, &str); 34] = [
        ("buf inv", &[], 1, 1, "ugate"),
        ("bufa inva", &[4.0], 4, 4, "ugate"),
        ("buf3 inv3", &[], 2, 1, "utgate"),
        ("buf3a inv3a", &[4.0], 5, 4, "utgate"),
        ("and nand or nor", &[3.0], 3, 1, "ugate"),
        ("anda nanda ora nora", &[3.0, 2.0], 6, 2, "ugate"),
        ("and3 nand3 or3 nor3", &[3.0], 4, 1, "utgate"),
        ("and3a nand3a or3a nor3a", &[3.0, 2.0], 7, 2, "utgate"),
        ("xor nxor", &[], 2, 1, "ugate"),
        ("xora nxora", &[4.0], 8, 4, "ugate"),
        ("xor3 nxor3", &[], 3, 1, "utgate"),
        ("xor3a nxor3a", &[4.0], 9, 4, "utgate"),
        ("ao oa aoi oai", &[3.0, 2.0], 6, 1, "ugate"),
        ("dff", &[2.0], 5, 4, "ueff"),
        ("jkff", &[2.0], 7, 4, "ueff"),
        ("dffde", &[2.0], 7, 4, "ueff"),
        ("jkffde", &[1.0], 7, 2, "ueff"),
        ("dltch", &[2.0], 5, 4, "ugff"),
        ("srff", &[2.0], 7, 4, "ugff"),
        ("pullup", &[3.0], 0, 3, ""),
        ("pulldn", &[3.0], 0, 3, ""),
        ("dlyline", &[], 1, 1, "udly"),
        ("srff", &[1.0], 5, 2, "ugff"),
        ("logicexp", &[14.0, 8.0], 14, 8, "ugate"),
        ("pindly", &[3.0, 1.0, 2.0], 6, 3, ""),
        ("constraint", &[4.0], 4, 0, ""),
        ("rom", &[5.0, 8.0], 6, 8, "urom"),
        ("ram", &[5.0, 8.0], 15, 8, "uram"),
        ("pland plor plxor plnand plnor plnxor", &[3.0, 8.0], 3, 8, "upld"),
        ("plandc plorc plxorc plnandc plnorc plnxorc", &[3.0, 8.0], 3, 8, "upld"),
        ("adc", &[4.0], 1, 6, "uadc"),
        ("dac", &[4.0], 4, 0, "udac"),
        ("nbtg pbtg", &[], 1, 2, "ubtg"),
        ("fstim", &[3.0], 0, 3, ""),
    ];

    #[test]
    fn every_type_has_its_nodes() {
        for (names, params, inputs, outputs, timing) in NODES {
            for name in names.split(' ') {
                let shape = Shape::new(name, params).unwrap();
                let found = (shape.inputs(), shape.outputs(), shape.timing().unwrap_or(""));
                assert_eq!(found, (inputs, outputs, timing), "{name}");
            }
        }
    }

    #[test]
    fn programs_have_a_size() {
        let bits = |name: &str, params: &[f64]| {
            Shape::new(name, params).unwrap().program().map(|program| program.bits())
        };
        assert_eq!(bits("rom", &[8.0, 8.0]), Some(2048));
        assert_eq!(bits("ram", &[24.0, 1.0]), Some(1 << 24));
        assert_eq!(bits("plor", &[3.0, 8.0]), Some(24));
        assert_eq!(bits("plorc", &[3.0, 8.0]), Some(48));
        assert_eq!(bits("inv", &[]), None);
    }

    #[test]
    fn mistakes_have_reasons() {
        let error = |name: &str, params: &[f64]| Shape::new(name, params).unwrap_err();
        for name in ["", "a", "3", "ao3", "aoa", "bufi", "andi", "gate", "an"] {
            assert!(error(name, &[]).contains("there is no"), "{name}: {}", error(name, &[]));
        }
        for name in ["pl", "plc", "plbuf", "plandcc"] {
            assert!(error(name, &[1.0, 1.0]).contains("there is no"), "{name}");
        }
        for size in [[25.0, 1.0], [24.0, 2.0], [4096.0, 4096.0]] {
            assert!(error("ram", &size).contains("too much memory"), "{size:?}");
        }
        assert!(error("plandc", &[4096.0, 4096.0]).contains("connections"));
        assert!(error("adc", &[33.0]).contains("up to 32 bits"));
        assert_eq!(error("inv", &[1.0]), "`inv` has no parameters");
        assert!(error("pindly", &[1.0, 0.0]).contains("number of references"));
        assert!(error("pindly", &[0.0, 0.0, 1.0]).contains("the first one from 1"));
        assert!(error("logicexp", &[1.0]).contains("number of outputs"));
        assert_eq!(error("aoi", &[1.0]), "write `aoi(inputs of a gate, number of gates)`");
        for bad in [0.0, 1.5, -1.0, f64::NAN, 1e9] {
            assert!(error("and", &[bad]).contains("whole numbers"), "{bad}");
        }
    }
}
