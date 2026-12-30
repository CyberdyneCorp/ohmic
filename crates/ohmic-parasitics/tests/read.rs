//! Files of our own in both formats, against sums by hand, and damaged ones.

use ohmic_base::{Severity, SourceId};
use ohmic_parasitics::{Corner, Network, PinKind, read};
use proptest::prelude::*;

/// Two nets between inverters, with a capacitor between them.
const SPEF: &str = r#"*SPEF "IEEE 1481-1998"
*DESIGN "pair"
*DATE "Mon Jan 4 2027"
*VENDOR "none"
*PROGRAM "by hand"
*VERSION "1"
*DESIGN_FLOW "NONE"
*DIVIDER /
*DELIMITER :
*BUS_DELIMITER [ ]
*T_UNIT 1 PS
*C_UNIT 1 FF
*R_UNIT 1 KOHM
*L_UNIT 1 HENRY
// The numbers of names
*NAME_MAP
*1 out
*2 Top/x1
*3 x2
*4 bus\[3\]
*GROUND_NETS vss
*PORTS
*1 O *C 0.0 1.0
*D_NET *1 7.0
*CONN
*P *1 O *C 0.0 1.0 *L 2.0
*I *2:Z O *C 1.0 2.0 *D INV
*N *1:7 *C 3.0 4.0
*CAP
1 *1 1.0
2 *2:Z 2.0
3 *1:7 1.0:1.5:4.0
4 *1:7 *4:2 2.5
*RES
1 *2:Z *1:7 0.1
2 *1:7 *1 0.2:0.3:0.4
*END
*D_NET *4 3.5
*V 100
*CONN
*I *3:A I *L 1.0
*CAP
1 *3:A 1.0
2 *4:2 *1:7 2.5
*RES
1 *3:A *4:2 0.05
*END
"#;

const DSPF: &str = r"* Written by hand
*|DSPF 1.0
*|DESIGN pair
*|DIVIDER /
*|DELIMITER :
*|GROUND_NET vss
.SUBCKT pair out vss
*|NET out 7FF
*|P (out O 0 0.0 1.0)
*|I (Top/x1:Z Top/x1 Z O 0 1.0 2.0)
*|S (out:7 3.0 4.0)
C1 out vss 1f
C2 Top/x1:Z 0 2f $X=1 $Y=2
C3 out:7 0
+ 1.5f
R1 Top/x1:Z out:7 0.1k
R2 out:7 out 300
*|NET bus[3] 3.5F
*|I (x2:A x2 A I 0 1.0 2.0)
*|S (bus[3]:2)
C4 bus[3]:2 out:7 2.5f
C5 x2:A 0 1f
R3 x2:A bus[3]:2 50
* Instance Section
XX1 out vss inv
R9 a b 5
.ENDS
";

fn good(text: &str, corner: Corner) -> Network {
    let (network, messages) = read(text, SourceId(0), corner);
    assert!(messages.is_empty(), "{messages:?}");
    network
}

fn messages(text: &str) -> Vec<String> {
    let (_, messages) = read(text, SourceId(0), Corner::Typical);
    messages
        .into_iter()
        .map(|message| {
            let at = message.span.start as usize..message.span.end as usize;
            format!("{:?} `{}`: {}", message.severity, &text[at], message.message)
        })
        .collect()
}

/// The parts with the names of their nodes, in an order that does not depend on the file.
fn listed(network: &Network) -> Vec<String> {
    let list = |letter: char, parts: &[ohmic_parasitics::Branch]| -> Vec<String> {
        let one = |part: &ohmic_parasitics::Branch| {
            let is_ground = |node| network.grounds.contains(&node);
            let mut names =
                part.ends.map(|end| if is_ground(end) { "0" } else { network.name(end) });
            names.sort_unstable();
            format!("{letter} {} {} {:.6e}", names[0], names[1], part.value)
        };
        parts.iter().map(one).collect()
    };
    let mut all = list('r', &network.resistors);
    all.extend(list('c', &network.capacitors));
    all.sort();
    all
}

