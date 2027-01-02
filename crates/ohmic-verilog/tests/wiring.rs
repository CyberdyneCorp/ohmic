//! Modules that only connect others, and the errors for all that does more.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_verilog::wiring::{End, Pins, Wiring};
use ohmic_verilog::{Library, Options};
use ohmic_veriloga::NoFiles;

fn library(text: &str) -> Library {
    Library::parse("a.v", text, &NoFiles, &Options::default())
        .unwrap_or_else(|failure| panic!("{text}: {:?}", failure.problems))
}

fn wirings(text: &str) -> Vec<Wiring> {
    library(text).wirings().unwrap_or_else(|problems| panic!("{text}: {problems:?}"))
}

/// The name of each end, such as `d[3]`, `1` or `z`.
fn names(wiring: &Wiring, ends: &[End]) -> Vec<String> {
    let name = |end: &End| match end {
        End::Net(at) => {
            let net = &wiring.nets[*at as usize];
            net.bit.map_or_else(|| net.name.to_string(), |bit| format!("{}[{bit}]", net.name))
        }
        End::Level(level) => u8::from(*level).to_string(),
        End::Open => "z".to_owned(),
    };
    ends.iter().map(name).collect()
}

#[test]
fn bits_are_in_the_order_of_their_vectors() {
    let text = "module top (input [1:0] a, output [0:1] y);\n\
                wire \\n[0] ;\n\
                box u1 (.p({a[0], 2'b10, \\n[0] }), .q(y), .r());\n\
                box u2 (a[1:0], 1'bz);\nassign y[0] = a[1];\nendmodule\n";
    let found = wirings(text);
    let [top] = &found[..] else { panic!("{found:?}") };
    let ports: Vec<_> = top.ports.iter().map(|port| (&*port.name.text, port.nets.len())).collect();
    assert_eq!(ports, [("a", 2), ("y", 2)]);
    let Pins::Named(pins) = &top.instances[0].pins else { panic!("{:?}", top.instances[0]) };
    let pins: Vec<_> = pins.iter().map(|(_, ends)| names(top, &ends.bits)).collect();
    assert_eq!(pins, [vec!["a[0]", "1", "0", "n[0]"], vec!["y[0]", "y[1]"], vec![]]);
    let Pins::Ordered(pins) = &top.instances[1].pins else { panic!("{:?}", top.instances[1]) };
    let pins: Vec<_> = pins.iter().map(|ends| names(top, &ends.bits)).collect();
    assert_eq!(pins, [vec!["a[1]", "a[0]"], vec!["z"]]);
    assert_eq!(names(top, &top.joints[0].ends), ["y[0]", "a[1]"]);
}

#[test]
fn whatever_does_more_than_connect_is_an_error_at_its_line() {
    for body in [
        "assign y = ~a;",
        "assign #1 y = a;",
        "reg r; always @(a) r = a;",
        "initial $finish;",
        "and g (y, a, a);",
        "box u (.p(a & y));",
        "box #2 u (a y);",
    ] {
        let text = format!("module top (input a, output y);\n\n{body}\nendmodule\n");
        let read = Library::parse("a.v", &text, &NoFiles, &Options::default());
        let problems = match read {
            Ok(library) => library.wirings().err().unwrap_or_default(),
            Err(failure) => failure.problems,
        };
        let first = problems.first().unwrap_or_else(|| panic!("nothing wrong with {body}"));
        let before = &text[..first.place.span.start as usize];
        assert_eq!(before.matches('\n').count(), 2, "{body}: {first:?}");
    }
}
