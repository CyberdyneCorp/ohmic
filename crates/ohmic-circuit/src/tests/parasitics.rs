//! `.parasitics`: which nodes and elements the files give. All expected values are by hand.

use std::io::{Error, ErrorKind, Result};
use std::path::Path;

use ohmic_device::ElementKind;

use super::*;
use crate::NetlistFiles;

/// One file, called `net`.
#[derive(Debug)]
struct Files(String);

impl NetlistFiles for Files {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = path.file_name().is_some_and(|name| name == "net");
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, _: &Path) -> Result<Vec<u8>> {
        Ok(self.0.clone().into_bytes())
    }
}

fn lay(netlist: &str, file: &str) -> Compiled {
    let files = Arc::new(Files(file.to_owned()));
    compile_in(netlist, &[], &LoadContext { files, ..LoadContext::default() })
}

fn messages(compiled: &Compiled) -> Vec<&str> {
    compiled.diagnostics.iter().map(|found| &*found.message).collect()
}

/// The resistors and capacitors as `r node node value`, in order.
fn parts(compiled: &Compiled) -> Vec<String> {
    let mut all: Vec<String> = compiled
        .elaborator
        .drafts
        .iter()
        .filter_map(|draft| {
            let (letter, value) = match draft.spec.kind {
                ElementKind::Resistor { value } => ('r', value?),
                ElementKind::Capacitor { value } => ('c', value?),
                _ => return None,
            };
            let mut ends: Vec<_> =
                draft.spec.terminals.iter().map(|node| compiled.node_name(*node)).collect();
            ends.sort_unstable();
            Some(format!("{letter} {} {} {value:.3e}", ends[0], ends[1]))
        })
        .collect();
    all.sort();
    all
}

const INVERTERS: &str = "V1 vdd 0 1\nX1 in mid vdd inv\nX2 mid out vdd inv\n\
    .subckt inv a z vp\nMp z a vp vp p\nMn z a 0 0 n\n.ends\n.model n nmos\n.model p pmos\n\
    .parasitics net";

const SPEF: &str = "*SPEF \"x\"\n*DIVIDER /\n*DELIMITER :\n*C_UNIT 1 FF\n*R_UNIT 1 OHM\n\
    *NAME_MAP\n*1 mid\n*2 x1\n*3 x2\n*D_NET *1 3\n*CONN\n*I *2:z O\n*I *3:a I\n*CAP\n\
    1 *2:z 1\n2 *3:a 2\n*RES\n1 *2:z *1:1 10\n2 *1:1 *3:a 20\n*END\n";

/// The same net at the terminals of the transistors.
const DSPF: &str = "*|DSPF 1.0\n*|DIVIDER /\n*|DELIMITER |\n*|NET mid 3f\n\
    *|I (x1/mp|d x1/mp d O 0)\n*|I (x1/mn|d x1/mn DRN O 0)\n*|I (x2/mp|g x2/mp GATE I 0)\n\
    *|I (x2/mn|g x2/mn g I 0)\n*|S (mid|1)\n\
    R1 x1/mp|d mid|1 10\nR2 x1/mn|d mid|1 11\nR3 mid|1 x2/mp|g 20\nR4 mid|1 x2/mn|g 21\n\
    C1 mid|1 0 3f\n";

#[test]
fn pins_of_instances_move_to_their_nodes() {
    let compiled = lay(INVERTERS, SPEF);
    assert!(compiled.diagnostics.is_empty(), "{:?}", messages(&compiled));
    let expected = ["c 0 mid 1.000e-15", "c 0 x2:a 2.000e-15", "r mid mid:1 1.000e1"];
    assert_eq!(parts(&compiled)[..3], expected);
    assert_eq!(parts(&compiled)[3..], ["r mid:1 x2:a 2.000e1"]);
    // The driver keeps the name of the net.
    assert_eq!(compiled.terminals("x1.mp"), ["mid", "in", "vdd", "vdd"]);
    assert_eq!(compiled.terminals("x2.mp"), ["out", "x2:a", "vdd", "vdd"]);
    assert_eq!(compiled.terminals("x2.mn"), ["out", "x2:a", "0", "0"]);
}