#[test]
fn both_formats_give_the_same_network() {
    let (spef, dspf) = (good(SPEF, Corner::Typical), good(DSPF, Corner::Typical));
    let expected = [
        "c 0 out 1.000000e-15",
        "c 0 out:7 1.500000e-15",
        "c 0 top/x1:z 2.000000e-15",
        "c 0 x2:a 1.000000e-15",
        "c bus[3]:2 out:7 2.500000e-15",
        "r bus[3]:2 x2:a 5.000000e1",
        "r out out:7 3.000000e2",
        "r out:7 top/x1:z 1.000000e2",
    ];
    assert_eq!(listed(&spef), expected);
    assert_eq!(listed(&dspf), expected);
    for network in [&spef, &dspf] {
        assert_eq!((network.divider, network.delimiter), ('/', ':'));
        let names: Vec<_> = network.nets.iter().map(|net| network.name(net.node)).collect();
        assert_eq!(names, ["out", "bus[3]"]);
        // By hand: 1 + 2 + 1.5 + 2.5 and 1 + 2.5.
        assert!((network.capacitance(0) - 7.0e-15).abs() < 1e-24);
        assert!((network.capacitance(1) - 3.5e-15).abs() < 1e-24);
        let pins = &network.nets[0].pins;
        assert_eq!(pins[0].kind, PinKind::Port);
        assert_eq!(pins[1].kind, PinKind::Of { instance: "top/x1".into(), pin: "z".into() });
        assert!(pins[1].is_output);
    }
}

#[test]
fn a_corner_chooses_one_of_three_values() {
    let sum = |corner| good(SPEF, corner).capacitance(0) * 1e15;
    assert!((sum(Corner::Minimum) - 6.5).abs() < 1e-9);
    assert!((sum(Corner::Maximum) - 9.5).abs() < 1e-9);
    let two = SPEF.replace("1.0:1.5:4.0", "1.0:4.0");
    assert!((good(&two, Corner::Maximum).capacitance(0) * 1e15 - 9.5).abs() < 1e-9);
    assert!(messages(&two)[0].contains("neither is the typical one"));
}

#[test]
fn a_net_without_details_has_its_total_capacitance() {
    let text = "*SPEF \"x\"\n*C_UNIT 2 PF\n*D_NET a 1.5\n*END\n";
    assert_eq!(listed(&good(text, Corner::Typical)), ["c 0 a 3.000000e-12"]);
}

/// Nets of SPICE are often called `3`, and some files write the node `0`. Such a word before the
/// last value of a line is a node.
#[test]
fn nodes_can_look_like_numbers() {
    let text = "*SPEF \"x\"\n*C_UNIT 1 FF\n*D_NET 2 12\n*CAP\n1 2:1 0 5 // five\n2 2:1 3:1 7\n\
                3 2:1 1:2:3 *SC 1:0.5\n*END\n";
    let (network, messages) = read(text, SourceId(0), Corner::Typical);
    assert_eq!(messages.len(), 1, "{messages:?}");
    let expected = ["c 0 2:1 2.000000e-15", "c 0 2:1 5.000000e-15", "c 2:1 3:1 7.000000e-15"];
    assert_eq!(listed(&network), expected);
    // Several entries on one line.
    let text = "*SPEF \"x\"\n*C_UNIT 1 FF\n*D_NET a 3\n*CAP\n1 a 1 2 a:1 2\n*END\n";
    let expected = ["c 0 a 1.000000e-15", "c 0 a:1 2.000000e-15"];
    assert_eq!(listed(&good(text, Corner::Typical)), expected);
}

/// The total of a net counts where no capacitor stands for it, in its own part or in another.
#[test]
fn a_dspf_net_without_capacitors_has_its_total_capacitance() {
    let text = "*|DSPF 1.0\n*|NET a 30f\n*|NET b 5f\nC1 b c:1 5f\n*|NET c 5f\n*|NET d\n";
    assert_eq!(
        listed(&good(text, Corner::Typical)),
        ["c 0 a 3.000000e-14", "c b c:1 5.000000e-15"]
    );
    assert!(messages("*|NET a much\n")[0].contains("this capacitance of a net is no number"));
}

#[test]
fn what_a_spef_file_has_wrong_is_reported_at_its_place() {
    let change = |from: &str, to: &str| {
        assert!(SPEF.contains(from), "{from}");
        messages(&SPEF.replacen(from, to, 1)).join("\n")
    };
    for (from, to, expected) in [
        ("*C_UNIT 1 FF", "*C_UNIT 1 KG", "Error `1 KG`: `*C_UNIT` needs a number and one of FF"),
        ("*3 x2\n", "", "Error `*3:A`: the map of names has no `*3`"),
        ("2 *4:2 *1:7 2.5", "2 *4:2 *1:7 3.5", "Warning `*1:7 *4:2 2.5`: the two nets"),
        ("*D_NET *4", "*R_NET *4", "Warning `*R_NET`: a net of the kind"),
        ("*RES\n1 *3", "*INDUC\n1 *3", "Error `*INDUC`: inductors of nets are not supported"),
        ("1 *3:A *4:2 0.05", "1 *3:A *1:7 0.05", "Error `*3:A *1:7 0.05`: the node `out:7`"),
        ("1 *3:A *4:2 0.05", "1 *3:A *4:2 -5", "Error `*3:A *4:2 -5`: a resistance is"),
        ("1 *3:A *4:2 0.05", "1 *3:A *4:2 nan", "Error `nan`: `nan` is not a number"),
        ("*I *3:A I", "*I *3:A X", "Error `X`: a direction is"),
        ("*END\n*D_NET", "*D_NET", "Error `*D_NET`: this net has no `*END`"),
        ("*DIVIDER /", "*DIVIDER ab", "Error `ab`: `*DIVIDER` needs one character"),
        ("*PORTS", "*PARTS", "Error `*PARTS`: there is no statement"),
        ("*D_NET *4", "*D_NET *1", "Error `*1`: there is already a net or node `out`"),
    ] {
        let found = change(from, to);
        assert!(found.contains(expected), "{to}: {found}");
    }
}

