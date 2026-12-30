//! Netlists as programs for schematics write them, with numbers from ngspice 47. In
//! `files/schematics`, Xschem wrote its netlists from drawings of our own. That of KiCad was
//! written by hand in the form that its documents and published netlists have.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::{CancelToken, Diagnostic};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::{Changes, Dialect, LoadContext, Session};

const ELEMENTS: &str = include_str!("files/schematics/xschem_elements.spice");
const KICAD: &str = include_str!("files/schematics/kicad_board.spice");
const HIERARCHY: &str = include_str!("files/schematics/xschem_hierarchy.spice");

fn load(text: &str, dialect: Dialect) -> (Option<Session>, Vec<Diagnostic>) {
    let context = LoadContext { usual_dialect: dialect, ..LoadContext::default() };
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files/schematics");
    let path = PathBuf::from(folder).join("drawing.spice");
    let changes = Changes::default();
    let (session, loaded) =
        Session::parse_changed_in(path, text.to_owned(), &[], &changes, context);
    (session, loaded.diagnostics)
}

/// The first table of a netlist without any message.
#[track_caller]
fn run_in(text: &str, dialect: Dialect) -> (Session, Table) {
    let (session, diagnostics) = load(text, dialect);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    let mut session = session.unwrap();
    let table = simulate(&mut session);
    (session, table)
}

fn simulate(session: &mut Session) -> Table {
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    sink.into_tables().remove(0)
}

fn last(table: &Table, name: &str) -> f64 {
    let index = table.info.variables.iter().position(|variable| variable.name == name);
    *table.columns[index.unwrap_or_else(|| panic!("no `{name}`"))].last().unwrap()
}

#[track_caller]
fn compare(table: &Table, expected: &[(&str, f64)], tolerance: f64) {
    for (name, value) in expected {
        let found = last(table, name);
        let size = value.abs().max(1e-6);
        assert!((found - value).abs() < tolerance * size, "{name}: {found}, not {value}");
    }
}

#[test]
fn every_element_that_xschem_writes() {
    let (_, table) = run_in(ELEMENTS, Dialect::Ngspice);
    let expected = [
        ("v(a)", 0.39968),
        ("v(e)", 0.6377),
        ("v(f)", 0.63769),
        ("v(g)", 2.24205),
        ("v(h)", 0.39968),
        ("v(i)", 3.9968),
        ("v(j)", 0.379675),
        ("v(k)", 1.19904),
        ("v(l)", 0.39968),
        ("v(m)", 0.799361),
        ("v(o)", 0.039968),
        ("v(r)", 5.0),
        ("v(t)", 4.97261),
        ("v(u)", 4.6),
        ("v(v)", 4.995),
        ("v(w)", 3.0),
        ("v(y)", 39.968),
        ("i(vmeas)", 0.00039968),
        ("i(v3)", -0.00548501),
    ];
    compare(&table, &expected, 2e-5);
}

#[test]
fn a_hierarchy_with_buses_and_statements_inside() {
    let (session, table) = run_in(HIERARCHY, Dialect::Ngspice);
    let expected = [
        ("v(d[1])", 3.0),
        ("v(d[0])", 3.0),
        ("v(q1)", 3.0),
        ("v(zn)", 3.0),
        ("@r.x5.r1[i]", 0.0006),
        ("i(v1)", -0.0006),
    ];
    compare(&table, &expected, 1e-5);
    // The ammeter inside `filt` is saved by the subcircuit itself.
    let saves: Vec<&str> = session.deck().saves.iter().map(|save| save.signal.as_str()).collect();
    assert!(saves.contains(&"i(x3.vm)"), "{saves:?}");
    assert!(saves.contains(&"@m.x4.x1.m1[id]"), "{saves:?}");
}

