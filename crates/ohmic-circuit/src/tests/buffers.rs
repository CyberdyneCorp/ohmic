//! `B` with `file=`: which part of an IBIS file an element means, and what is said about
//! mistakes.

use std::io::{Error, ErrorKind, Result};
use std::path::Path;

use ohmic_device::ElementKind;

use super::*;
use crate::NetlistFiles;

const CHIP: &str = include_str!("../../../ohmic-ibis/tests/chip.ibs");

/// `parts/chip.ibs` and a netlist beside it.
#[derive(Debug)]
struct Files(String);

impl NetlistFiles for Files {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = path.ends_with("parts/chip.ibs") || path.ends_with("parts/board.inc");
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        let is_chip = path.ends_with("chip.ibs");
        let text = if is_chip { &self.0 } else { "B1 vdd 0 y in 0 file=chip.ibs model=OUT" };
        Ok(text.as_bytes().to_vec())
    }
}

fn place(netlist: &str) -> Compiled {
    place_with(netlist, CHIP)
}

fn place_with(netlist: &str, chip: &str) -> Compiled {
    let files = Arc::new(Files(chip.to_owned()));
    compile_in(netlist, &[], &LoadContext { files, ..LoadContext::default() })
}

fn messages(compiled: &Compiled) -> Vec<String> {
    compiled.diagnostics.iter().map(|found| found.message.clone()).collect()
}

/// The model of an element.
fn model<'a>(compiled: &'a Compiled, name: &str) -> &'a str {
    let mut specs = compiled.elaborator.drafts.iter().map(|draft| &draft.spec);
    let spec = specs.find(|spec| spec.name == name).unwrap();
    assert!(matches!(spec.kind, ElementKind::Outside));
    &spec.model.as_ref().unwrap().name
}

/// The only error of a buffer with these nodes and parameters.
fn mistake(buffer: &str) -> String {
    let compiled = place(&format!("B1 {buffer}\nR1 vdd 0 1"));
    let is_error = |found: &&Diagnostic| found.severity == Severity::Error;
    let errors: Vec<_> = compiled.diagnostics.iter().filter(is_error).collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    errors[0].message.clone()
}

#[test]
fn a_model_is_named_directly_or_by_its_pin() {
    let compiled = place(
        "B1 vdd 0 y in 0 file='parts/chip.ibs' model=OUT typ=max\n\
         B2 vdd 0 y in 0 file=parts/chip.ibs pin=3\n\
         B3 v2 0 y in file=parts/chip.ibs component=\"chip 1\" pin=3 model=out2\n\
         B4 v3 0 y level file=parts/chip.ibs pin=1",
    );
    let names = ["b1", "b2", "b3", "b4"].map(|name| model(&compiled, name));
    assert_eq!(names, ["OUT", "OUT", "OUT2", "IN"]);
    assert_eq!(compiled.terminals("b3"), ["v2", "0", "y", "in"]);
}

#[test]
fn a_file_belongs_to_the_folder_of_the_netlist_that_names_it() {
    let compiled = place(".include parts/board.inc");
    assert_eq!(model(&compiled, "b1"), "OUT");
}

#[test]
fn sources_with_an_expression_stay_what_they_are() {
    let compiled = place("B1 a 0 v=1+2\nB2 b 0 i={v(a)}\nR1 a 0 1\nR2 b 0 1");
    assert_eq!(compiled.diagnostics.len(), 0, "{:?}", messages(&compiled));
    let outside = |draft: &crate::elaborate::Draft| matches!(draft.spec.kind, ElementKind::Outside);
    assert!(!compiled.elaborator.drafts.iter().any(outside));
}

#[test]
fn other_simulators_have_buffers_too() {
    for dialect in [Dialect::Hspice, Dialect::Pspice, Dialect::Ltspice] {
        let files = Arc::new(Files(CHIP.to_owned()));
        let context = LoadContext { files, dialect: Some(dialect), ..LoadContext::default() };
        let text = "B1 vdd 0 y in 0 file=\"parts/chip.ibs\" model='OUT'";
        assert_eq!(model(&compile_in(text, &[], &context), "b1"), "OUT");
    }
}

