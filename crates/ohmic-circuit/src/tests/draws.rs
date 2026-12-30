//! Random functions, and functions whose arguments name nodes.

use ohmic_device::ElementKind;

use super::*;

/// The value of a DC source, by element name.
fn sources(text: &str, changes: &Changes) -> HashMap<String, f64> {
    let netlist = format!("title\nR0 keep 0 1\n{text}\n");
    let loaded = load_changed("/nowhere/t.cir".into(), netlist, &[], changes);
    let deck = loaded.deck.unwrap_or_else(|| panic!("{:#?}", loaded.diagnostics));
    let circuit = deck.circuit;
    let zeros = |len| vec![0.0; len];
    let (x, state, drives) = (
        zeros(circuit.topology.unknowns.len()),
        zeros(circuit.topology.states),
        zeros(circuit.topology.drives),
    );
    let cx = ohmic_device::EvalContext {
        x: &x,
        state: &state,
        accepted: None,
        drives: &drives,
        time: 0.0,
        slow_time: None,
        transient: false,
        first_iteration: false,
        from_initial_conditions: false,
        at_rest: false,
        small_signal: false,
        gmin: 0.0,
        source_scale: 1.0,
    };
    let names = deck.models.keys().cloned().chain((1..9).map(|n| format!("v{n}")));
    let names = names.chain((1..3).flat_map(|x| (1..3).map(move |n| format!("x{x}.v{n}"))));
    names
        .filter_map(|name| {
            let mut batches = circuit.batches.iter();
            Some((name.clone(), batches.find_map(|batch| batch.query(&name, "dc", &cx))?))
        })
        .collect()
}

const TOLERANCES: &str = ".param x=agauss(0,1,1) twice={2*x} nominal=7\n.param w=aunif(nominal,1)\n\
    V1 a 0 {x}\nV2 b 0 {x}\nV3 c 0 {twice}\nV4 d 0 {twice}\nV5 e 0 {w}\nV6 f 0 {x-x}\n\
    X1 s\nX2 s\n.subckt s\nV1 a 0 {x}\nV2 b 0 {agauss(0,1,1)}\n.ends";

#[test]
fn every_use_of_a_random_parameter_has_its_own_value() {
    let values = sources(TOLERANCES, &Changes::default());
    let v = |name: &str| values[name];
    assert_ne!(v("v1"), v("v2"));
    assert_ne!(v("v6"), 0.0);
    // Only the parameter that calls the function is drawn again, as in ngspice.
    assert_eq!(v("v3"), v("v4"));
    assert!((v("v5") - 7.0).abs() <= 1.0, "{}", v("v5"));
    assert_ne!(v("x1.v1"), v("x2.v1"));
    assert_ne!(v("x1.v2"), v("x2.v2"));
}

#[test]
fn the_seed_decides_the_values() {
    let first = sources(TOLERANCES, &Changes::default());
    assert_eq!(first, sources(TOLERANCES, &Changes::default()));
    let given = |seed, random_run| Changes { seed: Some(seed), random_run, ..Changes::default() };
    assert_eq!(first, sources(TOLERANCES, &given(1, 0)));
    assert_ne!(first, sources(TOLERANCES, &given(2, 0)));
    assert_ne!(first, sources(TOLERANCES, &given(1, 1)));
    // Another analysis or more elements change nothing.
    let extended = format!("{TOLERANCES}\n.tran {{abs(x)+1}} 1k\nR9 a b {{agauss(1k,1,1)}}");
    assert_eq!(first, sources(&extended, &Changes::default()));
    // The option of the netlist holds in every run.
    let fixed = format!("{TOLERANCES}\n.options seed=2");
    assert_eq!(sources(&fixed, &given(5, 3)), sources(TOLERANCES, &given(2, 0)));
}