#[test]
fn savecurrents_names_the_currents_of_every_device_as_ngspice_does() {
    let netlist = "* drawing\n.options savecurrents\n.tran 10n 1u\nV1 in 0 pwl(0 0 1u 1)\n\
        x1 in s\n.subckt s a\nR1 a 0 1k\nC1 a 0 2n m=2\n.ends\nQ1 c in 0 0 qn\nR2 in c 1k\n\
        .model qn npn(iss=1e-15)\nI1 0 k 1m\nR3.b k 0 1k\nM1 in in 0 0 mn\n.model mn nmos\n\
        J1 in 0 0 jn\n.model jn njf\nD1 0 in dd\n.model dd d\n\
        W1 in 0 V1 ws\n.model ws csw(it=1 roff=1k)\n.end\n";
    let (_, table) = run_in(netlist, Dialect::Ngspice);
    // The current of both capacitors is C dv/dt.
    let expected = [
        ("@r.x1.r1[i]", 1e-3),
        ("@c.x1.c1[i]", 4e-3),
        ("@i1[current]", 1e-3),
        ("@r3.b[i]", 1e-3),
        ("@w1[i]", 1e-3),
    ];
    compare(&table, &expected, 1e-3);
    let sum = |device: &str, parts: &[&str]| {
        parts.iter().map(|part| last(&table, &format!("@{device}[{part}]"))).sum::<f64>()
    };
    assert!(sum("q1", &["ic", "ib", "ie", "is"]).abs() < 1e-15);
    assert!(sum("m1", &["id", "ig", "is", "ib"]).abs() < 1e-9);
    assert!(sum("j1", &["id", "ig", "is"]).abs() < 1e-9);
    assert!(last(&table, "@d1[id]") < 0.0);
    // Without the option there are none.
    let (_, table) = run_in(&netlist.replace(".options savecurrents", ""), Dialect::Ngspice);
    assert!(table.info.variables.iter().all(|variable| !variable.name.starts_with('@')));
}

#[test]
fn a_quantity_saved_in_a_subcircuit_is_that_of_its_own_device() {
    let netlist = "* drawing\nx1 1 s\n.subckt s a\nR1 a 0 1k\n.save @r1[i] @r.x1.r1[r] @r2[i]\n\
                   .ends\nR1 1 0 10\nR2 1 0 30\nV1 1 0 3\n.op\n.end\n";
    let (_, table) = run_in(netlist, Dialect::Ngspice);
    let expected = [("@x1.r1[i]", 3e-3), ("@r.x1.r1[r]", 1e3), ("@r2[i]", 0.1)];
    compare(&table, &expected, 1e-9);
}

/// A transistor of a design kit as its symbol writes it, with a stand-in for the model.
const SIZES: &str = "* drawing
.param w=100
XM1 d g 0 0 kit_nfet L=0.15 W=6 nf=3 ad='int((nf+1)/2) * W/nf * 0.29' pd='2*int((nf+1)/2) * (W/nf + 0.29)'
+ nrd='0.29 / W' sa=0 mult=1 m='nf-1'
.subckt kit_nfet d g s b  l=1 w=1 nf=1 ad=0 pd=0 nrd=0 sa=0 mult=1
R1 d s {ad}
R2 d s {pd}
R3 d s {nrd}
R4 g 0 1
.ends
V1 d 0 1
V2 g 0 1
.op
.end
";

#[test]
fn sizes_of_design_kits_read_the_other_parameters_of_their_element() {
    // Measured in ngspice, where `w` is that of the transistor and not that of the drawing.
    let (_, table) = run_in(SIZES, Dialect::Ngspice);
    let conductance = 1.0 / (2.0 * 2.0 * 0.29) + 1.0 / (4.0 * 2.29) + 6.0 / 0.29;
    let expected = [("i(v1)", -2.0 * conductance), ("i(v2)", -2.0)];
    compare(&table, &expected, 1e-9);
    // The kit of SkyWater defines them inside.
    let inside = SIZES.replace("s b  l=1 w=1 nf=1", "s b\n.param l=1 w=1 nf=1");
    let (_, table) = run_in(&inside, Dialect::NgspiceHs);
    compare(&table, &expected, 1e-9);
}

