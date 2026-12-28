//! `A` elements.

use ohmic_base::Unknown;
use ohmic_event::Connection;

use super::{Compiled, clean, compile, problems};

impl Compiled {
    /// The ports of an `A` element, one after the other.
    fn ports(&self, name: &str) -> String {
        let mut drafts = self.elaborator.code_drafts.iter().map(|draft| &draft.instance);
        let instance = drafts.find(|instance| instance.name == name).unwrap();
        let show = |connection: &Connection| {
            let name = |node: &Unknown| self.node_name(*node).to_owned();
            match connection {
                Connection::Digital { node, inverted } | Connection::Real { node, inverted } => {
                    format!("{}{}", if *inverted { "~" } else { "" }, name(node))
                }
                Connection::Voltage([a, b]) => format!("v({},{})", name(a), name(b)),
                Connection::Current([a, b]) => format!("i({},{})", name(a), name(b)),
                Connection::Branch(_) => "branch".to_owned(),
                Connection::Conductance([a, b]) => format!("g({},{})", name(a), name(b)),
                Connection::Resistance([a, b]) => format!("h({},{})", name(a), name(b)),
            }
        };
        let port = |port: &Vec<Connection>| port.iter().map(show).collect::<Vec<_>>().join(" ");
        instance.ports.iter().map(port).collect::<Vec<_>>().join(" | ")
    }
}

const MODELS: &str = ".model and d_and(rise_delay=1n input_load=1p)
.model ff d_dff
.model ad adc_bridge
.model da dac_bridge
.model sum summer(in_gain=[1 {1+1}])
.model amp ilimit
.model sw aswitch
.model wind lcouple
.model shot oneshot
.model amount real_gain
.model convert d_to_real
.model apply real_to_v
";

#[test]
fn ports_take_every_spelling() {
    let compiled = clean(&format!(
        "{MODELS}V1 a 0 1
A1 [a %vd a b %vnam v1] [d e f] ad
A2 [ ~d %d e f ] g and
A3 [~ d e] ~bus[2] and
A4 d e null f q ff
A5 [g bus[2]] [%id(b 0)%i c] da
A6 [%vd(a b) %v b] o sum
A7 a %g null null %gd a b amp
A8 a (a b) sw
A9 %h a %hd b c wind
A10 %vd a b null %i c %id b 0 shot
A11 ~x %real y amount
A12 d null x convert
A13 y %vd b 0 apply
R1 o b 1
"
    ));
    assert_eq!(compiled.ports("a1"), "v(a,0) v(a,b) branch | d e f");
    assert_eq!(compiled.ports("a2"), "~d e f | g");
    assert_eq!(compiled.ports("a3"), "~d e | ~bus[2]");
    assert_eq!(compiled.ports("a4"), "d | e |  | f | q | ");
    assert_eq!(compiled.ports("a5"), "g bus[2] | i(b,0) i(c,0)");
    assert_eq!(compiled.ports("a6"), "v(a,b) v(b,0) | v(o,0)");
    assert_eq!(compiled.ports("a7"), "v(a,0) |  |  | g(a,b)");
    assert_eq!(compiled.ports("a8"), "v(a,0) | g(a,b)");
    assert_eq!(compiled.ports("a9"), "h(a,0) | h(b,c)");
    assert_eq!(compiled.ports("a11"), "~x | y");
    assert_eq!(compiled.ports("a12"), "d |  | x");
    assert_eq!(compiled.ports("a13"), "y | v(b,0)");
    assert_eq!(compiled.ports("a10"), "v(a,b) |  | i(c,0) | i(b,0)");
}

#[test]
fn subcircuits_keep_their_own_nodes() {
    let compiled = clean(&format!(
        "{MODELS}V1 a 0 1
A1 [a a] [d e] ad
X1 d e q cell
.subckt cell x y z
A1 [x y] mid and
A2 [mid ~x] z and
.ends"
    ));
    assert_eq!(compiled.ports("x1.a1"), "d e | x1.mid");
    assert_eq!(compiled.ports("x1.a2"), "x1.mid ~d | q");
}