#[test]
fn what_a_dspf_file_has_wrong_is_reported_at_its_place() {
    for (from, to, expected) in [
        ("*|I (x2:A x2 A I 0 1.0 2.0)", "*|I (x2:A)", "Error `*|I`: `*|I` is not complete"),
        ("C5 x2:A 0 1f", "C5 x2:A 0 ten", "Error `ten`: `ten` is not a number"),
        ("C5 x2:A 0 1f", "C5 x2:A 0", "Error `C5`: `C5` needs two nodes and a value"),
        ("C5 x2:A 0 1f", "C5 x2:A 0 1f tc=1", "Warning `tc=1`: `tc=1` and what follows"),
        ("C5 x2:A 0 1f", "L5 x2:A 0 1n", "Error `L5`: inductors of nets are not supported"),
        ("*|NET out 7FF\n", "", "Error `*|P`: this pin or node stands before the first"),
        ("*|DESIGN", "*|DESSIN", "Warning `*|DESSIN`: `*|dessin` is not known"),
        ("*|DIVIDER /", "*|DIVIDER", "Error `*|DIVIDER`: `*|DIVIDER` is not complete"),
    ] {
        assert!(DSPF.contains(from), "{from}");
        let found = messages(&DSPF.replacen(from, to, 1)).join("\n");
        assert!(found.contains(expected), "{to}: {found}");
    }
}

#[test]
fn other_files_are_no_parasitics() {
    for text in ["", "* a netlist\nR1 a b 5\n", "\0\u{1}"] {
        assert!(messages(text)[0].contains("a SPEF file begins with `*SPEF`"));
    }
}

/// Numbers that stand for long names must not fill the memory.
#[test]
fn names_have_a_limit_in_proportion_to_the_file() {
    let long = "n".repeat(4000);
    let mut text = format!("*SPEF \"x\"\n*NAME_MAP\n*1 {long}\n*D_NET *1 0\n*RES\n");
    for index in 0..100_000 {
        text += &format!("1 *1:{index} *1:{} 1\n", index + 1);
    }
    let found = messages(&text);
    assert!(found.last().is_some_and(|last| last.contains("too long for its size")), "{found:?}");
    assert!(found.len() < 30);
}

fn check_damaged(text: &str) -> Result<(), TestCaseError> {
    let (network, messages) = read(text, SourceId(0), Corner::Typical);
    prop_assert!(messages.len() <= 22);
    for message in &messages {
        let at = message.span.start as usize..message.span.end as usize;
        prop_assert!(text.get(at).is_some(), "{message:?}");
    }
    let is_complete = !messages.iter().any(|message| message.severity == Severity::Error);
    let values = network.resistors.iter().chain(&network.capacitors).map(|part| part.value);
    prop_assert!(!is_complete || values.into_iter().all(f64::is_finite));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    /// Words of both files in any order.
    #[test]
    fn shuffled_files_do_not_panic(
        is_spef in any::<bool>(),
        picks in prop::collection::vec((0..200_usize, 0..4_u8), 0..150),
    ) {
        let source = if is_spef { SPEF } else { DSPF };
        let words: Vec<&str> = source.split_whitespace().collect();
        let mut text = if is_spef { "*SPEF ".to_owned() } else { "*|NET a 1\n".to_owned() };
        for (pick, end) in picks {
            text += words[pick % words.len()];
            text += if end == 0 { "\n" } else { " " };
        }
        check_damaged(&text)?;
    }

    /// Single characters changed, and the end cut off.
    #[test]
    fn damaged_files_do_not_panic(
        is_spef in any::<bool>(),
        changes in prop::collection::vec((0..2000_usize, any::<char>()), 1..8),
        end in 0..2000_usize,
    ) {
        let mut text: Vec<char> = if is_spef { SPEF } else { DSPF }.chars().collect();
        for (at, sign) in changes {
            let length = text.len();
            text[at % length] = sign;
        }
        text.truncate(end);
        check_damaged(&text.into_iter().collect::<String>())?;
    }
}
