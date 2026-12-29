//! The tables of the guide name parameters and quantities that exist.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// The rows of the only table below a heading of the netlist reference, as element and names.
fn rows(heading: &str) -> Vec<(String, Vec<String>)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/netlist.md");
    let text = std::fs::read_to_string(path).unwrap();
    let section = text.split_once(&format!("\n### {heading}\n")).unwrap().1;
    let table = section.lines().skip_while(|line| !line.starts_with("| ---")).skip(1);
    let rows = table.take_while(|line| line.starts_with('|')).map(|line| {
        let (element, names) = line.trim_matches('|').split_once(" | ").unwrap();
        let names = names.trim().trim_matches('`').split(' ').map(str::to_owned).collect();
        (element.trim().to_owned(), names)
    });
    rows.collect()
}

/// Statements with an element `z`, by the names that the tables use. `@` is the place of parameters.
fn elements(name: &str) -> &'static [&'static str] {
    match name {
        "Resistor" => &["r1 a 0 1k @"],
        "Capacitor" => &["c1 a 0 1n @"],
        "Inductor" => &["l1 a c 1m @\nr9 c 0 1"],
        "Expression source `v=`" => &["b1 d 0 v=1 @\nr9 d 0 1"],
        "Expression source `i=`" | "Expression source" => &["b1 a 0 i=1 @"],
        "`I`, `F`, `G`" => &["i1 a 0 1 @", "f1 a 0 v9 2 @", "g1 a 0 a 0 2 @"],
        "`V`, `I`" => &["v1 d 0 1 ac 1\nr9 d 0 1", "i1 a 0 1 ac 1"],
        "`E`, `F`, `G`, `H`" => {
            &["e1 d 0 a 0 2\nr9 d 0 1", "f1 a 0 v9 2", "g1 a 0 a 0 2", "h1 d 0 v9 2\nr9 d 0 1"]
        }
        "Switch" => &["s1 a 0 a 0 m\n.model m sw", "w1 a 0 v9 m\n.model m csw"],
        "Diode" => &["d1 a 0 m @\n.model m d"],
        "Bipolar transistor" => &["q1 a a 0 m @\n.model m npn(rb=1)"],
        "Bipolar transistor, VBIC" => &["q1 a a 0 m @\n.model m npn(level=4 rbi=1)"],
        "Bipolar transistor, HICUM" => &["q1 a a 0 m @\n.model m npn(level=8)"],
        "JFET, levels 1 and 2" => {
            &["j1 a a 0 m @\n.model m njf", "j1 a a 0 m @\n.model m njf(level=2)"]
        }
        "MESFET" => &["z1 a a 0 m @\n.model m nmf"],
        "MESFET, levels 2 to 4" => &[
            "z1 a a 0 m @\n.model m nmf(level=2)",
            "z1 a a 0 m @\n.model m nmf(level=3)",
            "z1 a a 0 m @\n.model m nmf(level=4)",
        ],
        "HFET" => &["z1 a a 0 m @\n.model m nhfet", "z1 a a 0 m @\n.model m nhfet(level=6)"],
        "MESFET, levels 2 to 4, and HFET" => {
            &["z1 a a 0 m\n.model m nmf(level=2)", "z1 a a 0 m\n.model m nhfet"]
        }
        "IGBT" => &["z1 a a 0 m @\n.model m nigbt(area=2 tau=1e5)\n.options dialect=pspice"],
        "GaAs transistor of PSpice" => &[
            "b1 a a 0 m @\n.model m gasfet\n.options dialect=pspice",
            "b1 a a 0 m @\n.model m gasfet(level=4)\n.options dialect=pspice",
        ],
        "MOSFET, levels 1 to 3, 6 and 9" => &[
            "m1 a a 0 0 m @\n.model m nmos",
            "m1 a a 0 0 m @\n.model m nmos(level=2)",
            "m1 a a 0 0 m @\n.model m nmos(level=3)",
            "m1 a a 0 0 m @\n.model m nmos(level=6)",
            "m1 a a 0 0 m @\n.model m nmos(level=9)",
        ],
        "BSIM1 and BSIM2" => &[
            "m1 a a 0 0 m @\n.model m nmos(level=4 tox=0.02 pb=1 pbsw=1)",
            "m1 a a 0 0 m @\n.model m nmos(level=5 tox=0.02 pb=1 pbsw=1 vbb=-5)",
        ],
        "HiSIM2" => &["m1 a a 0 0 m @\n.model m nmos(level=68 codfm=1 corg=1 rshg=1 corbnet=1)"],
        "HiSIM_HV" => {
            &["m1 a a 0 0 m @\n.model m nmos(level=73 codfm=1 corg=1 rshg=1 corbnet=1 xldld=0.1u)"]
        }
        "BSIMSOI, levels 10 and 58" => &["m1 a a 0 0 m @\n.model m nmos(level=58)"],
        "BSIMSOI" => &[
            "m1 a a 0 0 m\n.model m nmos(level=58)",
            "m1 a a 0 0 m\n.model m nmos(level=57)",
            "m1 a a 0 0 m\n.model m nmos(level=56)",
            "m1 a a 0 0 m\n.model m nmos(level=55)",
        ],
        "Power MOSFET" => &["m1 a a 0 m\n.model m vdmos nchan"],
        other => panic!("the test has no element for {other}"),
    }
}

/// Runs a netlist with one element and says what is wrong with it.
fn run(element: &str, request: &str) -> Result<(), String> {
    let netlist = format!("t\nv9 a 0 0.5\n{element}\n.op\n{request}\n.end\n");
    let mut process = Command::new(env!("CARGO_BIN_EXE_ohmic"))
        .args(["run", "-", "--strict"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process.stdin.take().unwrap().write_all(netlist.as_bytes()).unwrap();
    let ran = process.wait_with_output().unwrap();
    let messages = String::from_utf8(ran.stderr).unwrap();
    if ran.status.success() && messages.is_empty() { Ok(()) } else { Err(messages) }
}

#[test]
fn elements_take_the_parameters_of_the_guide() {
    let rows = rows("Parameters of elements");
    assert_eq!(rows.len(), 21);
    for (element, names) in rows {
        for (statement, name) in
            elements(&element).iter().flat_map(|e| names.iter().map(move |n| (e, n)))
        {
            // A doping per cubic centimetre.
            let value = if *name == "nsubcdfm" { "1e17" } else { "1" };
            let ran = run(&statement.replace('@', &format!("{name}={value}")), "");
            assert_eq!(ran, Ok(()), "{element}: {name}");
            // A name that does not exist is told, so that this test can fail.
            assert!(run(&statement.replace('@', &format!("{name}x=1")), "").is_err(), "{name}x");
        }
    }
}

#[test]
fn devices_have_the_quantities_of_the_guide() {
    let rows = rows("Quantities of devices");
    assert_eq!(rows.len(), 21);
    for (element, names) in rows {
        // Those that have a value only when the element gives one.
        let given = ["ac", "ic"].iter().filter(|name| names.iter().any(|n| n == *name));
        let given = if matches!(element.as_str(), "Bipolar transistor" | "IGBT") {
            String::new()
        } else {
            given.map(|name| format!("{name}=1 ")).collect()
        };
        for (statement, name) in
            elements(&element).iter().flat_map(|e| names.iter().map(move |n| (e, n)))
        {
            let device = &statement[..2];
            let ran = run(&statement.replace('@', &given), &format!(".save @{device}[{name}]"));
            assert_eq!(ran, Ok(()), "{element}: {name}");
        }
    }
}
