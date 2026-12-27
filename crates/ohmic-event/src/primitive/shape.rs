//! The types of `U` devices and their nodes.

use crate::logic::Level;
use crate::model::Function;

use super::{Data, Trigger};

/// Most inputs of one gate, and most gates or bits of one device.
const LARGEST: f64 = 4096.0;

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
}

/// A type of `U` device with its parameters, such as `NAND(3)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub(crate) part: Part,
}

/// Types of the manual that do not exist here.
const MISSING: [&str; 19] = [
    "nbtg", "pbtg", "pland", "plor", "plxor", "plnand", "plnor", "plnxor", "plandc", "plorc",
    "plxorc", "plnandc", "plnorc", "plnxorc", "rom", "ram", "adc", "dac", "fstim",
];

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
            _ => match gates(name) {
                Some((gates, params)) => {
                    let [first, second] = count(params)?;
                    Part::Gates(gates.sized(first, second))
                }
                None if MISSING.contains(&name) => {
                    return Err(format!("the digital device `{name}` is not supported"));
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
            Part::Checks { .. } => 0,
        }
    }

    /// Whether it can stop driving its outputs.
    pub(crate) const fn can_switch_off(&self) -> bool {
        matches!(self.part, Part::Gates(gates) if gates.has_enable)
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
    const NODES: [(&str, &[f64], usize, usize, &str); 26] = [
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
    fn mistakes_have_reasons() {
        let error = |name: &str, params: &[f64]| Shape::new(name, params).unwrap_err();
        for name in ["", "a", "3", "ao3", "aoa", "bufi", "andi", "gate", "an"] {
            assert!(error(name, &[]).contains("there is no"), "{name}: {}", error(name, &[]));
        }
        assert!(error("ram", &[8.0, 8.0]).contains("not supported"));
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