#[test]
fn samples_differ_even_with_a_fixed_seed() {
    let sample = |seed, number| Changes {
        sample: Some(crate::Sample { seed, number }),
        ..Changes::default()
    };
    let fixed = format!("{TOLERANCES}\n.options seed=2");
    assert_ne!(sources(&fixed, &sample(None, 1)), sources(&fixed, &sample(None, 2)));
    assert_eq!(sources(&fixed, &sample(None, 3)), sources(TOLERANCES, &sample(Some(2), 3)));
    assert_eq!(sources(&fixed, &sample(Some(5), 3)), sources(TOLERANCES, &sample(Some(5), 3)));
    // They are the runs of a script with this seed.
    let run = Changes { seed: Some(5), random_run: 3, ..Changes::default() };
    assert_eq!(sources(TOLERANCES, &run), sources(TOLERANCES, &sample(Some(5), 3)));
}

#[test]
fn a_given_value_is_not_random() {
    let compiled = compile_with(".param x=agauss(0,1,1)\nR1 a 0 {x}\nR2 a 0 {x}", &[("x", 5.0)]);
    assert_eq!(compiled.parameters["x"], 5.0);
}

#[test]
fn random_functions_need_no_braces_after_an_equals_sign() {
    clean("R1 a 0 r=agauss(1k, (2+3)*10, 3) tc1=0\n.model n nmos(vto=AGAUSS(0.7,0.1,3) kp=1u)");
    let ends = clean("R1 a 0 r=limit(1k, 100)\n.model n nmos(vto=limit(0.7,0.1) kp=limit(5,1,2))");
    let resistor = &ends.elaborator.drafts[0].spec;
    let ElementKind::Resistor { value: Some(value) } = resistor.kind else { panic!() };
    assert!(value == 900.0 || value == 1100.0, "{value}");
}

#[test]
fn random_mistakes_are_reported() {
    assert_eq!(problems(".options seed=random\nR1 a 0 1")[0].0, "E0605");
    assert_eq!(problems("R1 a 0 {agauss(1, 1, -1)}")[0].0, "E0205");
    // Every parameter uses the one before twice.
    let mut text = ".param p0=aunif(1,0.1)\n".to_owned();
    for at in 1..40 {
        let before = at - 1;
        text += &format!(".param p{at}={{(p{before}+p{before})/2+aunif(0,0)}}\n");
    }
    let found = problems(&format!("{text}R1 a 0 {{p39}}"));
    assert_eq!(found[0].0, "E0207", "{found:?}");
}

#[test]
fn the_argument_of_a_function_can_be_a_node() {
    let nodes = |body: &str| {
        let compiled = clean(&format!(
            "V1 out 0 1\nV2 7 0 1\nV3 p 0 1\n.func f(n) {{v(n)}}\n.func g(m) {{2*f(m)}}\n\
             .func h(p) {{v(p)+p}}\n.func c(x) {{i(x)}}\n{body}"
        ));
        let spec = &compiled.elaborator.drafts.last().unwrap().spec;
        format!("{:?}", spec.kind)
    };
    assert_ne!(nodes("B1 q 0 v={f(out)}"), nodes("B1 q 0 v={f(7)}"));
    let reads = |a: &str, b: &str| assert_eq!(nodes(a), nodes(b), "{a}");
    reads("B1 q 0 v={g(out)}", "B1 q 0 v={2*v(out)}");
    reads("B1 q 0 v={f(7)}", "B1 q 0 v={v(7)}");
    // As in ngspice, a value leaves the node `p` as it is.
    reads("B1 q 0 v={h(17)}", "B1 q 0 v={v(p)+17}");
    reads("B1 q 0 i={c(v2)}", "B1 q 0 i={i(v2)}");
    assert_eq!(problems("V1 a 0 1\n.func f(n) {v(n)}\nB1 q 0 v={f(b)}")[0].0, "E0615");
}

/// ngspice ignores the 5 and draws from the default instead.
#[test]
fn an_instance_replaces_a_random_default() {
    let values = sources(
        ".param p=agauss(0,1,1)\nX1 s r=5\nX2 s r={p}\n.subckt s r=agauss(0,1,1)\n\
         V1 a 0 {r}\nV2 b 0 {r}\n.ends",
        &Changes::default(),
    );
    assert_eq!((values["x1.v1"], values["x1.v2"]), (5.0, 5.0));
    // One value for the instance, not one for every use.
    assert_eq!(values["x2.v1"], values["x2.v2"]);
}
