//! Circuits that are the same though they are written in another way.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{cell, run, try_run, verdict};
use ohmic_lvs::Verdict::{Match, Mismatch};

#[test]
fn names_order_and_the_ends_of_transistors_do_not_matter() {
    let layout = "M7 vss a#1 y vss nch w=1u l=0.15u\nM3 vdd a#1 y vdd pch w=2u l=0.15u\n\
                  M9 a#1 in vss vss nch w=1u l=0.15u\nM1 a#1 in vdd vdd pch w=2u l=0.15u";
    let schematic = ".subckt inv a y vdd vss\nMp y a vdd vdd pch w=2u l=0.15u\n\
                     Mn y a vss vss nch w=1u l=0.15u\n.ends\n\
                     .subckt top in y vdd vss\nX1 in n1 vdd vss inv\nX2 n1 y vdd vss inv\n.ends";
    let report = run(&cell("vdd vss y in", layout), schematic);
    assert_eq!((report.verdict, report.nets, report.named), (Match, [5, 5], 4));
}

#[test]
fn fingers_and_copies_become_one_transistor() {
    let one = "M1 d g s b nch w=6u l=1u";
    let pins = "d g s b";
    for many in [
        "M1 d g s b nch w=2u l=1u\nM2 s g d b nch w=4u l=1u",
        "M1 d g s b nch w=2u l=1u m=3",
        "M1 d g s b nch w=1.5u l=1u m=2\nM2 d g s b nch w=3u l=1u",
    ] {
        let report = run(&cell(pins, many), &cell(pins, one));
        assert_eq!(report.verdict, Match, "{many}");
        assert_eq!(report.classes[0].devices, [1, 1]);
    }
    for other in [
        "M1 d g s b nch w=2u l=1u",
        "M1 d g s b nch w=2u l=1u m=2",
        "M1 d g s b nch w=3u l=1u\nM2 d g s b nch w=3u l=2u",
        "M1 d g s b nch w=3u l=1u\nM2 d g s s nch w=3u l=1u",
    ] {
        assert_eq!(verdict(&cell(pins, other), &cell(pins, one), ""), Mismatch, "{other}");
    }
}

#[test]
fn copies_of_a_subcircuit_multiply_what_is_inside() {
    let inner = ".subckt pair d g s\nM1 d g s s nch w=1u l=1u m=2\n.ends\n";
    let schematic = format!("{inner}{}", cell("d g s", "X1 d g s pair m=3"));
    let layout = |width: u32| cell("d g s", &format!("M1 d g s s nch w={width}u l=1u"));
    assert_eq!(verdict(&layout(6), &schematic, ""), Match);
    assert_eq!(verdict(&layout(5), &schematic, ""), Mismatch);
}

#[test]
fn values_in_series_and_in_parallel_add_up_as_physics_says() {
    let pins = "a b";
    let cases = [
        ("R1 a m 1k\nR2 n m 1k\nR3 n b 1k", "R1 a b 3k"),
        ("R1 a b 3k\nR2 b a 6k", "R1 a b 2k"),
        ("R1 a m 1k\nR2 m b 1k\nR3 a n 1k\nR4 n b 1k", "R1 a b 1k"),
        ("C1 a b 1p\nC2 a b 2p", "C1 a b 3p"),
        ("C1 a m 3p\nC2 m b 6p", "C1 a b 2p"),
        ("L1 a m 1n\nL2 m b 1n", "L1 a b 2n"),
    ];
    for (parts, whole) in cases {
        assert_eq!(verdict(&cell(pins, parts), &cell(pins, whole), ""), Match, "{parts}");
    }
}

#[test]
fn a_tapped_chain_is_not_one_resistor() {
    let chain = "R1 a m 1k\nR2 m b 1k";
    let whole = "R1 a b 2k";
    assert_eq!(verdict(&cell("a b m", chain), &cell("a b m", whole), ""), Mismatch);
    let global = format!(".global m\n{}", cell("a b", chain));
    assert_eq!(verdict(&global, &cell("a b", whole), ""), Mismatch);
}