#[test]
fn pins_of_elements_move_to_their_nodes() {
    let compiled = lay(INVERTERS, DSPF);
    assert!(compiled.diagnostics.is_empty(), "{:?}", messages(&compiled));
    assert_eq!(compiled.terminals("x1.mp"), ["mid", "in", "vdd", "vdd"]);
    assert_eq!(compiled.terminals("x1.mn")[0], "x1.mn|d");
    assert_eq!(compiled.terminals("x2.mp")[1], "x2.mp|g");
    assert_eq!(compiled.terminals("x2.mn")[1], "x2.mn|g");
    let expected = [
        "c 0 mid|1 3.000e-15",
        "r mid mid|1 1.000e1",
        "r mid|1 x1.mn|d 1.100e1",
        "r mid|1 x2.mn|g 2.100e1",
        "r mid|1 x2.mp|g 2.000e1",
    ];
    assert_eq!(parts(&compiled), expected);
}

/// The letters that SPICE wants before names are missing in files of layout programs.
#[test]
fn names_fit_without_the_letter_of_instances() {
    let compiled =
        lay(&INVERTERS.replace("X1", "X\\$1"), &SPEF.replace("x1", "$1").replace("x2", "2"));
    assert!(compiled.diagnostics.is_empty(), "{:?}", messages(&compiled));
    assert_eq!(compiled.terminals("x2.mp")[1], "2:a");
}

#[test]
fn the_layout_of_an_instance_has_its_ports_outside() {
    let block = "V1 vdd 0 1\nXdut a b vdd pair\nCl b 0 5f\n.subckt pair in out vp\n\
        X1 in mid vp inv\nX2 mid out vp inv\n.ends\n\
        .subckt inv a z vp\nMp z a vp vp p\nMn z a 0 0 n\n.ends\n.model n nmos\n.model p pmos\n\
        .parasitics net instance=xdut";
    let file = format!(
        "{SPEF}*D_NET out 4\n*CONN\n*P out O\n*I x2:z O\n*CAP\n1 x2:z 1.5\n2 x2:z *1:1 2.5\n\
         *RES\n1 out x2:z 7\n*END\n"
    );
    let compiled = lay(block, &file);
    assert!(compiled.diagnostics.is_empty(), "{:?}", messages(&compiled));
    let expected = [
        "c 0 b 5.000e-15",
        "c 0 xdut.mid 1.000e-15",
        "c 0 xdut.x2:a 2.000e-15",
        "c 0 xdut.x2:z 1.500e-15",
        "c xdut.mid:1 xdut.x2:z 2.500e-15",
        "r b xdut.x2:z 7.000e0",
        "r xdut.mid xdut.mid:1 1.000e1",
        "r xdut.mid:1 xdut.x2:a 2.000e1",
    ];
    assert_eq!(parts(&compiled), expected);
    assert_eq!(compiled.terminals("xdut.x2.mp"), ["xdut.x2:z", "xdut.x2:a", "vdd", "vdd"]);
}

/// Every net and pin on either side that has no partner gives a message, and stays connected.
#[test]
fn what_does_not_fit_is_reported() {
    let check = |netlist: &str, file: &str, expected: &[&str]| {
        let compiled = lay(netlist, file);
        assert_eq!(messages(&compiled), expected);
        assert!(compiled.diagnostics.iter().all(|one| one.code == code::PARASITICS_UNUSED));
        compiled
    };
    let compiled = check(
        INVERTERS,
        &SPEF.replace("*1 mid", "*1 middle"),
        &[
            "the netlist has no net `middle`; its parasitics are left out, and capacitors to it \
             go to ground",
            "the pin `z` of `x1` is at `mid` in the netlist, not at `middle`, and stays there",
        ][..1],
    );
    assert!(parts(&compiled).is_empty());
    let compiled = check(
        INVERTERS,
        &SPEF.replace("*3:a", "*3:b"),
        &[
            "the pin `a` of `x2` is not in the file, and stays at the ideal node of `mid`",
            "the netlist has no pin `b` of `x2`; its part of the net `mid` ends open",
        ],
    );
    assert_eq!(compiled.terminals("x2.mp")[1], "mid");
    check(
        INVERTERS,
        &SPEF.replace("*3:a", "*3:z"),
        &[
            "the pin `a` of `x2` is not in the file, and stays at the ideal node of `mid`",
            "the pin `z` of `x2` is at `out` in the netlist, not at `mid`, and stays there",
        ],
    );
    check(
        INVERTERS,
        &SPEF.replace("2 *1:1 *3:a 20\n", ""),
        &["no resistor joins `x2:a` with the net `mid`, so it is at its ideal node"],
    );
    check(
        INVERTERS,
        &SPEF.replace("2 *3:a 2\n", "2 *3:a other:4 2\n"),
        &["neither the file nor the netlist has a net `other`; ground takes its place"],
    );
}