#[test]
fn mistakes_say_what_the_file_has() {
    let file = "file=parts/chip.ibs";
    let cases = [
        (format!("vdd 0 y in {file} model=NONE"), "the IBIS file has no model `NONE`"),
        (format!("vdd 0 y in {file} pin=9"), "`Chip 1` has no pin `9`"),
        (
            format!("vdd 0 y in {file} pin=4"),
            "the pin `4` of `Chip 1` is `POWER`, which has no buffer",
        ),
        (
            format!("vdd 0 y in {file} pin=3 model=IN"),
            "the model `IN` is none of those of this pin",
        ),
        (format!("vdd 0 y in {file}"), "this buffer needs `model=`, `pin=` or `pair=`"),
        (format!("vdd 0 y in {file} component=x"), "this buffer needs `pin=` or `pair=`"),
        (format!("vdd 0 y in 0 {file} model=OUT power=1"), "`power` is one of `on`, `off`"),
        (
            format!("vdd 0 y in 0 {file} model=OUT drive=off"),
            "the model `OUT (off)` of the type `3-state` has 4 nodes, not 5: the rail of the clamp to \
             the supply, the rail of the clamp to ground, the pin, the level of the pin",
        ),
        (
            format!("vdd 0 y in 0 {file} model=OUT buffer=1"),
            "the model `OUT` has the type `3-state`",
        ),
        (
            format!("vdd 0 y in 0 {file} model=OUT typ={{7}}"),
            "`typ` is one of `typ`, `min`, `max`, `slow`, `fast`, or their numbers from 0 to 4",
        ),
        (
            format!("vdd 0 y in 0 {file} model=OUT c_com_pu=1p"),
            "an element of type `b` has no parameter `c_com_pu`",
        ),
        (
            format!("0 0 y in 0 {file} model=OUT"),
            "the file has 3.3 V at a rail that is connected to ground",
        ),
        (
            format!("vdd 0 y l {file} model=IN xv_pu=a"),
            "an input has no output whose state `xv_pu` and `xv_pd` could show",
        ),
        (
            "vdd 0 y in file=none.ibs model=OUT".to_owned(),
            "cannot read `/nowhere/none.ibs`: entity not found",
        ),
    ];
    for (buffer, expected) in cases {
        assert_eq!(mistake(&buffer), expected, "{buffer}");
    }
    let nodes = mistake(&format!("vdd 0 y in {file} model=OUT"));
    assert!(
        nodes.starts_with("the model `OUT` of the type `3-state` has 5 nodes, not 4"),
        "{nodes}"
    );
}

#[test]
fn two_voltages_at_a_supply_are_an_error() {
    let buffer = |name: &str, more: &str| {
        format!("B{name} vdd 0 y{name} in 0 file=parts/chip.ibs model=OUT {more}\n")
    };
    let both = place(&(buffer("1", "") + &buffer("2", "typ=min")));
    let wrong = messages(&both);
    assert!(wrong.contains(&"`b2` holds the node `vdd` at 3 V, and `b1` at 3.3 V".to_owned()));
    let source = place(&(buffer("1", "") + "V1 vdd 0 3.3"));
    let wrong = messages(&source);
    assert!(wrong.contains(&"both `b1` and the source `v1` hold the node `vdd`".to_owned()));
    // Other sources hold a node, too, and so do several in a row.
    for (sources, name) in [
        ("E1 vdd 0 a 0 1\nR1 a 0 1", "e1"),
        ("B2 vdd 0 v={2+time}", "b2"),
        ("V1 vdd a 0\nV2 a 0 3.5", "v1"),
    ] {
        let wrong = messages(&place(&(buffer("1", "") + sources)));
        let expected = format!("both `b1` and the source `{name}` hold the node `vdd`");
        assert!(wrong.contains(&expected), "{sources}: {wrong:?}");
    }
    let meter = place(&(buffer("1", "") + "V1 vdd a 0\nR1 a 0 1"));
    assert!(!meter.diagnostics.iter().any(|found| found.severity == Severity::Error));
    let off = place(&(buffer("1", "power=off") + "V1 vdd 0 3.3"));
    assert!(!off.diagnostics.iter().any(|found| found.severity == Severity::Error));
}