#[test]
fn powers_of_negative_numbers_follow_the_behavior_for_design_kits() {
    let netlist = "* drawing\n.param a='(0-2)**0.4' b='(0-2)**0.6' c='(0-2)**3.5'\n\
        V1 x 0 'a'\nV2 y 0 'b'\nV3 z 0 'c'\nV4 n 0 -2\nB1 p 0 v=v(n)**2.5\nR1 p 0 1\n\
        B2 q 0 v=v(n)**2.4\nB3 r 0 v=v(0)**0\nR2 q r 1\n.op\n.end\n";
    // Of ngspice 47 with and without `set ngbehavior=hsa`.
    let kits = [("v(x)", 1.0), ("v(y)", -2.0), ("v(z)", 16.0), ("v(p)", -8.0), ("v(q)", 4.0)];
    let usual = [("v(x)", 1.31951), ("v(y)", 1.51572), ("v(z)", 11.3137), ("v(p)", 0.0)];
    compare(&run_in(netlist, Dialect::NgspiceHs).1, &kits, 1e-9);
    compare(&run_in(netlist, Dialect::Ngspice).1, &usual, 1e-5);
}

#[test]
fn statements_of_a_subcircuit_say_how_to_keep_them_out() {
    let netlist = "* drawing\nx1 a s\nV1 a 0 1\n.subckt s a\nR1 a 0 1k\n.tran 1n 1u\n.ends\n.end\n";
    let (session, diagnostics) = load(netlist, Dialect::Ngspice);
    assert!(session.is_none());
    let help = diagnostics[0].help.as_deref().unwrap();
    assert!(help.contains("only_toplevel=true"), "{help}");
}

#[test]
fn every_model_that_kicad_offers() {
    let expected = [
        ("v(net-_q1-c_)", 3.27276),
        ("v(net-_q1-e_)", 1.82961),
        ("v(net-_d2-k_)", 1.37609),
        ("v(net-_s1-pad3_)", 11.9978),
        ("v(net-_s2-pad3_)", 3.2967),
        ("v(/wiper)", 9.0),
        ("v(/drain)", 0.0174062),
        ("v(/jd)", 9.75),
        ("v(/b1)", 8.3),
        ("v(/tl)", 2.5),
        ("v(/ol)", 2.47528),
        ("v(/k1)", 2.49648),
        ("v(/amp)", 11.988),
        ("v(/~reset)", 1.65),
        ("v(/pc)", 1.36057),
        ("i(r1)", 0.00185686),
        ("i(q1:b)", 8.46549e-6),
        ("i(xu1:out)", -0.00119867),
        ("r1:power", 0.0162053),
        ("i(v3)", -0.0032967),
    ];
    // The behavior that KiCad sets for models written for PSpice and LTspice.
    for dialect in [Dialect::Ngspice, Dialect::from_behavior("kiltpsa").unwrap()] {
        let (session, diagnostics) = load(KICAD, dialect);
        let mut session = session.unwrap();
        let [message] = &diagnostics[..] else { panic!("{diagnostics:#?}") };
        assert_eq!(
            message.message,
            "the currents of `arv1` cannot be measured, so this is left out"
        );
        let table = simulate(&mut session);
        assert_eq!(session.deck().circuit.title, "KiCad schematic");
        compare(&table, &expected, 1e-3);
    }
}

#[test]
fn a_label_for_the_ground_only_is_the_ground_in_kicad() {
    let circuit = "V1 a /gnd 5\nR1 a /gnd 1k\nR2 /sub/gnd 0 1k\nI1 0 /sub/gnd 1m\n.op\n.end\n";
    let (_, table) = run_in(&format!(".title KiCad schematic\n{circuit}"), Dialect::Ngspice);
    compare(&table, &[("v(a)", 5.0), ("v(/sub/gnd)", 1.0)], 1e-9);
    // Elsewhere it is a node like others.
    let grounded = circuit.replace(".op", "R3 /gnd 0 1\nI2 0 /gnd 1\n.op");
    let (_, table) = run_in(&format!("other\n{grounded}"), Dialect::Ngspice);
    compare(&table, &[("v(/gnd)", 1.0), ("v(a)", 6.0)], 1e-9);
}

