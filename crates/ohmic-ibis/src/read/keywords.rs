//! The keywords of the standard that are not used.

/// Where a keyword belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// To the file. It ends the component or model before it.
    File,
    /// To the component or model that it stands in.
    Inside,
}

/// A keyword that is known and not used.
pub(crate) struct Unused {
    /// Its name in lower case.
    pub(crate) name: &'static str,
    pub(crate) place: Place,
    /// The keyword at which it ends, if it has one.
    pub(crate) end: Option<&'static str>,
    /// What is missing without it.
    pub(crate) effect: &'static str,
}

const fn inside(name: &'static str, effect: &'static str) -> Unused {
    Unused { name, place: Place::Inside, end: None, effect }
}

const fn block(
    place: Place,
    name: &'static str,
    end: &'static str,
    effect: &'static str,
) -> Unused {
    Unused { name, place, end: Some(end), effect }
}

const fn of_file(name: &'static str, effect: &'static str) -> Unused {
    Unused { name, place: Place::File, end: None, effect }
}

const SERIES: &str = "this part of a connection between two pins is left out";
const TERMINATOR: &str = "this resistor or capacitor at the pin is left out";
const SUPPLY: &str = "each buffer has ideal supplies of its own or the nodes of the netlist";
const COUPLED: &str = "each pin has the resistance, inductance and capacitance of `[Package]` and \
                       `[Pin]`, without coupling";
const GATE: &str = "a supply that moves does not change how strongly the buffer conducts";
const EMI: &str = "it is no part of a simulation";
const TESTS: &str = "it only describes a test";

/// All of them, from the list of keywords of IBIS 7.2.
const UNUSED: [Unused; 44] = [
    block(
        Place::Inside,
        "external model",
        "end external model",
        "the buffer follows its tables, not this model in another language",
    ),
    block(
        Place::Inside,
        "algorithmic model",
        "end algorithmic model",
        "equalisers and clock recovery are machine code, which is never run",
    ),
    block(
        Place::Inside,
        "c comp model",
        "end c comp model",
        "the capacitance of the die is that of `C_comp`",
    ),
    inside("add submodel", "bus hold, dynamic clamps and other submodels are left out"),
    inside("driver schedule", "all stages of the output switch at once"),
    inside(
        "receiver thresholds",
        "the receiver uses `Vinl` and `Vinh`, and one of a pair `Vdiff_ac`",
    ),
    inside("external reference", "its voltage is left out"),
    inside("isso pu", GATE),
    inside("isso pd", GATE),
    inside("composite current", "the current of the supply is that of the output"),
    inside("rgnd", TERMINATOR),
    inside("rpower", TERMINATOR),
    inside("rac", TERMINATOR),
    inside("cac", TERMINATOR),
    inside("on", SERIES),
    inside("off", SERIES),
    inside("l series", SERIES),
    inside("rl series", SERIES),
    inside("c series", SERIES),
    inside("lc series", SERIES),
    inside("rc series", SERIES),
    inside("series current", SERIES),
    inside("series mosfet", SERIES),
    inside("package model", COUPLED),
    block(Place::Inside, "alternate package models", "end alternate package models", COUPLED),
    block(Place::Inside, "interconnect model group", "end interconnect model group", COUPLED),
    block(Place::Inside, "pdn domain", "end pdn domain", SUPPLY),
    inside("pin mapping", SUPPLY),
    inside("bus label", SUPPLY),
    inside("die supply pads", SUPPLY),
    inside("clock pins", EMI),
    inside("repeater pin", "equalisers and clock recovery are left out"),
    inside("series switch groups", "switches between two pins are left out"),
    block(
        Place::Inside,
        "node declarations",
        "end node declarations",
        "circuits in other languages are left out",
    ),
    block(
        Place::Inside,
        "circuit call",
        "end circuit call",
        "circuits in other languages are left out",
    ),
    block(Place::Inside, "begin emi component", "end emi component", EMI),
    block(Place::Inside, "begin emi model", "end emi model", EMI),
    block(
        Place::File,
        "external circuit",
        "end external circuit",
        "circuits in other languages are left out",
    ),
    block(Place::File, "define package model", "end package model", COUPLED),
    block(Place::File, "interconnect model set", "end interconnect model set", COUPLED),
    of_file("submodel", "bus hold, dynamic clamps and other submodels are left out"),
    of_file("test data", TESTS),
    of_file("test load", TESTS),
    of_file("interconnect model", COUPLED),
];

/// The keyword with this name, if it is known and not used.
pub(crate) fn unused(name: &str) -> Option<&'static Unused> {
    UNUSED.iter().find(|unused| unused.name == name)
}

/// Keywords for people, and those that say nothing about the behaviour of a buffer.
/// `[Initial Delay]` tells which part of the waveforms is a delay before the edge. Edges that
/// come before the last one has ended keep their own time here, so nothing has to be done.
const SILENT: [&str; 9] = [
    "file name",
    "file rev",
    "date",
    "source",
    "notes",
    "disclaimer",
    "copyright",
    "description",
    "initial delay",
];

/// Whether a keyword changes nothing.
pub(crate) fn is_silent(name: &str) -> bool {
    SILENT.contains(&name)
}

/// Whether a keyword inside `[Submodel]`, `[Test Data]` or a similar part belongs to that.
pub(crate) fn begins_part(name: &str) -> bool {
    matches!(name, "component" | "model" | "model selector" | "end")
        || unused(name).is_some_and(|unused| unused.place == Place::File)
}

/// Subparameters of a model that are about tests and limits, not about the buffer.
const FOR_TESTS: [&str; 31] = [
    "vmeas",
    "cref",
    "rref",
    "vref",
    "cref_rising",
    "cref_falling",
    "rref_rising",
    "rref_falling",
    "vref_rising",
    "vref_falling",
    "vmeas_rising",
    "vmeas_falling",
    "rref_diff",
    "cref_diff",
    "s_overshoot_high",
    "s_overshoot_low",
    "d_overshoot_high",
    "d_overshoot_low",
    "d_overshoot_time",
    "d_overshoot_area_h",
    "d_overshoot_area_l",
    "d_overshoot_ampl_h",
    "d_overshoot_ampl_l",
    "pulse_high",
    "pulse_low",
    "pulse_time",
    "weak_r",
    "weak_i",
    "weak_v",
    "si_location",
    "timing_location",
];

/// Whether a subparameter is about tests and limits.
pub(crate) fn is_for_tests(name: &str) -> bool {
    FOR_TESTS.iter().any(|known| name.eq_ignore_ascii_case(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_written_in_the_form_of_the_reader() {
        for unused in &UNUSED {
            assert_eq!(unused.name, unused.name.to_lowercase());
            assert!(!unused.name.contains('_'));
            assert!(!is_silent(unused.name));
        }
        assert!(begins_part("model") && begins_part("submodel") && !begins_part("ramp"));
    }
}