#[test]
fn devices_without_a_size_are_counted_and_not_joined() {
    let row = |count: usize| {
        let lines = (0..count).map(|at| format!("Q{at} c b e npn"));
        cell("c b e", &lines.collect::<Vec<_>>().join("\n"))
    };
    assert_eq!(verdict(&row(8), &row(8), ""), Match);
    assert_eq!(verdict(&row(7), &row(8), ""), Mismatch);
}

#[test]
fn parameters_have_their_values_from_the_instance() {
    let schematic = ".param wide=2u\n.subckt inv a y vdd vss wn=1u r=2\n\
                     M1 y a vss vss nch w='wn' l=0.15u\nM2 y a vdd vdd pch w={wn*r} l=0.15u\n.ends\n\
                     .subckt top a y vdd vss\nX1 a y vdd vss inv wn={2*wide}\n.ends";
    let layout = |p: &str| {
        let body = format!("M1 y a vss vss nch w=4u l=0.15u\nM2 y a vdd vdd pch w={p} l=0.15u");
        cell("a y vdd vss", &body)
    };
    assert_eq!(verdict(&layout("8u"), schematic, ""), Match);
    assert_eq!(verdict(&layout("4u"), schematic, ""), Mismatch);
}

#[test]
fn a_condition_chooses_devices() {
    let schematic = ".subckt load a b big=0\n.if (big==1)\nR1 a b 2k\n.else\nR1 a b 1k\n.endif\n.ends\n\
                     .subckt top a b\nX1 a b load big=1\n.ends";
    assert_eq!(verdict(&cell("a b", "R1 a b 2k"), schematic, ""), Match);
    assert_eq!(verdict(&cell("a b", "R1 a b 1k"), schematic, ""), Mismatch);
}

#[test]
fn sizes_may_differ_by_one_percent() {
    let with = |width: &str| cell("d g s b", &format!("M1 d g s b nch w={width} l=1u"));
    assert_eq!(verdict(&with("1.009u"), &with("1u"), ""), Match);
    assert_eq!(verdict(&with("1.011u"), &with("1u"), ""), Mismatch);
    assert_eq!(verdict(&with("1.04u"), &with("1u"), ".tolerance w=5%"), Match);
    assert_eq!(verdict(&with("1.04u"), &with("1u"), ".tolerance pch w=5%"), Mismatch);
}

#[test]
fn a_layout_of_magic_in_its_own_unit_matches() {
    let device = |w: &str| format!("X0 d g s b sky130_fd_pr__nfet_01v8 ad=1 as=2 w={w}");
    let layout =
        |scale: &str| format!(".option scale={scale}\n{}", cell("d g s b", &device("100 l=15")));
    let schematic = cell("d g s b", &device("1 l=0.15 nf=1 mult=1"));
    assert_eq!(verdict(&layout("10m"), &schematic, ""), Match);
    assert_eq!(verdict(&layout("1u"), &schematic, ""), Mismatch);
    assert_eq!(verdict(&layout("1u"), &schematic, ".scale layout=10m"), Match);
}

#[test]
fn a_bus_may_have_other_brackets() {
    let layout = cell("d[0] d[1]", "R1 d[0] m 1k\nD1 m d[1] dd");
    let schematic = cell("d<0> d<1>", "R1 d<0> m 1k\nD1 m d<1> dd");
    let swapped = cell("d<0> d<1>", "R1 d<1> m 1k\nD1 m d<0> dd");
    assert_eq!(verdict(&layout, &schematic, ""), Match);
    assert_eq!(verdict(&layout, &swapped, ""), Mismatch);
}