#[test]
fn nets_with_capacitors_only_stay_one_node() {
    let file = SPEF.split("*RES").next().unwrap().to_owned() + "*END\n";
    let compiled = lay(INVERTERS, &file);
    assert!(compiled.diagnostics.is_empty(), "{:?}", messages(&compiled));
    assert_eq!(parts(&compiled), ["c 0 mid 1.000e-15", "c 0 mid 2.000e-15"]);
    assert_eq!(compiled.terminals("x2.mp")[1], "mid");
}

#[test]
fn a_capacitor_to_a_net_of_the_netlist_alone_goes_there() {
    let compiled = lay(INVERTERS, &SPEF.replace("2 *3:a 2\n", "2 *3:a out:4 2\n"));
    assert!(compiled.diagnostics.is_empty(), "{:?}", messages(&compiled));
    assert!(parts(&compiled).contains(&"c out x2:a 2.000e-15".to_owned()));
}

#[test]
fn mistakes_in_the_statement_are_errors() {
    let with =
        |ending: &str| INVERTERS.replace(".parasitics net", &format!(".parasitics {ending}"));
    let problem = |ending: &str| lay(&with(ending), SPEF).problems();
    assert_eq!(problem("net instance=x7"), [("E0610", ".parasitics net instance=x7".to_owned())]);
    assert_eq!(problem("net corner=best"), [(code::BAD_INCLUDE, "corner=best".to_owned())]);
    assert_eq!(problem(""), [(code::BAD_INCLUDE, ".parasitics".to_owned())]);
    assert_eq!(problem("other"), [(code::UNREADABLE, "other".to_owned())]);
    let copies = INVERTERS.replace("vdd inv\nX2", "vdd inv m=2\nX2") + " instance=x1";
    assert!(lay(&copies, SPEF).problems().iter().any(|found| found.0 == code::UNSUPPORTED));
    let corner = lay(&with("net corner=max"), DSPF);
    assert_eq!(corner.problems(), [(code::COMMAND_IGNORED, "corner=max".to_owned())]);
}

/// A statement in a subcircuit or behind a condition would hold for the whole circuit.
#[test]
fn the_statement_belongs_in_the_main_circuit() {
    let inside =
        INVERTERS.replace("\n.parasitics net", "").replace("Mp z", ".parasitics net\nMp z");
    let conditional = INVERTERS.replace(".parasitics net", ".if (0)\n.parasitics net\n.endif");
    for netlist in [inside, conditional] {
        let expected = [(code::BAD_COMMAND, ".parasitics net".to_owned())];
        assert_eq!(lay(&netlist, SPEF).problems(), expected);
    }
}

#[test]
fn a_net_can_be_in_one_file_only() {
    let compiled = lay(&format!("{INVERTERS}\n.parasitics net"), SPEF);
    assert!(compiled.diagnostics.iter().any(|found| found.code == code::DUPLICATE_DEFINITION));
}

/// The transistors stand for two, but the wires in the file would be there once.
#[test]
fn pins_inside_of_multiplied_instances_are_an_error() {
    let netlist = INVERTERS.replace("vdd inv\nX2", "vdd inv m=2\nX2");
    let compiled = lay(&netlist, DSPF);
    assert!(messages(&compiled)[0].contains("pins inside of `x1`, which `m` multiplies"));
    // The pins of the instance itself carry the current of both.
    assert!(lay(&netlist, SPEF).diagnostics.is_empty());
}

#[test]
fn buses_fit_with_both_kinds_of_brackets() {
    let netlist = INVERTERS
        .replace("inv a z vp", "inv a z<0> vp")
        .replace("Mp z", "Mp z<0>")
        .replace("Mn z", "Mn z<0>")
        .replace("mid out", "mid out<3>");
    let file = SPEF
        .replace("*2:z", "*2:z[0]")
        .replace("*D_NET", "*GROUND_NETS vee\n*D_NET")
        .replace("2 *3:a 2\n", "2 *3:a out[3]:4 2\n3 *3:a vee:2 3\n");
    let compiled = lay(&netlist, &file);
    assert!(compiled.diagnostics.is_empty(), "{:?}", messages(&compiled));
    let expected = ["c 0 mid 1.000e-15", "c 0 x2:a 3.000e-15", "c out<3> x2:a 2.000e-15"];
    assert_eq!(parts(&compiled)[..3], expected);
}

