//! `.option scale` and expressions without braces, as the libraries of
//! foundries use them. The expected values are those of ngspice 47.

use super::*;

/// The parameters of an element with a scale of 0.1.
fn scaled(netlist: &str) -> String {
    let compiled = clean(&format!("{netlist}\n.option scale=0.1"));
    show(&compiled.elaborator.drafts[0].spec.params)
}

#[test]
fn sizes_of_transistors_and_passives_are_scaled() {
    let near = |shown: String, expected: &[(&str, f64)]| {
        for (name, value) in expected {
            let found = shown.split(' ').find_map(|part| part.strip_prefix(&format!("{name}=")));
            let found: f64 = found.unwrap_or_else(|| panic!("{name} in {shown}")).parse().unwrap();
            assert!((found - value).abs() < 1e-9 * value, "{name}: {found} is not {value}");
        }
    };
    let transistor = "M1 a b 0 0 n l=2 w=3 pd=4 ps=5 ad=6 as=7 nrd=8 m=2\n.model n nmos level=1";
    let expected = [
        ("l", 0.2),
        ("w", 0.3),
        ("pd", 0.4),
        ("ps", 0.5),
        ("ad", 0.06),
        ("as", 0.07),
        ("nrd", 8.0),
    ];
    near(scaled(transistor), &expected);
    let stress = "M1 a b 0 0 n l=2 w=3 sa=4 sb=5 sd=6 sc=7\n.model n nmos level=54";
    near(scaled(stress), &[("sa", 0.4), ("sb", 0.5), ("sd", 0.6), ("sc", 0.7)]);
    near(scaled("R1 a 0 r l=2 w=3\n.model r r rsh=1"), &[("l", 0.2), ("w", 0.3)]);
    near(scaled("C1 a 0 c l=2 w=3\n.model c c cj=1"), &[("l", 0.2), ("w", 0.3)]);
    near(scaled("D1 a 0 d area=2 pj=3\n.model d d"), &[("area", 2.0), ("pj", 3.0)]);
    near(scaled("Q1 a b 0 q area=2\n.model q npn"), &[("area", 2.0)]);
}

#[test]
fn the_last_scale_holds_for_the_whole_circuit() {
    let width = |options: &str| {
        let netlist = format!("X1 a s\n.subckt s d\nM1 d d 0 0 n w=2 l=1\n.ends\n{options}");
        let compiled = compile(&format!("{netlist}\n.model n nmos level=1"));
        compiled.spec("x1.m1").params.number("w")
    };
    assert_eq!(width(""), Some(2.0));
    assert_eq!(width(".option scale=0.5"), Some(1.0));
    assert_eq!(width(".option scale=0.5\n.option scale=0.25"), Some(0.5));
}

#[test]
fn the_scaled_size_chooses_the_bin() {
    let netlist = "M1 d g 0 0 n w=5 l=3\n.option scale=1u\n\
                   .model n.1 nmos level=54 lmin=1u lmax=2u wmin=1u wmax=10u\n\
                   .model n.2 nmos level=54 lmin=2u lmax=4u wmin=1u wmax=10u";
    assert_eq!(clean(netlist).spec("m1").model.as_ref().unwrap().name, "n.2");
}

#[test]
fn every_instance_of_a_subcircuit_finds_its_own_bin() {
    // The limits are numbers in the first pair, and depend on the instance in the second.
    for edge in ["2u", "{edge}"] {
        let netlist = format!(
            "X1 a s l=1.5u\nX2 a s l=3u\nX3 a s l=3u edge=3.5u\n.subckt s d l=1u edge=2u\n\
             M1 d d 0 0 n w=5u l={{l}}\n\
             .model n.1 nmos level=54 lmin=1u lmax={edge} wmin=1u wmax=10u\n\
             .model n.2 nmos level=54 lmin={edge} lmax=4u wmin=1u wmax=10u\n.ends"
        );
        let compiled = clean(&netlist);
        let bins = [1, 2, 3].map(|at| {
            let name = &compiled.spec(&format!("x{at}.m1")).model.as_ref().unwrap().name;
            name.rsplit('.').next().unwrap().to_owned()
        });
        let last = if edge == "2u" { "2" } else { "1" };
        assert_eq!(bins, ["1", "2", last], "{edge}");
    }
}

#[test]
fn expressions_after_an_equals_sign_need_no_braces() {
    for (value, expected) in [
        ("sqrt(4)", 2.0),
        ("max(1,3)*2", 6.0),
        ("a*(b+1)", 8.0),
        ("(b+1)*a", 8.0),
        ("a*((b+1)/2)*(b-1)", 8.0),
        ("((b+1)*a)", 8.0),
        ("((b))", 3.0),
        ("(a>b)?1:5", 5.0),
        ("{\"a*b\"}", 6.0),
    ] {
        let netlist = format!(".param a=2 b=3\nR1 x 0 r={value} tc1=0");
        assert_eq!(clean(&netlist).ohms("r1"), expected, "{value}");
    }
}

/// Magic writes one into its netlists, and the models of a foundry can have another.
#[test]
fn a_second_scale_with_another_value_is_reported() {
    let netlist = "R1 a 0 1\nV1 a 0 1\n.option scale=1u\n.option scale=";
    assert!(compile(&format!("{netlist}1e-6")).diagnostics.is_empty());
    assert_eq!(problems(&format!("{netlist}10000u")), [("W0604", "10000u".to_owned())]);
}