#[test]
fn rules_name_devices_of_a_foundry() {
    let layout = cell("a b c", "X1 a b c myfet width=1 length=2\nX2 a b myres\nX3 a dummy");
    let schematic = cell("a b c", "X9 c b a fet width=1 length=2\nX8 b a myres");
    let rules = ".device fet kind=transistor compare=width,length\n.equal myfet fet\n\
                 .device myres kind=resistor\n.leave_out layout=dummy";
    let report = try_run(&layout, &schematic, rules).unwrap();
    assert_eq!(report.verdict, Match);
    let left_out = report.classes.iter().find(|class| class.name == "dummy").unwrap();
    assert_eq!(left_out.left_out, [1, 0]);
}

#[test]
fn the_last_name_for_a_device_wins() {
    let [layout, schematic] =
        ["narrow", "nch"].map(|name| cell("d g s b", &format!("M1 d g s b {name} w=1u l=1u")));
    assert_eq!(verdict(&layout, &schematic, ".equal narrow other\n.equal narrow nch"), Match);
    assert_eq!(verdict(&layout, &schematic, ".equal narrow nch\n.equal narrow other"), Mismatch);
}

#[test]
fn pins_of_a_box_are_compared_by_name() {
    let of = |ports: &str, nets: &str| {
        format!(".subckt ram {ports}\n.ends\n{}", cell("x y z", &format!("X1 {nets} ram")))
    };
    let schematic = of("a d q", "x y z");
    assert_eq!(verdict(&of("q a d", "z x y"), &schematic, ""), Match);
    assert_eq!(verdict(&of("q a d", "x y z"), &schematic, ""), Mismatch);
}

#[test]
fn a_main_circuit_can_stand_for_a_cell() {
    let layout = cell("in out 0", "R1 in out 1k\nC1 out 0 1p");
    assert_eq!(verdict(&layout, "R1 in out 1k\nC1 out 0 1p", ""), Match);
    assert_eq!(verdict(&layout, "R1 in out 1k\nC1 in 0 1p", ""), Mismatch);
}

/// A layout does not say which side of a plate was meant to be its width.
#[test]
fn capacitors_and_diodes_can_be_turned() {
    let rules = ".device mim kind=capacitor\n.device junction kind=diode\n\
                 .device fet kind=transistor\n.device strip kind=resistor";
    let of = |line: &str, sizes: &str| cell("a b c d", &format!("X1 {line} {sizes}"));
    for (line, expected) in [
        ("a b mim", Match),
        ("a b junction", Match),
        ("a b c d fet", Mismatch),
        ("a b strip", Mismatch),
    ] {
        let [layout, schematic] = ["w=2u l=5u", "w=5u l=2u"].map(|sizes| of(line, sizes));
        assert_eq!(verdict(&layout, &schematic, rules), expected, "{line}");
        assert_eq!(verdict(&layout, &of(line, "w=2u l=4u"), rules), Mismatch, "{line}");
    }
}

/// Programs that write CDL begin with a `.PARAM` that defines nothing.
#[test]
fn an_empty_param_defines_nothing() {
    let schematic = cell("a b", "R1 a b 1k");
    let with_param = schematic.replacen(".subckt", ".PARAM\n.subckt", 1);
    assert_ne!(schematic, with_param);
    assert_eq!(verdict(&schematic, &with_param, ""), Match);
}

#[test]
fn one_emitter_need_not_be_written() {
    let pair = |sizes: &str| cell("c b e s", &format!("Q1 c b e s npn {sizes}"));
    assert_eq!(verdict(&pair("nx=1"), &pair(""), ""), Match);
    assert_eq!(verdict(&pair("nx=2"), &pair(""), ""), Mismatch);
    assert_eq!(verdict(&pair("nx=2"), &pair("nx=1"), ""), Mismatch);
}

