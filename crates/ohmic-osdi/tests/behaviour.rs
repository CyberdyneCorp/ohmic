//! Parameters, nodes, messages and errors.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{column, deck, distance, example, load, run, simulate};
use ohmic_device::EvalContext;
use ohmic_osdi::take_messages;
use ohmic_session::{DeviceSetting, Session};

/// The errors for a netlist body.
fn refusal(body: &str) -> String {
    match load(&deck(3, body)) {
        Ok(session) => simulate(&session).map(|_| ()).unwrap_err(),
        Err(messages) => messages,
    }
}

/// Loads a netlist without the test models, which must fail.
fn refused(statement: &str) -> String {
    load(&format!("t\n{statement}\n.op\n.end\n")).map(|_| ()).unwrap_err()
}

/// The voltage of `a` in the only operating point.
fn output(session: &Session) -> f64 {
    column(&simulate(session).unwrap()[0], "v(a)")[0]
}

const DIVIDER: &str = "V1 in 0 2\nR1 in a 1k\n.op\n";

#[test]
fn files_that_are_no_models_are_refused() {
    let missing = refused(".osdi nowhere.osdi");
    assert!(missing.contains("cannot load `nowhere.osdi`"), "{missing}");
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let text = refused(&format!(".osdi \"{source}\""));
    assert!(text.contains("not a library for this system"), "{text}");
    let path = example("osdi_unsupported");
    let version = refused(&format!(".pre_osdi \"{}\"", path.display()));
    assert!(version.contains("uses version 0.9 of OSDI"), "{version}");
}

#[test]
fn wrong_elements_name_the_element_and_the_reason() {
    for (body, reason) in [
        (".model m va_resistor\nN1 a 0 m x=1", "n1: `va_Resistor` has no parameter `x`"),
        (".model m va_resistor x=1\nN1 a 0 m", "model `m`: `va_Resistor` has no parameter `x`"),
        (".model m va_resistor\nN1 a 0 m tc1=1", "`tc1` belongs in the `.model` statement"),
        (".model m va_resistor\nN1 a 0 m i=1", "`i` is a result and cannot be set"),
        (".model m va_resistor\nN1 a 0 m m=0", "n1: `m` must be greater than zero"),
        (".model m va_resistor r=-1\nN1 a 0 m", "n1: `R` is outside its range"),
        (".model m va_resistor talk=1.5\nN1 a 0 m", "it must be a whole number"),
        (".model m va_resistor label=5\nN1 a 0 m", "`label` needs a text in double quotes"),
        (".model m va_resistor\nN1 a 0 0 m", "has 2 terminals, but 3 nodes are given"),
        (".model m va_transistor\nN1 a 0 m", "va_transistor"),
    ] {
        let message = refusal(&format!("{body}\n{DIVIDER}"));
        assert!(message.contains(reason), "{body}: {message}");
    }
}

#[test]
fn nodes_exist_as_the_parameters_ask() {
    let names = |body: &str| {
        let table = run(&deck(4, &format!("{body}\n{DIVIDER}"))).remove(0);
        table.info.variables.into_iter().map(|variable| variable.name).collect::<Vec<_>>()
    };
    let bare = names(".model d va_diode\nN1 a 0 d");
    assert!(!bare.iter().any(|name| name.contains("n1")), "{bare:?}");
    let resistive = names(".model d va_diode rs=1\nN1 a 0 d");
    assert!(resistive.contains(&"v(n1#ai)".to_owned()), "{resistive:?}");
    let flow = names(".model l va_inductor\nN1 a 0 l");
    assert!(flow.iter().any(|name| name == "i(n1#flow(br))"), "{flow:?}");
}

#[test]
fn an_unconnected_terminal_floats() {
    // All the current through the resistor has to leave through `n`.
    let session = load(&deck(3, &format!(".model m va_resistor\nN1 a m\n{DIVIDER}"))).unwrap();
    assert!((output(&session) - 2.0).abs() < 1e-6, "{}", output(&session));
}

#[test]
fn parameters_reach_the_model() {
    // 1 kOhm in series with a parallel combination.
    let voltage = |body: &str| output(&load(&deck(3, &format!("{body}\n{DIVIDER}"))).unwrap());
    let close = |body: &str, ohms: f64| {
        let expected = 2.0 * ohms / (1e3 + ohms);
        assert!((voltage(body) - expected).abs() < 1e-8, "{body}: {}", voltage(body));
    };
    close(".model m va_resistor\nN1 a 0 m", 1e3);
    // An instance parameter in the model is the default of its elements.
    close(".model m va_resistor r=3k label=\"x\"\nN1 a 0 m", 3e3);
    close(".model m va_resistor r=3k\nN1 a 0 m r=2k", 2e3);
    close(".model m va_resistor r=3k\nN1 a 0 m m=3", 1e3);
    close(".model m va_resistor tc1=1e-2\nN1 a 0 m temp=127", 2e3);
    close(".model m va_resistor tc1=1e-2\nN1 a 0 m dtemp=100", 2e3);
    close(".model m va_resistor tc1=1e-2\n.temp 77\nN1 a 0 m", 1.5e3);
    close(".subckt s x\nN1 x 0 m r=6k\n.ends\n.model m va_resistor\nX1 a s m=2", 3e3);
    let copies = |model: &str, element: &str| {
        format!(".subckt s x\nN1 x 0 m {element}\n.ends\n.model m {model}\nX1 a s m=2")
    };
    close(&copies("va_resistor r=6k", "m=3"), 1e3);
    // The multiplier of the card counts too, unless the element has its own.
    close(&copies("va_resistor r=6k m=3", ""), 1e3);
    close(&copies("va_resistor r=6k m=3", "m=1"), 3e3);
    // This `m` is no multiplier, and `r` is not the result `R`.
    close(".model m va_awkward\nN1 a 0 m m=3 r=2k", 6e3);
    close(&copies("va_awkward", "m=3 r=2k"), 3e3);
    close(&copies("va_awkward r=2k", ""), 1e3);
}

