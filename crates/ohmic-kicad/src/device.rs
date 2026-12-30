//! The devices that the symbol editor offers, and how a netlist writes each of them.

/// A device with a `.model`.
pub(crate) struct Kind {
    /// `Sim.Device` and `Sim.Type`.
    pub(crate) device: &'static str,
    pub(crate) variant: &'static str,
    /// The letter of the element.
    pub(crate) letter: char,
    /// The type of the `.model`, and what stands before its parameters.
    pub(crate) model: &'static str,
    pub(crate) fixed: &'static str,
    /// The nodes in the order of the netlist.
    pub(crate) pins: &'static [&'static str],
    /// How many of them must be there. What else is missing gets a node of its own.
    pub(crate) needed: usize,
}

const DIODE: &[&str] = &["A", "K"];
const BIPOLAR: &[&str] = &["C", "B", "E", "S", "T"];
/// Gummel-Poon does not heat itself.
const COLD_BIPOLAR: &[&str] = &["C", "B", "E", "S"];
const FIELD: &[&str] = &["D", "G", "S"];
/// With the temperatures of the junction and the case.
const POWER: &[&str] = &["D", "G", "S", "TJ", "TC"];
const MOS: &[&str] = &["D", "G", "S", "B"];

const fn bipolar(device: &'static str, variant: &'static str, fixed: &'static str) -> Kind {
    // A HICUM model has five nodes, the others take what there is.
    let needed = if fixed.len() == 7 && fixed.as_bytes()[6] == b'8' { 5 } else { 3 };
    let pins = if fixed.is_empty() { COLD_BIPOLAR } else { BIPOLAR };
    Kind { device, variant, letter: 'Q', model: device, fixed, pins, needed }
}

const fn field(
    device: &'static str,
    letter: char,
    model: &'static str,
    variant: &'static str,
    fixed: &'static str,
) -> Kind {
    Kind { device, variant, letter, model, fixed, pins: FIELD, needed: 3 }
}

const fn mos(device: &'static str, variant: &'static str, fixed: &'static str) -> Kind {
    Kind { device, variant, letter: 'M', model: device, fixed, pins: MOS, needed: 4 }
}

const JUNCTION_TYPES: [Kind; 4] = [
    field("NJFET", 'J', "NJF", "SHICHMANHODGES", ""),
    field("PJFET", 'J', "PJF", "SHICHMANHODGES", ""),
    field("NJFET", 'J', "NJF", "PARKERSKELLERN", "level=2"),
    field("PJFET", 'J', "PJF", "PARKERSKELLERN", "level=2"),
];

const METAL_TYPES: [(&str, &str); 4] =
    [("STATZ", ""), ("YTTERDAL", "level=2"), ("HFET1", "level=5"), ("HFET2", "level=6")];

const BIPOLAR_TYPES: [(&str, &str); 3] =
    [("GUMMELPOON", ""), ("VBIC", "level=4"), ("HICUML2", "level=8")];

const MOS_TYPES: [(&str, &str); 16] = [
    ("MOS1", ""),
    ("MOS2", "level=2"),
    ("MOS3", "level=3"),
    ("BSIM1", "level=4"),
    ("BSIM2", "level=5"),
    ("MOS6", "level=6"),
    ("BSIM3", "level=8"),
    ("MOS9", "level=9"),
    ("B4SOI", "level=10"),
    ("BSIM4", "level=14"),
    ("B3SOIFD", "level=55"),
    ("B3SOIDD", "level=56"),
    ("B3SOIPD", "level=57"),
    ("HISIM2", "level=68"),
    ("HISIMHV1", "level=73 version=1.2.4"),
    ("HISIMHV2", "level=73 version=2.2.0"),
];

fn known(
    types: &[(&'static str, &'static str)],
    variant: &str,
) -> Option<(&'static str, &'static str)> {
    types.iter().find(|(name, _)| *name == variant).copied()
}