#[test]
fn dc_can_stand_before_a_value_that_has_one() {
    // KiCad makes `DC dc 3 SIN(...)` from the value `dc 3 SIN(...)`. Measured in ngspice.
    let netlist = ".title KiCad schematic\nV1 a 0 DC dc 3 SIN(0 1 1k)\nR1 a 0 1\n.op\n.end\n";
    let (_, table) = run_in(netlist, Dialect::Ngspice);
    compare(&table, &[("v(a)", 3.0)], 1e-9);
}

#[test]
fn statements_can_come_from_outside_of_the_netlist() {
    let netlist = ".title KiCad schematic\nV1 a 0 1\nR1 a 0 {r}\n.end\n".to_owned();
    let statements = vec![".param r=2".to_owned(), ".op".to_owned()];
    let context = LoadContext { statements, ..LoadContext::default() };
    let (session, loaded) = Session::parse_in("board.cir".into(), netlist, &[], context);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    compare(&simulate(&mut session.unwrap()), &[("i(v1)", -0.5)], 1e-9);
}

#[test]
fn a_seventh_value_of_a_sine_is_left_out() {
    let netlist = |more: &str| {
        format!(
            ".title KiCad schematic\nV1 a 0 DC 0 SIN( 0 5 1k 0 0 0 {more}) AC 5\nR1 a 0 1\n\
                 .tran 1u 0.25m\n.end\n"
        )
    };
    let (session, diagnostics) = load(&netlist("5 "), Dialect::Ngspice);
    assert!(session.is_some());
    assert!(diagnostics[0].message.contains("the seventh is left out"), "{diagnostics:?}");
    // It is a number of cycles in LTspice.
    assert!(load(&netlist("5 "), Dialect::Ltspice).0.is_none());
    compare(&run_in(&netlist(""), Dialect::Ngspice).1, &[("v(a)", 5.0)], 1e-6);
    // Without a number of cycles the sine goes on.
    compare(&run_in(&netlist("0 "), Dialect::Pspice).1, &[("v(a)", 5.0)], 1e-6);
}

/// The first error of a drawing with this element, with its help.
fn mistake(element: &str) -> (String, String) {
    let netlist = format!(".title KiCad schematic\nV1 a 0 1\n{element}\n.op\n.end\n");
    let (session, diagnostics) = load(&netlist, Dialect::Ngspice);
    assert!(session.is_none(), "{element}");
    (diagnostics[0].message.clone(), diagnostics[0].help.clone().unwrap_or_default())
}

#[test]
fn mistakes_of_a_drawing_say_what_to_change_there() {
    for (element, message, help) in [
        ("U1 __U1", "the symbol `u1` has no model", "Exclude from simulation"),
        ("R1 a 0 4k7", "`4k7` is neither", "write `4.7k`"),
        ("C1 a 0 4u7", "`4u7` is neither", "write `4.7u`"),
        ("R1 a 0 2M2", "`2m2` is neither", "`2.2meg` for millions"),
        ("R1 a 0 DNP", "`dnp` is not a number", "leave this part out"),
        ("R1 a 0 R", "`r` is not a number", "needs a number as its value"),
        ("C1 a 0 10uF 25V", "this argument is not expected", "fields of their own"),
        ("C1 a 0 0.47 uF", "this argument is not expected", "without spaces"),
        (
            "Q1 a a 0 BC547",
            "the model `bc547` is not defined",
            "the simulation model of the symbol",
        ),
        (
            "Q1 a a 0 Q1.BC547",
            "the model `q1.bc547` is not defined",
            "KiCad writes this name when it cannot read the library of `q1`",
        ),
        ("/a /b 0", "there is no element type `/`", "such as `V__S1`"),
        ("XU1 a 0 LM358", "the subcircuit `lm358` is not defined", "a code block in Xschem"),
        ("2N1 a 0 D", "there is no element type `2`", "the reference of the part"),
        (
            "R1 /a{slash}b 0 1k",
            "an expression cannot be part of a name",
            "another name with a label",
        ),
        ("R1 \"/a b\" 0 1k", "expected the name of a node", "names of nodes have no spaces"),
    ] {
        let found = mistake(element);
        assert!(found.0.contains(message) && found.1.contains(help), "{element}: {found:?}");
    }
}