/// The last digit of the current through the models is worth more than the 1 pA
/// that decides the voltage of `a`.
#[test]
fn large_currents_do_not_hide_a_leakage() {
    let session = load(&deck(
        3,
        ".model m va_resistor\nN1 a c m r=1.3u\nN2 c d m r=3.1u\nN3 d b m r=7.7u\nV1 a b 1\n\
         I1 0 a 1p\nR1 a 0 1t\nC1 a 0 1p\n.tran 0.1 20 uic\n",
    ));
    // The time constant is 1 s.
    let table = simulate(&session.unwrap()).unwrap().remove(0);
    let voltage = *column(&table, "v(a)").last().unwrap();
    assert!((voltage - 1.0).abs() < 1e-3, "{voltage}");
}

#[test]
fn a_parameter_can_change_later_but_not_the_nodes() {
    let body = ".model m va_resistor\n.model d va_diode is=1e-40\nN1 a 0 m\nN2 a 0 d";
    let mut session = load(&deck(3, &format!("{body}\n{DIVIDER}"))).unwrap();
    let mut set = |instance: &str, name: &str, value: f64| {
        let setting = DeviceSetting { instance: instance.into(), parameter: name.into(), value };
        session.alter(&setting).map_err(|error| error.to_string())
    };
    set("n1", "r", 3e3).unwrap();
    assert!(set("n1", "r", -1.0).unwrap_err().contains("outside its range"));
    assert!(set("n2", "rs", 1.0).unwrap_err().contains("which internal nodes exist"));
    // The rejected values left no trace.
    assert!((output(&session) - 1.5).abs() < 1e-8, "{}", output(&session));
}

#[test]
fn a_temperature_sweep_sets_up_again() {
    let body = ".model m va_resistor tc1=1e-2\nN1 a 0 m\nV1 in 0 2\nR1 in a 1k\n.dc temp 27 127 50";
    let table = run(&deck(4, body)).remove(0);
    let expected = [1e3, 1.5e3, 2e3].map(|ohms| 2.0 * ohms / (1e3 + ohms));
    assert!(distance(column(&table, "v(a)"), &expected) < 1e-8);
}

#[test]
fn results_of_the_model_can_be_read() {
    let body = ".model d va_diode is=1e-14 rs=0\nN1 a 0 d\n.op";
    let session = load(&deck(3, body)).unwrap();
    let circuit = &session.deck().circuit;
    let states = vec![0.0; circuit.topology.states];
    let x = [0.0, 0.6];
    let cx = EvalContext {
        x: &x,
        state: &states,
        accepted: None,
        drives: &[],
        time: 0.0,
        transient: false,
        first_iteration: false,
        from_initial_conditions: false,
        at_rest: false,
        small_signal: false,
        gmin: 0.0,
        source_scale: 1.0,
    };
    let query = |name: &str| circuit.batches.iter().find_map(|b| b.query("n1", name, &cx));
    let scale = 1.380_649e-23 * 300.15 / 1.602_176_634e-19;
    let current = 1e-14 * ((0.6_f64 / scale).exp() - 1.0);
    assert!((query("id").unwrap() / current - 1.0).abs() < 1e-12);
    assert!((query("gd").unwrap() / ((current + 1e-14) / scale) - 1.0).abs() < 1e-12);
    assert_eq!(query("vd"), Some(0.6));
    assert_eq!((query("$mfactor"), query("temp")), (Some(1.0), Some(27.0)));
    assert_eq!(query("nothing"), None);
}

#[test]
fn points_of_a_sweep_run_independently() {
    let body = ".param is=1e-14\n.model d va_diode is={is} rs=1\nN1 a 0 d\nV1 in 0 2\nR1 in a 1k\n\
                .op\n.step dec param is 1e-16 1e-12 10";
    let built_in = body.replace("va_diode", "d").replace("N1", "D1");
    let compiled = run(&deck(3, body));
    let expected = run(&format!("t\n{built_in}\n.end\n"));
    assert_eq!(compiled.len(), 41);
    for (compiled, expected) in compiled.iter().zip(&expected) {
        assert!(distance(column(compiled, "v(a)"), column(expected, "v(a)")) < 1e-9);
    }
}

/// The only test here that takes messages, since they belong to the process.
#[test]
fn texts_and_requests_of_a_model_are_reported() {
    let body = ".model a va_resistor talk=1\n.model b va_resistor talk=3\nN91 a 0 a\nN92 a 0 b";
    run(&deck(3, &format!("{body}\n{DIVIDER}")));
    let failure = refusal(&format!(".model c va_resistor talk=2\nN93 a 0 c\n{DIVIDER}"));
    assert!(failure.contains("not finite"), "{failure}");
    let messages = take_messages();
    let find = |text: &str| messages.iter().filter(|message| message.text == text).count();
    assert_eq!(find("n91: hello"), 1, "{messages:?}");
    assert_eq!(find("n93: fatal: too hot"), 1, "{messages:?}");
    assert_eq!(find("n93: the model gave up with `$fatal`"), 1, "{messages:?}");
    assert_eq!(find("n92: `$finish` has no effect"), 1, "{messages:?}");
}