#[test]
fn only_the_part_in_use_is_reported() {
    // The falling waveform of `OUT` has an inductance at its load.
    let used = place(
        "B1 vdd 0 y in 0 file=parts/chip.ibs model=OUT\nB2 vdd 0 z in 0 file=parts/chip.ibs model=OUT",
    );
    let left_out = |compiled: &Compiled| {
        messages(compiled).iter().filter(|text| text.contains("because its load")).count()
    };
    assert_eq!(left_out(&used), 1, "{:?}", messages(&used));
    let other = place("B1 vdd 0 y l file=parts/chip.ibs model=IN");
    assert_eq!(left_out(&other), 0, "{:?}", messages(&other));
}

#[test]
fn keywords_without_effect_are_told_once_to_those_who_use_them() {
    let told = |compiled: &Compiled, keyword: &str| {
        let start = format!("`[{keyword}]` is not used: ");
        messages(compiled).iter().filter(|text| text.starts_with(&start)).count()
    };
    let model = "file=parts/chip.ibs model=OUT";
    let both = place(&format!("B1 vdd 0 y in 0 {model}\nB2 v2 0 z in 0 {model} typ=min"));
    assert_eq!((told(&both, "Add Submodel"), told(&both, "Pin Mapping")), (1, 0));
    let pins =
        place("B1 vdd 0 y l file=parts/chip.ibs pin=1\nB2 vdd 0 z l file=parts/chip.ibs pin=1");
    assert_eq!((told(&pins, "Add Submodel"), told(&pins, "Pin Mapping")), (0, 1));
}

#[test]
fn a_connection_that_is_left_out_is_told_to_those_who_use_its_pins() {
    let chip = include_str!("../../../ohmic-ibis/tests/pairs.ibs");
    let told = |pin: u8| {
        let compiled = place_with(&format!("B1 vdd 0 y l file=parts/chip.ibs pin={pin}"), chip);
        messages(&compiled).into_iter().filter(|m| m.contains("missing here")).collect::<Vec<_>>()
    };
    assert_eq!(
        told(3),
        [
            "the chip connects the pins `3` and `4`, and this is missing here: a resistor of 100 ohms"
        ]
    );
    assert!(told(7)[0].ends_with("missing here: the model `PARTS` has `[C Series]`"));
    assert_eq!(told(1), Vec::<String>::new());
    // A mistake in the line of a pair is of no interest to those who use one pin.
    let chip = chip.replace("3      4             150mV", "3      14            150mV");
    let one = place_with("B1 vdd 0 y l file=parts/chip.ibs pin=3", &chip);
    assert!(!one.diagnostics.iter().any(|found| found.severity == Severity::Error));
}

#[test]
fn two_pins_with_one_name_are_an_error_for_those_who_use_them() {
    let chip = CHIP.replace("3      BUS", "2      BUS");
    let errors = |pin: u8| {
        let compiled = place_with(&format!("B1 vdd 0 y l file=parts/chip.ibs pin={pin}"), &chip);
        messages(&compiled).iter().filter(|text| text.contains("already a pin")).count()
    };
    assert_eq!((errors(1), errors(2)), (0, 1));
}

#[test]
fn a_type_without_a_buffer_is_refused() {
    for (kind, reason) in [
        ("Output_ECL", "emitter-coupled logic is not supported"),
        ("Series", "connections between two pins are not supported"),
        ("Terminator", "write its resistors and capacitors into the netlist"),
        ("I/O_diff", "has no `[External Model]`, which its type demands"),
    ] {
        let chip = CHIP.replace("Model_type       3-state", &format!("Model_type {kind}"));
        let compiled = place_with("B1 vdd 0 y in 0 file=parts/chip.ibs model=OUT", &chip);
        let found = messages(&compiled);
        assert!(found.iter().any(|text| text.contains(reason)), "{kind}: {found:?}");
    }
}

const PAIRS: &str = include_str!("../../../ohmic-ibis/tests/pairs.ibs");

/// The errors of a buffer with a pair of the chip in `pairs.ibs`.
fn pair_mistakes(buffer: &str, chip: &str) -> Vec<String> {
    let compiled = place_with(&format!("B1 {buffer} file=parts/chip.ibs\nR1 vdd 0 1"), chip);
    let is_error = |found: &&Diagnostic| found.severity == Severity::Error;
    compiled.diagnostics.iter().filter(is_error).map(|found| found.message.clone()).collect()
}

