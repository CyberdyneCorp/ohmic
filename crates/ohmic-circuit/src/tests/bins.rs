//! Which card an `M` element gets. The expected bins are those of ngspice 47.

use super::*;

/// Two bins that touch at l=2u, for the given level.
fn bins(level: u32) -> String {
    format!(
        ".model n.1 nmos level={level} lmin=1u lmax=2u wmin=1u wmax=10u vth0=0.1\n\
         .model n.2 nmos level={level} lmin=2u lmax=4u wmin=1u wmax=10u vth0=0.2\n"
    )
}

/// The card that `m1` gets, or the code of the only problem.
fn chosen(netlist: &str) -> String {
    let compiled = compile(netlist);
    match compiled.diagnostics.as_slice() {
        [] => compiled.spec("m1").model.as_ref().unwrap().name.clone(),
        [only] => only.code.to_owned(),
        several => panic!("{netlist}\n{several:#?}"),
    }
}

#[test]
fn the_size_chooses_the_bin() {
    for level in [8, 49, 14, 54, 68, 73] {
        for (size, expected) in [
            ("w=5u l=1.5u", "n.1"),
            ("w=5u l=1u", "n.1"),
            ("w=1u l=1.5u", "n.1"),
            ("w=10u l=1.5u", "n.1"),
            // The edge belongs to both; the last one written is taken.
            ("w=5u l=2u", "n.2"),
            ("w=5u l=4u", "n.2"),
            // An edge reaches a nanometre further.
            ("w=5u l=0.9991u", "n.1"),
            ("w=5u l=1.9999u", "n.2"),
            ("w=5u l=4.0009u", "n.2"),
            ("w=5u l=0.9989u", "E0618"),
            ("w=5u l=4.0011u", "E0618"),
            ("w=10.0011u l=1.5u", "E0618"),
            ("w=20u l=1.5u m=4", "E0618"),
            ("l=1.5u", "E0602"),
            ("w=5u", "E0602"),
        ] {
            let netlist = format!("M1 d g 0 0 n {size}\n{}", bins(level));
            assert_eq!(chosen(&netlist), expected, "{level} {size}");
        }
    }
}

#[test]
fn fingers_count_when_asked_to() {
    let netlist =
        |size: &str, option: &str| format!("M1 d g 0 0 n l=1.5u {size}\n{option}\n{}", bins(54));
    for (size, option, expected) in [
        ("w=20u nf=4", "", "E0618"),
        ("w=2u nf=4", "", "n.1"),
        ("w=20u nf=4", ".option wnflag=1", "n.1"),
        ("w=2u nf=4", ".option wnflag=1", "E0618"),
        ("w=20u nf=4 wnflag=1", "", "n.1"),
        ("w=20u nf=4 wnflag=0", ".option wnflag=1", "E0618"),
        ("w=5u", ".option wnflag=1", "n.1"),
    ] {
        assert_eq!(chosen(&netlist(size, option)), expected, "{size} {option}");
    }
}

/// The option is set by default in HSPICE.
#[test]
fn fingers_count_in_the_hspice_dialect() {
    for (option, expected) in [("dialect=hspice", "n.1"), ("dialect=hspice wnflag=0", "E0618")] {
        let netlist = format!("M1 d g 0 0 n l=1.5u w=20u nf=4\n.options {option}\n{}", bins(54));
        assert_eq!(chosen(&netlist), expected, "{option}");
    }
}

#[test]
fn a_plain_name_and_the_nearest_circuit_go_first() {
    let plain = ".model n nmos level=54 vth0=0.3\n";
    let both = bins(54) + plain;
    assert_eq!(chosen(&format!("M1 d g 0 0 n w=5u l=1.5u\n{both}")), "n");
    assert_eq!(chosen(&format!("M1 d g 0 0 n w=5u l=9u\n{both}")), "n");
    assert_eq!(chosen(&format!("M1 d g 0 0 n.2 w=5u l=9u\n{both}")), "n.2");
    let nested = |inner: &str, outer: &str| {
        let netlist =
            format!("X1 d g s\n.subckt s d g\nM1 d g 0 0 n w=5u l=1.5u\n{inner}.ends\n{outer}");
        let compiled = clean(&netlist);
        compiled.spec("x1.m1").model.as_ref().unwrap().name.clone()
    };
    assert_eq!(nested(&bins(54), ""), "x1.n.1");
    assert_eq!(nested("", &bins(54)), "n.1");
    assert_eq!(nested(&bins(54), plain), "x1.n.1");
    assert_eq!(nested(plain, &bins(54)), "x1.n");
}