#[test]
fn a_model_follows_all_nodes_of_a_passive_device() {
    let rules = ".device coil kind=inductor compare=(w d)\n";
    let coil = |nodes: &str| cell("a b s", &format!("L1 {nodes} coil w=2u d=25u"));
    let layout = cell("a b s", "X1 a b s coil w=2u d=25u");
    assert_eq!(verdict(&layout, &coil("b a s"), rules), Match);
    assert_eq!(verdict(&layout, &coil("a s b"), rules), Mismatch);
}

#[test]
fn a_transistor_for_radio_frequencies_has_two_names() {
    let rules = ".device rfnmos kind=transistor\n.device sg13_lv_nmos kind=transistor\n";
    let transistor = |model: &str| cell("d g s b", &format!("X1 d g s b {model} w=1u l=1u"));
    let layout = transistor("rfnmos");
    assert_eq!(verdict(&layout, &transistor("sg13_lv_nmos rfmode=1"), rules), Match);
    assert_eq!(verdict(&layout, &transistor("rfnmos"), rules), Match);
    for model in ["sg13_lv_nmos", "sg13_lv_nmos rfmode=0"] {
        assert_eq!(verdict(&layout, &transistor(model), rules), Mismatch, "{model}");
    }
}

/// The models multiply the length by `s` in GF180MCU and by `b + 1` in SG13G2.
#[test]
fn strips_of_a_resistor_are_as_one_that_is_longer() {
    let rules = ".device ppolyf_u kind=resistor\n";
    let gf = "ppolyf_u r_width=1u r_length=4u";
    let ihp = "rsil w=1u l=4u";
    let one = |sizes: &str| cell("a b s", &format!("X1 a b s {sizes}"));
    let three = |sizes: &str| {
        cell("a b s", &format!("X1 a 1 s {sizes}\nX2 2 1 s {sizes}\nX3 2 b s {sizes}"))
    };
    for (resistor, count, others) in [(gf, "s=3", ["s=2", "s=1"]), (ihp, "b=2", ["b=3", "b=0"])] {
        let counted = one(&format!("{resistor} {count}"));
        assert_eq!(verdict(&three(resistor), &counted, rules), Match, "{resistor}");
        assert_eq!(verdict(&counted, &counted, rules), Match, "{resistor}");
        assert_eq!(verdict(&one(resistor), &counted, rules), Mismatch, "{resistor}");
        for other in others {
            let other = one(&format!("{resistor} {other}"));
            assert_eq!(verdict(&three(resistor), &other, rules), Mismatch, "{resistor}");
        }
    }
    let same = [one(gf), one(&format!("{gf} s=1"))];
    assert_eq!(verdict(&same[0], &same[1], rules), Match);
    let same = [one(ihp), one(&format!("{ihp} b=0"))];
    assert_eq!(verdict(&same[0], &same[1], rules), Match);
    // Copies with `m` are beside each other, each with all its strips.
    let pairs = three("rsil w=2u l=4u");
    assert_eq!(verdict(&pairs, &one("rsil w=1u l=4u b=2 m=2"), rules), Match);
}

#[test]
fn the_number_of_strips_counts_without_a_length() {
    let rules = ".device ppolyf_u kind=resistor\n";
    let one = |sizes: &str| cell("a b s", &format!("X1 a b s ppolyf_u {sizes}"));
    assert_eq!(verdict(&one("w=1u"), &one("w=1u s=3"), rules), Mismatch);
    assert_eq!(verdict(&one("w=1u"), &one("w=1u s=1"), rules), Match);
    for more in ["ignore=s", "ignore=l"] {
        let rules = format!(".device ppolyf_u kind=resistor {more}\n");
        assert_eq!(verdict(&one("w=1u l=1u"), &one("w=1u l=1u s=3"), &rules), Match, "{more}");
    }
    // Only the models of these processes have it. Elsewhere it is listed as not compared.
    let other = |sizes: &str| cell("a b", &format!("R1 a b 1k w=1u l=1u {sizes}"));
    assert_eq!(verdict(&other(""), &other("s=3"), ""), Match);
}