#[test]
fn a_pair_has_two_pins_and_one_input() {
    for (nodes, more) in [
        ("vdd 0 p n in", "pair=1"),
        ("vdd 0 p n level", "pair=3 typ=slow"),
        ("vdd 0 p n in en level", "pair=6"),
        ("vdd 0 p n in en level vdd 0", "component=pairs pair=6 model=io"),
        ("vdd 0 p n in", "pair=6 model=OUT"),
        ("vdd 0 p n level", "pair=1 drive=off"),
        ("v 0 p n in", "pair=1 power=off"),
    ] {
        assert_eq!(pair_mistakes(&format!("{nodes} {more}"), PAIRS), [""; 0], "{more}");
    }
}

#[test]
fn mistakes_about_pairs_say_what_to_do() {
    for (buffer, expected) in [
        ("vdd 0 p n in pair=2", "the pin `2` of `Pairs` inverts; `pair=1` names its pair"),
        ("vdd 0 p n in pair=7", "`Pairs` has no pair with the first pin `7`"),
        ("vdd 0 p n in pair=1 pin=1", "a buffer has one of `pin=` and `pair=`"),
        (
            "vdd 0 p in pair=1",
            "a pair with the model `OUT` of the type `Output` has 5 nodes, not 4: the supply, the \
             ground of the output, the pin, the pin that inverts, the input, and perhaps the \
             rails of the two clamps",
        ),
        (
            "vdd 0 p n in pair=1 xv_pu=a",
            "`xv_pu` and `xv_pd` show the state of one output, and a pair has two",
        ),
        (
            "vdd 0 p n in pair=9",
            "the model `TRUE` is only described by `[External Model]`, a model in another \
             language, which is not supported",
        ),
    ] {
        assert_eq!(pair_mistakes(buffer, PAIRS), [expected], "{buffer}");
    }
}

#[test]
fn mistakes_of_a_file_reach_those_who_use_the_pair() {
    let first = "1      2             NA      -50ps";
    for (line, text) in [
        ("1      22            NA      -50ps", "has no pin `22`"),
        ("1      3             NA      -50ps", "cannot be a pair"),
        ("1      2             NA      -50px5", "`-50px5` is no number of the standard"),
    ] {
        let chip = PAIRS.replace(first, line);
        assert_ne!(chip, PAIRS);
        let found = pair_mistakes("vdd 0 p n in pair=1", &chip);
        assert!(found.iter().any(|message| message.contains(text)), "{found:?}");
        // The pin alone and the other pairs do not depend on this line.
        assert_eq!(pair_mistakes("vdd 0 p in pin=1", &chip), [""; 0]);
        let other = pair_mistakes("vdd 0 p n in en level pair=6", &chip);
        assert_eq!(other, [""; 0]);
    }
    let chip = PAIRS.replace("2      TX-           OUT ", "2      TX-           WEAK");
    assert_eq!(pair_mistakes("vdd 0 p n in pair=1", &chip), [""; 0]);
    let chip = chip.replace(
        "[Voltage Range]  2.5V        2.3V        2.7V\n[Pulldown]\n-2.5             -50m",
        "[Voltage Range]  3.3V NA NA\n[Pulldown]\n-2.5             -50m",
    );
    let found = pair_mistakes("vdd 0 p n in pair=1", &chip);
    assert_eq!(found, ["the models `OUT` and `WEAK` cannot be a pair: their supplies differ"]);
}

#[test]
fn a_connection_that_is_no_resistor_is_told_with_the_pair() {
    let told = |chip: &str, pair: u8| {
        let compiled = place_with(&format!("B1 vdd 0 p n l file=parts/chip.ibs pair={pair}"), chip);
        messages(&compiled)
    };
    assert_eq!(told(PAIRS, 3), [""; 0]);
    let parts = PAIRS.replace("3      4             R100", "3      4             PARTS");
    assert_eq!(
        told(&parts, 3),
        [
            "the chip connects the pins `3` and `4`, and this is missing here: the model `PARTS` has \
          `[C Series]`"
        ]
    );
    let several = PAIRS.replace("3      4             R100", "3      4             ODT").replace(
        "[Model Selector] BUS",
        "[Model Selector] ODT\nR100 on\nPARTS other\n[Model Selector] BUS",
    );
    let found = told(&several, 3);
    assert!(found.len() == 1 && found[0].contains("the first one, `R100`, is used"), "{found:?}");
}