/// A flat netlist of a hierarchical design has names with slashes, which SPEF escapes.
#[test]
fn flat_names_can_have_slashes() {
    let netlist = INVERTERS.replace("X2 mid", "Xu/x[2] u/mid").replace("in mid", "in u/mid");
    let netlist = netlist.replace("u/mid out", "u/mid u/out");
    let file = SPEF.replace("*3 x2", "*3 u\\/x\\[2\\]").replace("*1 mid", "*1 u\\/mid");
    let compiled = lay(&netlist, &file.replace("2 *3:a 2\n", "2 *3:a u\\/out:4 2\n"));
    assert!(compiled.diagnostics.is_empty(), "{:?}", messages(&compiled));
    assert_eq!(compiled.terminals("xu/x[2].mp"), ["u/out", "u.x[2]:a", "vdd", "vdd"]);
    assert!(parts(&compiled).contains(&"c u.x[2]:a u/out 2.000e-15".to_owned()));
}

/// A resistor inside of an instance is a part of the layout, one beside it is not.
#[test]
fn passive_parts_that_the_file_does_not_have_are_reported() {
    let netlist = INVERTERS.replace("Mn z a 0 0 n", "Mn z a 0 0 n\nR1 z 0 1k");
    let file = DSPF.replace("*|S", "*|I (x2/r1|2 x2/r1 2 B 0)\n*|S");
    let compiled = lay(&format!("{netlist}\nRload mid 0 1k"), &file);
    let found = messages(&compiled);
    assert!(
        found.contains(
            &"the pin `1` of `x1.r1` is not in the file, and stays at the ideal node of `mid`"
        ),
        "{found:?}"
    );
    assert!(!found.iter().any(|message| message.contains("rload")), "{found:?}");
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(300))]

    /// Words of both files in any order, laid on a circuit, with and without a reduction.
    #[test]
    fn damaged_files_do_not_panic(
        is_spef in proptest::prelude::any::<bool>(),
        changes in proptest::collection::vec((0..500_usize, 0..500_usize), 1..12),
        reduces in proptest::prelude::any::<bool>(),
    ) {
        let source = if is_spef { SPEF } else { DSPF };
        let mut words: Vec<&str> = source.split_inclusive([' ', '\n']).collect();
        for (from, to) in changes {
            let count = words.len();
            words[to % count] = words[from % count];
        }
        let option = if reduces { "\n.option rcfreq=1g" } else { "" };
        lay(&format!("{INVERTERS}{option}"), &words.concat());
    }
}

/// OpenRCX writes no supplies, and a test bench can tie an input to one.
#[test]
fn an_input_at_the_supply_does_not_miss_the_pins_of_the_supply() {
    let deck = |input: &str, file: &str| {
        let circuit = "V1 vdd 0 1\nV2 in 0 1\nXdut INPUT out vdd pair\n\
            .subckt pair a[0] z vp\nX1 a[0] mid vp inv\nX2 mid z vp inv\n.ends\n\
            .subckt inv a z vp\nMp z a vp vp p\nMn z a 0 0 n\n.ends\n.model n nmos\n\
            .model p pmos\n.parasitics net instance=xdut";
        lay(&circuit.replace("INPUT", input), file)
    };
    let file = "*SPEF \"IEEE 1481-1998\"\n*DIVIDER /\n*DELIMITER :\n*C_UNIT 1 FF\n\
        *R_UNIT 1 OHM\n*PORTS\na\\[0\\] I\n\
        *D_NET a\\[0\\] 3\n*CONN\n*P a\\[0\\] I\n*I 1:a I\n*CAP\n1 1:a 3\n*RES\n\
        1 a\\[0\\] 1:a 10\n*END\n";
    for input in ["in", "vdd"] {
        let compiled = deck(input, file);
        assert_eq!(messages(&compiled), [""; 0], "{input}");
        assert_eq!(parts(&compiled).len(), 2);
    }
    // At a node of its own a pin that the file lacks is still reported.
    let compiled = deck("in", &file.replace("1:a", "1:b"));
    assert!(messages(&compiled).iter().any(|one| one.starts_with("the pin `a` of `xdut.x1`")));
}

