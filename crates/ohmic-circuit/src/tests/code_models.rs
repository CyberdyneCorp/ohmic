//! `A` elements.

use ohmic_base::Unknown;
use ohmic_event::Connection;

use super::{Compiled, clean, problems};

impl Compiled {
    /// The ports of an `A` element, one after the other.
    fn ports(&self, name: &str) -> String {
        let mut drafts = self.elaborator.code_drafts.iter().map(|draft| &draft.instance);
        let instance = drafts.find(|instance| instance.name == name).unwrap();
        let show = |connection: &Connection| {
            let name = |node: &Unknown| self.node_name(*node).to_owned();
            match connection {
                Connection::Digital { node, inverted: true } => format!("~{}", name(node)),
                Connection::Digital { node, .. } => name(node),
                Connection::Voltage([a, b]) => format!("v({},{})", name(a), name(b)),
                Connection::Current([a, b]) => format!("i({},{})", name(a), name(b)),
                Connection::Branch(_) => "branch".to_owned(),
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
R1 o b 1
"
    ));
    assert_eq!(compiled.ports("a1"), "v(a,0) v(a,b) branch | d e f");
    assert_eq!(compiled.ports("a2"), "~d e f | g");
    assert_eq!(compiled.ports("a3"), "~d e | ~bus[2]");
    assert_eq!(compiled.ports("a4"), "d | e |  | f | q | ");
    assert_eq!(compiled.ports("a5"), "g bus[2] | i(b,0) i(c,0)");
    assert_eq!(compiled.ports("a6"), "v(a,b) v(b,0) | v(o,0)");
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
        ("A1 [d 0] q and", "E0609", "0"),
        ("A1 [~a] [q] ad", "E0609", "~"),
        ("A1 [u] [%vnam v1] da", "E0609", "%vnam"),
        ("A1 [%vnam v9] [q] ad", "E0610", "v9"),
        ("A1 [d e] a and", "E0609", "a"),
        ("A1 [d e] q and\nB1 b 0 v=v(q)", "E0609", "v"),
        ("A1 [d e] q and\nE1 b 0 q 0 2", "E0609", "q"),
        ("A1 [d e] q and m=2", "E0603", "m"),
        ("A1", "E0602", "A1"),
        ("A1 [d e] q bad\n.model bad d_nothing", "E0607", "d_nothing"),
    ] {
        let found = problems(&format!("{MODELS}V1 a 0 1\n{line}\n"));
        let found: Vec<_> = found.iter().map(|(code, text)| (*code, text.as_str())).collect();
        assert_eq!(found, [(code, marked)], "{line}");
    }
}