/// The device of the fields `Sim.Device` and `Sim.Type`.
pub(crate) fn kind(device: &str, variant: &str) -> Option<Kind> {
    match device {
        "D" if variant.is_empty() => Some(Kind {
            device: "D",
            variant: "",
            letter: 'D',
            model: "D",
            fixed: "",
            pins: DIODE,
            needed: 2,
        }),
        "NPN" | "PNP" => {
            let (variant, fixed) = known(&BIPOLAR_TYPES, variant)?;
            Some(bipolar(if device == "NPN" { "NPN" } else { "PNP" }, variant, fixed))
        }
        "NJFET" | "PJFET" => {
            JUNCTION_TYPES.into_iter().find(|kind| kind.device == device && kind.variant == variant)
        }
        "NMES" | "PMES" => {
            let (variant, fixed) = known(&METAL_TYPES, variant)?;
            let (device, model) = if device == "NMES" { ("NMES", "NMF") } else { ("PMES", "PMF") };
            Some(field(device, 'Z', model, variant, fixed))
        }
        "NMOS" | "PMOS" => {
            let device = if device == "NMOS" { "NMOS" } else { "PMOS" };
            if variant == "VDMOS" {
                let fixed = if device == "NMOS" { "NCHAN" } else { "PCHAN" };
                let kind = field(device, 'M', "VDMOS", "VDMOS", fixed);
                return Some(Kind { pins: POWER, ..kind });
            }
            let (variant, fixed) = known(&MOS_TYPES, variant)?;
            Some(mos(device, variant, fixed))
        }
        _ => None,
    }
}

/// The types that a device can have, for a message about another one.
pub(crate) fn variants(device: &str) -> Vec<&'static str> {
    let names =
        |types: &[(&'static str, &'static str)]| types.iter().map(|(name, _)| *name).collect();
    match device {
        "NPN" | "PNP" => names(&BIPOLAR_TYPES),
        "NJFET" | "PJFET" => vec!["SHICHMANHODGES", "PARKERSKELLERN"],
        "NMES" | "PMES" => names(&METAL_TYPES),
        "NMOS" | "PMOS" => {
            let mut all = vec!["VDMOS"];
            all.extend(MOS_TYPES.iter().map(|(name, _)| *name));
            all
        }
        "V" | "I" => vec![
            "DC",
            "SIN",
            "PULSE",
            "EXP",
            "AM",
            "SFFM",
            "PWL",
            "WHITENOISE",
            "PINKNOISE",
            "BURSTNOISE",
            "RANDUNIFORM",
            "RANDGAUSSIAN",
            "RANDEXP",
            "RANDPOISSON",
            "=",
        ],
        "SW" => vec!["V", "I"],
        "TLINE" => vec!["Z0", "RLGC"],
        _ => Vec::new(),
    }
}

/// The element for a `.model` of a library: its letter and its nodes.
pub(crate) fn of_model(kind: &str) -> Option<(char, &'static [&'static str])> {
    Some(match kind {
        "D" => ('D', DIODE),
        "NPN" | "PNP" => ('Q', BIPOLAR),
        "NJF" | "PJF" => ('J', FIELD),
        "NMF" | "PMF" => ('Z', FIELD),
        "VDMOS" | "VDMOSN" | "VDMOSP" => ('M', FIELD),
        "NMOS" | "PMOS" => ('M', MOS),
        "SW" => ('S', SWITCH),
        "CSW" => ('W', SWITCH),
        "R" | "RES" => ('R', TWO),
        "C" | "CAP" => ('C', TWO),
        "L" | "IND" => ('L', TWO),
        "LTRA" => ('O', LINE),
        _ => return None,
    })
}

pub(crate) const TWO: &[&str] = &["+", "-"];
/// The output of a source, and the voltage that controls it.
pub(crate) const CONTROLLED: &[&str] = &["N+", "N-", "C+", "C-"];
pub(crate) const SWITCH: &[&str] = &["ctrl+", "ctrl-", "no+", "no-"];
pub(crate) const LINE: &[&str] = &["1+", "1-", "2+", "2-"];
pub(crate) const POTENTIOMETER: &[&str] = &["r0", "wiper", "r1"];

/// Whether an element with this letter takes the parameter itself, instead of its model.
pub(crate) fn is_of_element(letter: char, parameter: &str) -> bool {
    let known: &[&str] = match letter {
        'D' => &["area", "m", "temp", "w", "l", "pj", "lm", "wm", "lp", "wp"],
        'Q' => &["area", "areab", "areac", "m", "temp"],
        'J' | 'Z' => &["area", "m", "temp", "w", "l"],
        'M' => &[
            "m", "temp", "w", "l", "ad", "as", "pd", "ps", "nrd", "nrs", "nf", "sa", "sb", "sd",
            "sca", "scb", "scc",
        ],
        _ => &[],
    };
    known.contains(&parameter)
}