/// Each file is for its own instance: a net that one lacks can be in another, and what is outside
/// of all instances belongs to the test bench.
#[test]
fn a_pin_is_missed_in_the_file_of_its_instance() {
    let deck = "V1 vdd 0 1\nV2 in 0 1\nXa in link vdd pair\nXb link out vdd pair\n\
        Xload link more vdd inv\nMload link link 0 0 n\n\
        .subckt pair a z vp\nX1 a mid vp inv\nX2 mid z vp inv\n.ends\n\
        .subckt inv a z vp\nMp z a vp vp p\nMn z a 0 0 n\n.ends\n.model n nmos\n\
        .model p pmos\n.parasitics net instance=xa\n.parasitics net instance=xb";
    let file = "*SPEF \"IEEE 1481-1998\"\n*DIVIDER /\n*DELIMITER :\n*C_UNIT 1 FF\n\
        *R_UNIT 1 OHM\n*D_NET a 3\n*CONN\n*P a I\n*I 1:PIN I\n*CAP\n1 1:PIN 3\n*RES\n\
        1 a 1:PIN 10\n*END\n";
    assert_eq!(messages(&lay(deck, &file.replace("PIN", "a"))), [""; 0]);
    let found = messages(&lay(deck, &file.replace("PIN", "b"))).join("\n");
    for (instance, net) in [("xa", "in"), ("xb", "link")] {
        let expected = format!(
            "the pin `a` of `{instance}.x1` is not in the file, and stays at the ideal node of \
             `{net}`"
        );
        assert!(found.contains(&expected), "{found}");
    }
    assert!(!found.contains("load"), "{found}");
    // A global supply is in no file either.
    let deck = "V1 vdd 0 1\n.global vdd\nXdut vdd out one\n.subckt one a z\nX1 a z vdd inv\n\
        .ends\n.subckt inv a z vp\nMp z a vp vp p\nMn z a 0 0 n\n.ends\n.model n nmos\n\
        .model p pmos\n.parasitics net instance=xdut";
    assert_eq!(messages(&lay(deck, &file.replace("PIN", "a"))), [""; 0]);
}

/// The form of OpenRCX: a map with escaped brackets and dollars, coupling in both nets, and
/// places of the pins and nodes.
#[test]
fn names_and_places_of_openrcx_fit() {
    let file = r#"*SPEF "ieee 1481-1999"
*DESIGN "count"
*VENDOR "The OpenROAD Project"
*PROGRAM "OpenROAD"
*DESIGN_FLOW "NAME_SCOPE LOCAL" "PIN_CAP NONE"
*DIVIDER /
*DELIMITER :
*BUS_DELIMITER []
*T_UNIT 1 NS
*C_UNIT 1 PF
*R_UNIT 1 OHM
*L_UNIT 1 HENRY

*NAME_MAP
*1 count\[0\]
*2 mid
*3 count\[0\]\$_DFF_
*4 _12_

*PORTS
*1 O

*D_NET *2 0.005
*CONN
*I *3:z O *C 1.5 2.5 *D inv
*I *4:a I *C 3.5 2.5 *D inv
*N *2:1 *C 2.5 2.5
*CAP
1 *3:z 0.001
2 *4:a 0.002
3 *2:1 *1:1 0.002
*RES
1 *3:z *2:1 10
2 *2:1 *4:a 20
*END

*D_NET *1 0.003
*CONN
*P *1 O *C 9 2
*I *4:z O *C 4 2 *D inv
*N *1:1 *C 5 2
*CAP
1 *1 0.001
2 *1:1 *2:1 0.002
*RES
1 *4:z *1:1 30
2 *1:1 *1 40
*END
"#;
    let compiled = lay(
        "V1 vdd 0 1\nV2 in 0 1\nXdut in out vdd count\n.subckt count d count[0] vp\n\
         Xcount[0]$_DFF_ d mid vp inv\nX_12_ mid count[0] vp inv\n.ends\n\
         .subckt inv a z vp\nMp z a vp vp p\nMn z a 0 0 n\n.ends\n.model n nmos\n\
         .model p pmos\n.parasitics net instance=xdut",
        file,
    );
    assert_eq!(messages(&compiled), [""; 0]);
    let parts = parts(&compiled);
    // The coupling is in both nets and counts once.
    assert_eq!(parts.iter().filter(|part| part.starts_with('c')).count(), 4, "{parts:#?}");
    assert_eq!(parts.iter().filter(|part| part.starts_with('r')).count(), 4, "{parts:#?}");
    assert_ne!(compiled.terminals("xdut.x_12_.mp")[1], "xdut.mid");
}