#[test]
fn parameters_of_a_subcircuit_choose_the_bin() {
    let deck = clean(
        "X1 a s l=1.5u\nX2 b s l=3u\n.subckt s d l=1u\nM1 d d 0 0 n w='2*l' l=l\n\
         .model n.1 nmos level=54 lmin='l/2' lmax=2u wmin=1u wmax=10u\n\
         .model n.2 nmos level=54 lmin=2u lmax='l*2' wmin=1u wmax=10u\n.ends\n",
    );
    let name = |element: &str| deck.spec(element).model.as_ref().unwrap().name.clone();
    assert_eq!((name("x1.m1"), name("x2.m1")), ("x1.n.1".to_owned(), "x2.n.2".to_owned()));
}

#[test]
fn a_bin_needs_a_bsim_level_and_all_four_limits() {
    let card = |rest: &str| format!("M1 d g 0 0 n w=5u l=1.5u\n.model n.1 nmos {rest}\n");
    let sizes = "lmin=1u lmax=2u wmin=1u wmax=10u";
    assert_eq!(chosen(&card(&format!("level=54 {sizes}"))), "n.1");
    for rest in [sizes, "level=1 lmin=1u lmax=2u wmin=1u wmax=10u", "level=54 lmin=1u lmax=2u"] {
        assert_eq!(chosen(&card(rest)), "E0606", "{rest}");
    }
    // Only a number after the last point makes a bin.
    let named = "M1 d g 0 0 n w=5u l=1.5u\n.model n.a nmos level=54 ";
    assert_eq!(chosen(&format!("{named}{sizes}")), "E0606");
}

#[test]
fn a_card_knows_the_sizes_it_was_chosen_for() {
    let deck = clean(&format!("M1 d g 0 0 n w=5u l=1.5u\nM2 d g 0 0 n.1 w=5u l=1.5u\n{}", bins(8)));
    let bin = |name: &str| deck.spec(name).model.as_ref().unwrap().bin;
    assert_eq!(bin("m1").unwrap().length, [1e-6, 2e-6]);
    assert_eq!(bin("m2"), None);
}

#[test]
fn the_level_decides_what_an_element_may_give() {
    let with = |card: &str, given: &str| {
        problems(&format!("M1 d g 0 0 n w=5u l=1u {given}\n.model n nmos {card}"))
    };
    let all = "nf=2 sa=1u sb=1u sd=1u sca=1 scb=1 scc=1 sc=1u min=1 rgatemod=1 mult_i=2 off";
    assert_eq!(with("level=54", all), []);
    assert_eq!(with("level=54 version=4.5", "mult_i=2")[0].0, "E0603");
    assert_eq!(with("level=8 version=3.2.4", "nqsmod=0 geo=1 ic=1,1,0 dtemp=5"), []);
    assert_eq!(with("level=8", "nf=2")[0].0, "E0603");
    for level in ["", "level=1"] {
        assert_eq!(with(level, "nf=2"), [("E0603", "nf".to_owned())]);
    }
}

#[test]
fn a_version_keeps_its_text() {
    for version in ["3.2.4", "4.0", "3.24"] {
        let deck = clean(&format!("M1 d g 0 0 n\n.model n nmos level=8 version={version}"));
        let card = deck.spec("m1").model.clone().unwrap();
        assert_eq!(
            card.params.get("version"),
            Some(&ohmic_device::ParamValue::Text(version.into()))
        );
    }
}
