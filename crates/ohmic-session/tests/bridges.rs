//! Bridges between digital and analog nodes, as `pre_set` in a script chooses them.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, Severity};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::{Loaded, Session};

fn load(circuit: &str, script: &str) -> (Option<Session>, Loaded) {
    let text = format!("bridges\n{circuit}\n.control\n{script}\n.endc\n.end\n");
    Session::parse("test.cir".into(), text, &[])
}

fn table(circuit: &str, script: &str) -> Table {
    let (session, loaded) = load(circuit, script);
    let mut session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let analysis = session.analyses()[0].clone();
    session.run(&analysis, &mut run).unwrap();
    sink.into_tables().remove(0)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let place = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[place.unwrap_or_else(|| panic!("no {name}"))]
}

/// The error of a netlist.
fn error(circuit: &str, script: &str) -> String {
    let (session, loaded) = load(circuit, script);
    assert!(session.is_none());
    let mut errors = loaded.diagnostics.into_iter().filter(|it| it.severity == Severity::Error);
    errors.next().unwrap().message
}

const GATE: &str = "v1 a 0 0
a1 a b inv
.model inv d_inverter
r1 b 0 1k
.param vcc=2 vdd=5
.op";

fn output(script: &str) -> f64 {
    column(&table(GATE, script), "v(b)")[0]
}

#[test]
fn scripts_choose_the_bridges() {
    assert_eq!(output(""), 2.0);
    assert_eq!(output("pre_set auto_bridge_parm_d = vdd"), 5.0);
    let bridge = "pre_set auto_bridge_d_out = ( \".model m dac_bridge(out_high='%g+1')\"
+ \"a%d [ %s ] [ %s ] m\" 1 )";
    assert_eq!(output(bridge), 3.0);
    assert_eq!(output(&format!("{bridge}\npre_set auto_bridge_parm_d = vdd")), 6.0);
    // Only the direction that it names, and only before the netlist.
    assert_eq!(output(&bridge.replace("_out", "_inout")), 2.0);
    assert_eq!(output(&bridge.replace("pre_set", "set")), 2.0);
    let message = error(GATE, "pre_set auto_bridge = 0");
    assert!(message.contains("digital here but analog elsewhere"), "{message}");
    let message = error(GATE, "pre_set auto_bridge_d_out = ( \"a\" )");
    assert!(message.contains("two texts"), "{message}");
}

/// The model of the element or a parameter of the subcircuit names the family.
#[test]
fn families_have_their_own_bridges() {
    let folder = std::env::temp_dir().join(format!("ohmic-bridges-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let part = ".subckt bridge_slow_d_out in out vcc=1\na1 [in] [mid] m\nr1 mid out 1k
.model m dac_bridge(out_high={2*vcc})\n.ends\n";
    std::fs::write(folder.join("bridge_slow_d_out.subcir"), part).unwrap();
    let circuit = "v1 a 0 0\na1 a b inv\n.model inv d_inverter family=\"fast\"\nr1 b 0 1k
x1 a c gate\nx2 a d gate family=\"slow\"\n.subckt gate p q family=\"fast\"\na1 p q plain\n.ends
.model plain d_inverter\nr2 c 0 1k\nr3 d 0 1k\n.param vcc=4\n.op";
    let script = "pre_set auto_bridge_fast_d_out = ( \".model m dac_bridge(out_high=9)\" \
                  \"a%d [ %s ] [ %s ] m\" )";
    let text = format!("bridges\n{circuit}\n.control\n{script}\n.endc\n.end\n");
    let (session, loaded) = Session::parse(folder.join("test.cir"), text, &[]);
    let mut session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let analysis = session.analyses()[0].clone();
    session.run(&analysis, &mut run).unwrap();
    let table = sink.into_tables().remove(0);
    assert_eq!(column(&table, "v(b)"), [9.0]);
    assert_eq!(column(&table, "v(c)"), [9.0]);
    assert!((column(&table, "v(d)")[0] - 4.0).abs() < 1e-6);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// ngspice 47 gives 6.6 V and 9.9 V for a 1 in the same circuit.
#[test]
fn sources_read_digital_nodes() {
    let circuit = "v1 a 0 pulse(0 5 1u 1n 1n 2u 4u)\na1 a d inv\na2 d nd inv\na3 nd ne inv
.model inv d_inverter\nb1 out 0 v=2*v(nd)\ne1 o2 0 nd 0 3\nr1 out o2 1k\ng1 0 o3 d a 1m\nr3 o3 0 1k
.tran 0.1u 2u";
    let table = table(circuit, "");
    let last = |name| *column(&table, name).last().unwrap();
    assert!((last("v(out)") - 6.6).abs() < 1e-6);
    assert!((last("v(o2)") - 9.9).abs() < 1e-6);
    assert!((last("v(o3)") + 5.0).abs() < 1e-6);
}

/// Pulses of 1 us through gates with a delay of 2 us: with 0, 1, 2 and 3, ngspice 47 passes them on
/// where this test does.
#[test]
fn delays_follow_digital_delay_type() {
    let circuit = "v1 a 0 pulse(0 5 1u 1n 1n 1u 4u)
a1 a b0 plain\na2 a b1 passes\na3 a b2 swallows\nr0 b0 0 1k\nr1 b1 0 1k\nr2 b2 0 1k
.model plain d_inverter(rise_delay=2u fall_delay=2u)
.model passes d_inverter(rise_delay=2u fall_delay=2u inertial_delay=false)
.model swallows d_inverter(rise_delay=2u fall_delay=2u inertial_delay=true)
.tran 0.1u 4.5u";
    for (kind, expected) in [
        (0, [true, true, false]),
        (1, [false, true, false]),
        (2, [true, true, true]),
        (3, [false, false, false]),
    ] {
        let table = table(circuit, &format!("pre_set digital_delay_type = {kind}"));
        let passes = ["v(b0)", "v(b1)", "v(b2)"].map(|name| {
            let late = column(&table, "time").iter().position(|time| *time > 2.5e-6).unwrap();
            column(&table, name)[late..].iter().any(|value| *value < 0.1)
        });
        assert_eq!(passes, expected, "{kind}");
    }
}