#[test]
fn currents_that_a_model_lacks_give_one_warning() {
    let netlist = "* drawing\n.option savecurrents\nV1 a 0 1\nM1 a a 0 0 mm w=2u l=1u\n\
                   M2 a a 0 0 mm w=2u l=1u\n.model mm nmos level=8\n.op\n.end\n";
    let (session, diagnostics) = load(netlist, Dialect::Ngspice);
    let [warning] = &diagnostics[..] else { panic!("{diagnostics:#?}") };
    assert!(warning.message.contains("6 currents are left out"), "{}", warning.message);
    let table = simulate(&mut session.unwrap());
    let sum = last(&table, "@m1[id]") + last(&table, "@m2[id]");
    assert!((sum + last(&table, "i(v1)")).abs() < 1e-9);
}

#[test]
fn a_number_can_follow_a_quote_at_once() {
    let netlist = "* drawing\n.param high=2\nV1 a 0 pwl 0 0 1n 'high'500n 'high' 501n 0\n\
                   R1 a 0 'high'm=2\n.tran 1n 400n\n.end\n";
    let (_, table) = run_in(netlist, Dialect::Ngspice);
    compare(&table, &[("v(a)", 2.0), ("i(v1)", -2.0)], 1e-9);
}

#[test]
fn a_parameter_that_a_part_of_a_kit_lacks_gives_a_warning() {
    let netlist = "* drawing\n.subckt res a b w=1\nR1 a b 1k\n.ends\nXR1 a 0 res w=2 mult=1\n\
                   V1 a 0 1\n.op\n.end\n";
    let (session, diagnostics) = load(netlist, Dialect::NgspiceHs);
    assert!(session.is_some());
    assert_eq!(diagnostics[0].message, "`res` has no parameter `mult`, so this has no effect");
    assert!(load(netlist, Dialect::Hspice).0.is_none());
}

#[test]
fn a_transistor_of_the_pspice_library_runs_without_the_leakage_of_its_gate() {
    let netlist = "* drawing\nV1 d 0 5\nJ1 d 0 0 jx\n\
                   .model jx njf(vto=-2 beta=1m isr=1p nr=2 alpha=1u vk=100 m=0.33)\n.op\n.end\n";
    let (session, diagnostics) = load(netlist, Dialect::Ngspice);
    assert_eq!(diagnostics.len(), 5, "{diagnostics:#?}");
    assert!(diagnostics[0].message.contains("the recombination and the impact ionization"));
    compare(&simulate(&mut session.unwrap()), &[("i(v1)", -4e-3)], 1e-6);
}

#[test]
fn a_resistor_of_a_kit_runs_without_its_dependence_on_the_voltage() {
    let netlist = "* drawing\nV1 a 0 1\nR1 a 0 body w=1u l=10u\n\
                   .model body r sw_et=0 isnoisy=0 rsh=100 p2=-0.1 q2=10 p3=0 q3=0\n.op\n.end\n";
    let (session, diagnostics) = load(netlist, Dialect::NgspiceHs);
    assert_eq!(diagnostics.len(), 6, "{diagnostics:#?}");
    assert!(diagnostics[2].message.contains("does not depend on the voltage"));
    compare(&simulate(&mut session.unwrap()), &[("i(v1)", -1e-3)], 1e-9);
}