#[test]
fn mistakes_are_located() {
    for (line, code, marked) in [
        ("A1 [d e] q nope", "E0606", "nope"),
        ("A1 [d e q and", "E0609", "A1 [d e q and"),
        ("A1 d q and", "E0609", "d"),
        ("A1 [d e] [q] and", "E0609", "["),
        ("A1 [] q and", "E0609", "["),
        ("A1 null q and", "E0609", "null"),
        ("A1 [d e] q z and", "E0604", "z"),
        ("A1 [d e] %v q and", "E0609", "%v"),
        ("A1 [d e] %x q and", "E0602", "%x"),
        ("A1 [d e] 0 and", "E0609", "0"),
        ("A1 [~a] [q] ad", "E0609", "~"),
        ("A1 [u] [%vnam v1] da", "E0609", "%vnam"),
        ("A1 [%vnam v9] [q] ad", "E0610", "v9"),
        ("A1 [d e] q and\nB1 b 0 v=v(q)", "E0609", "v"),
        ("A1 [d e] q and\nE1 b 0 q 0 2", "E0609", "q"),
        ("A1 [d e] q and m=2", "E0603", "m"),
        ("A1 a %v a b sw", "E0609", "%v"),
        ("A1 %g a (a b) sw", "E0609", "%g"),
        ("A1 null (a b) sw", "E0609", "null"),
        ("A1 a 0 %v b 0 wind", "E0609", "%v"),
        ("X1 a cell m=2\n.subckt cell x\nA1 x (x 0) sw\n.ends", "E0613", "A1 x (x 0) sw"),
        ("A1", "E0602", "A1"),
        ("A1 d null x convert\nA2 [x e] q and", "E0609", "x"),
        ("A1 d null x convert\nR1 x 0 1", "E0609", "x"),
        ("A1 %d x y amount", "E0609", "%d"),
        ("A1 x 0 amount", "E0609", "0"),
        ("A1 [d e] q bad\n.model bad d_nothing", "E0607", "d_nothing"),
    ] {
        let found = problems(&format!("{MODELS}V1 a 0 1\n{line}\n"));
        let found: Vec<_> = found.iter().map(|(code, text)| (*code, text.as_str())).collect();
        assert_eq!(found, [(code, marked)], "{line}");
    }
}

/// The kind, the ports and the voltages are those that `listing e` of ngspice 47 shows.
#[test]
fn a_node_on_both_sides_gets_the_bridge_of_ngspice() {
    let compiled = compile(
        ".param vcc=5\nV1 a 0 1\nX1 a y s\nA3 [a 0] q and\nA4 q y buf\nA5 y r buf\nA6 a z buf\n\
         R1 y 0 1k\nR2 z 0 1k\n.subckt s in out vcc=3\nA1 in out buf\n.ends\n\
         .model buf d_buffer\n.model and d_and",
    );
    assert!(compiled.diagnostics.is_empty(), "{:?}", compiled.diagnostics);
    let number = |model: &ohmic_device::ModelCard, name| match model.params.get(name) {
        Some(ohmic_device::ParamValue::Number(value)) => Some(*value),
        _ => None,
    };
    let bridges: Vec<_> = compiled
        .elaborator
        .code_drafts
        .iter()
        .map(|draft| &draft.instance)
        .filter(|instance| instance.model.kind.ends_with("_bridge"))
        .map(|bridge| {
            let model = &bridge.model;
            (&bridge.name[..], &model.kind[..], number(model, "in_low"), number(model, "out_high"))
        })
        .collect();
    assert_eq!(
        bridges,
        [
            ("a$atod", "adc_bridge", Some(1.5), None),
            ("y$bidi", "bidi_bridge", Some(1.5), Some(3.0)),
            ("z$dtoa", "dac_bridge", None, Some(5.0)),
        ]
    );
}

#[test]
fn a_bridge_without_a_supply_warns_of_its_voltage() {
    let compiled = compile("V1 a 0 1\nA1 a y buf\nR1 y 0 1\n.model buf d_buffer");
    let found: Vec<_> = compiled.diagnostics.iter().map(|one| (one.code, &one.message)).collect();
    assert!(found.len() == 1 && found[0].0 == "W0603", "{found:?}");
    assert!(found[0].1.contains("a 1 has 3.3 V"), "{found:?}");
}
