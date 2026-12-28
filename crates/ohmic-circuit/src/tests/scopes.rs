use ohmic_device::ElementKind;

use super::*;

#[test]
fn parameters_resolve_in_any_order() {
    let deck = clean(".param a={b*2} b='c+1'\n.param c = 3\nR1 x 0 {a}\nR2 x 0 a");
    assert_eq!((deck.ohms("r1"), deck.ohms("r2")), (8.0, 8.0));
    let expected = [("a", 8.0), ("b", 4.0), ("c", 3.0), ("temper", 27.0)];
    assert_eq!(deck.parameters, expected.map(|(name, value)| (name.to_owned(), value)).into());
}

#[test]
fn long_chains_of_parameters_are_safe() {
    // Each needs the next, which is the worst order for a recursive search.
    let mut text = String::new();
    for index in 0..20_000 {
        text.push_str(&format!(".param p{index}={{p{}+1}}\n", index + 1));
    }
    let deck = clean(&format!("{text}.param p20000=1\nR1 a 0 {{p0}}"));
    assert_eq!(deck.ohms("r1"), 20_001.0);
}

#[test]
fn circles_are_reported_once() {
    let found = problems(".param a={b} b={c+1} c={a} d={a}\nR1 x 0 {d}");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "E0501");
    assert_eq!(problems(".param a={a+1}\nR1 x 0 1"), [("E0501", "a".to_owned())]);
    let message = &compile(".param a={b} b={a}\nR1 x 0 1").diagnostics[0].message;
    assert!(message.contains("a -> b -> a"), "{message}");
}

#[test]
fn a_circle_through_a_function_is_found() {
    let found = problems(".param a={f(1)}\n.func f(x) {x+a}\nR1 x 0 1");
    assert_eq!(found, [("E0501", "a".to_owned())]);
}

#[test]
fn overrides_replace_parameters_and_what_depends_on_them() {
    let deck = compile_with(".param a=1 b={2*a}\nR1 x 0 {b}", &[("A", 5.0)]);
    assert!(deck.diagnostics.is_empty());
    assert_eq!((deck.ohms("r1"), deck.parameters["a"]), (10.0, 5.0));
    let deck = compile_with("R1 x 0 1", &[("nope", 5.0)]);
    assert_eq!(deck.diagnostics[0].code, "E0503");
}

#[test]
fn the_last_definition_wins_with_a_warning() {
    // ngspice does the same, without the warning.
    let deck = compile(".param a=1\n.param a=7\nR1 x 0 {a}");
    assert_eq!((deck.ohms("r1"), deck.diagnostics[0].code), (7.0, "W0501"));
}

#[test]
fn subcircuits_expand() {
    let deck = clean(
        ".subckt div in out params: r=1k ratio={r2/r}\n+ r2=2k\nR1 in mid {r}\nR2 mid out {r2}\n\
         R3 mid gnd {ratio}\n.ends\nX1 a b div r=10\nX2 b 0 div params: r2={2*3}\nV1 a 0 1",
    );
    assert_eq!(deck.terminals("x1.r1"), ["a", "x1.mid"]);
    assert_eq!(deck.terminals("x2.r2"), ["x2.mid", "0"]);
    assert_eq!(deck.terminals("x1.r3"), ["x1.mid", "0"]);
    let values = ["x1.r1", "x1.r2", "x1.r3", "x2.r1", "x2.r2"].map(|name| deck.ohms(name));
    assert_eq!(values, [10.0, 2000.0, 200.0, 1000.0, 6.0]);
}

#[test]
fn nested_definitions_hide_outer_ones() {
    let deck = clean(
        ".subckt cell a\nR1 a 0 1\n.ends\n\
         .subckt outer a w=2\n.subckt cell a\nR1 a 0 {w}\n.ends\nX1 a cell\n.ends\n\
         X1 n cell\nX2 n outer w=5\nR0 n 0 1",
    );
    assert_eq!((deck.ohms("x1.r1"), deck.ohms("x2.x1.r1")), (1.0, 5.0));
}

#[test]
fn unknown_names_come_from_the_caller() {
    // Checked with ngspice: the inner resistor is 5 ohm and `f` uses g0 = 100.
    let deck = clean(
        ".param w=9 g0=3\n.func f(x) {x*g0}\n.subckt inner a\nR1 a 0 {w}\n.ends\n\
         .subckt outer a w=1\nX1 a inner\n.ends\n.subckt s1 p g0=1\nR1 p 0 {f(1)}\n.ends\n\
         Xo n outer w=5\nXs n s1 g0=100\nR0 n 0 1",
    );
    assert_eq!((deck.ohms("xo.x1.r1"), deck.ohms("xs.r1")), (5.0, 100.0));
}

#[test]
fn an_instance_value_wins_over_a_definition_inside() {
    // ngspice agrees that `u` is 5.
    let deck =
        compile(".subckt s a u=1\n.param u=3 q={2*u}\nR1 a 0 {q}\n.ends\nX1 n s u=5\nR0 n 0 1");
    assert_eq!((deck.ohms("x1.r1"), deck.diagnostics[0].code), (10.0, "W0501"));
}

#[test]
fn the_multiplier_reaches_every_level() {
    let deck = clean(
        ".model dm d\n.subckt in a b\nR1 a b 1\nD1 a b dm m=5\nV1 a c 0\nF1 b c V1 2\n\
         H1 d b V1 2\nR2 d b 1\nI1 a b 1\nB1 a b i=i(V1)*v(a)\n.ends\n\
         .subckt out a b\nX1 a b in m=2\nG1 a b a b 1\n.ends\nXo p 0 out m=3\nR0 p 0 1",
    );
    let params = |name: &str| show(&deck.spec(name).params);
    assert_eq!(params("xo.x1.r1"), "m=6");
    assert_eq!(params("xo.x1.d1"), "m=30");
    assert_eq!(params("xo.x1.i1"), "m=6");
    assert_eq!(params("xo.g1"), "m=3");
    assert_eq!(params("xo.x1.v1"), "");
    // The branch of `v1` carries the current of all six copies. So the copies
    // cancel in F, H sees a sixth of the current, and so does the expression.
    let ElementKind::Cccs { gain, .. } = deck.spec("xo.x1.f1").kind else { panic!() };
    assert!((gain - 2.0).abs() < 1e-15);
    let ElementKind::Ccvs { gain, .. } = deck.spec("xo.x1.h1").kind else { panic!() };
    assert!((gain - 2.0 / 6.0).abs() < 1e-15);
    let (branch, p) = (deck.branch("xo.x1.v1"), deck.node("p"));
    let (value, slopes) = deck.evaluate("xo.x1.b1", &[(branch, 12.0), (p, 3.0)]);
    assert_eq!(params("xo.x1.b1"), "m=6");
    assert!((value - 6.0).abs() < 1e-14);
    assert!((slopes[0].1 - 0.5).abs() < 1e-15 && (slopes[1].1 - 2.0).abs() < 1e-14);
}

#[test]
fn a_subcircuit_with_its_own_m_handles_it() {
    // ngspice agrees: 3 A through m=3 copies, and 1 A where `m` is not used.
    let deck = clean(
        ".subckt s a m=1\nR1 a 0 1 m={m}\n.ends\n.subckt t a m=1\nR1 a 0 1\n.ends\n\
         X1 n s m=3\nX2 n t m=3\nR0 n 0 1",
    );
    assert_eq!(show(&deck.spec("x1.r1").params), "m=3");
    assert_eq!(show(&deck.spec("x2.r1").params), "");
}

#[test]
fn models_are_local_to_their_subcircuit() {
    let deck = clean(
        ".param n0=1\n.model dm d(n={n0})\n.subckt s a n0=2\n.model dm d(n={n0})\nD1 a 0 dm\n.ends\n\
         .subckt t a\nD1 a 0 dm\n.ends\nX1 a s n0=3\nX2 a s\nX3 a t\nD1 a 0 dm",
    );
    let card = |name: &str| {
        let card = deck.spec(name).model.as_ref().unwrap();
        (card.name.as_str(), show(&card.params))
    };
    assert_eq!(card("d1"), ("dm", "n=1".to_owned()));
    assert_eq!(card("x1.d1"), ("x1.dm", "n=3".to_owned()));
    assert_eq!(card("x2.d1"), ("x2.dm", "n=2".to_owned()));
    assert_eq!(card("x3.d1"), ("dm", "n=1".to_owned()));
}

#[test]
fn global_nodes_and_ground() {
    let deck = clean(
        ".global VDD vss\n.subckt inv a gnd\nR1 vdd a 1\nR2 a gnd 1\nR3 a 0 1\n.ends\n\
         X1 n vss inv\nV1 vdd vss 1\nR0 vss GND 1",
    );
    assert_eq!(deck.terminals("x1.r1"), ["vdd", "n"]);
    // A port called `gnd` is what it is connected to.
    assert_eq!(deck.terminals("x1.r2"), ["n", "vss"]);
    assert_eq!(deck.terminals("x1.r3"), ["n", "0"]);
    assert_eq!(deck.terminals("r0"), ["vss", "0"]);
}

#[test]
fn conditions_select_statements_and_definitions() {
    let deck = |sel: f64| {
        let text = ".param sel=1\n.if (sel == 1)\n.param r=10\n.elseif sel==2\n.param r=20\n\
                    .if r > 15\nR9 a 0 9\n.endif\n.else\n.param r=30\n.endif\nR1 a 0 {r}";
        let deck = compile_with(text, &[("sel", sel)]);
        assert!(deck.diagnostics.is_empty(), "{:?}", deck.diagnostics);
        (deck.ohms("r1"), deck.elaborator.drafts.len())
    };
    assert_eq!([deck(1.0), deck(2.0), deck(3.0)], [(10.0, 1), (20.0, 2), (30.0, 1)]);
}

#[test]
fn conditions_can_end_a_recursion() {
    let deck = clean(
        ".subckt ladder a n=1\nR1 a b 1\n.if (n > 1)\nX1 b ladder n={n-1}\n.else\nR2 b 0 1\n.endif\n\
         .ends\nX1 p ladder n=5\nR0 p 0 1",
    );
    assert_eq!(deck.elaborator.drafts.len(), 7);
    assert_eq!(deck.terminals("x1.x1.x1.x1.x1.r2"), ["x1.x1.x1.x1.x1.b", "0"]);
}

#[test]
fn a_branch_can_change_a_value_used_before() {
    let deck = compile(".param a=1 b={a}\n.if b==1\n.param a=5\n.endif\nR1 x 0 {b}");
    assert_eq!(deck.ohms("r1"), 5.0);
}

#[test]
fn runaway_subcircuits_stop() {
    let found = problems(".subckt s a\nX1 a s\nX2 a s\n.ends\nX1 n s\nR0 n 0 1");
    assert_eq!(found, [("E0612", "X1 a s".to_owned())]);
}

#[test]
fn temperature_is_known_to_expressions() {
    let deck = clean(".temp 50\n.param t={temper}\nR1 a 0 {t}\nR2 a 0 {temper+1}");
    assert_eq!((deck.ohms("r1"), deck.ohms("r2")), (50.0, 51.0));
    // The temperature cannot depend on itself.
    assert_eq!(problems(".temp {temper+1}\nR1 a 0 1")[0].0, "E0203");
}

#[test]
fn an_instance_can_give_a_parameter_of_the_body() {
    let text = ".subckt s a r=1\n.param t=5 u={2*t}\nR1 a 0 {r}\nR2 a 0 {t}\nR3 a 0 {u}\n.ends\n\
                X1 n s t=7\nX2 n s";
    let deck = compile(text);
    let ohms = |name: &str| ["r1", "r2", "r3"].map(|r| deck.ohms(&format!("{name}.{r}")));
    assert_eq!((ohms("x1"), ohms("x2")), ([1.0, 7.0, 14.0], [1.0, 5.0, 10.0]));
}

/// The parameters of the model of every `A` element.
fn code_cards(deck: &Compiled) -> Vec<String> {
    deck.elaborator.code_drafts.iter().map(|draft| show(&draft.instance.model.params)).collect()
}

#[test]
fn parameters_can_be_text() {
    let deck = clean(
        ".param and=\"0001\" or=\"0111\" both=or{and} again={both} ohms=\"2k\" times=\"[1n 2n]\"\n\
         .model l1 d_lut table_values=both\nA1 [a b c] o1 l1\nX1 a b o2 gate table=or\n\
         X2 a b o3 gate table={again} delays=\"[3n 4n]\"\nX3 a b o4 gate\nR1 x 0 {ohms}\n\
         .subckt gate a b o table=\"0110\" delays={times}\n\
         .model l d_genlut (input_delay={delays} table_values=table)\nA1 [a b] [o] l\n.ends\n\
         V1 x 0 1",
    );
    assert_eq!(deck.ohms("r1"), 2000.0);
    let expected = [
        "table_values=01110001",
        "input_delay=[3e-9, 4e-9] table_values=01110001",
        "input_delay=[1e-9, 2e-9] table_values=0110",
        "input_delay=[1e-9, 2e-9] table_values=0111",
    ];
    let mut cards = code_cards(&deck);
    cards.sort_unstable();
    let mut expected = expected.map(str::to_owned).to_vec();
    expected.sort_unstable();
    assert_eq!(cards, expected);
}

#[test]
fn text_is_no_number() {
    assert_eq!(problems(".param a=\"2*3\"\nR1 x 0 {a}"), [("E0605", "a".to_owned())]);
    assert_eq!(problems(".param b=2 a=b{b}\nR1 x 0 1")[0].0, "E0605");
    assert_eq!(problems(".param a=b{c}\nR1 x 0 1")[0].0, "E0605");
}

#[test]
fn model_parameters_need_no_equals_sign() {
    // As in ngspice 47, which takes `=` for a space.
    let deck = clean(
        ".model d1 d is 1e-12 n 2\n.model d2 d (n=2 is 1e-12)\nD1 a 0 d1\nD2 a 0 d2\nV1 a 0 1\n\
         .model l d_lut (rise_delay=5n table_values \"0001\")\nA1 [b c] o l",
    );
    for name in ["d1", "d2"] {
        let params = &deck.spec(name).model.as_ref().unwrap().params;
        assert_eq!((params.number("is"), params.number("n")), (Some(1e-12), Some(2.0)));
    }
    assert_eq!(code_cards(&deck), ["rise_delay=0.000000005 table_values=0001"]);
    // The last value counts, with a warning.
    let deck = compile(".model d1 d is 1e-12 is=1e-15 n=2 n 3\nD1 a 0 d1\nV1 a 0 1");
    let codes: Vec<_> = deck.diagnostics.iter().map(|found| found.code).collect();
    assert_eq!(codes, ["W0604"; 2]);
    let params = &deck.spec("d1").model.as_ref().unwrap().params;
    assert_eq!((params.number("is"), params.number("n")), (Some(1e-15), Some(3.0)));
}

/// The card of a test of ngspice for BSIM3SOI has `rth0 94 = .006`.
#[test]
fn a_number_is_no_name_of_a_model_parameter() {
    let compiled = compile("D1 a 0 m\n.model m D(is=1f rs 9 = 7 n=2)");
    assert_eq!(compiled.problems(), [("W0601", "9".to_owned())]);
    let card = compiled.spec("d1").model.clone().unwrap();
    let values = ["is", "rs", "n"].map(|name| card.params.number(name).unwrap());
    assert_eq!(values, [1e-15, 9.0, 2.0]);
}

#[test]
fn parameters_have_powers_and_quotients_as_in_ngspice() {
    let deck = clean(
        ".param a={(-2)**3} b={(-2)^3} c=pwr(-2,3) d=pow(-2,3) e={-7.6\\2.6} f={-2**2}\n\
         R1 a 0 1\nB1 b 0 v={v(a)*(-2)**3}\nR2 b 0 1",
    );
    let values = ["a", "b", "c", "d", "e", "f"].map(|name| deck.parameters[name]);
    assert_eq!(values, [8.0, 8.0, 8.0, -8.0, -2.0, -4.0]);
    let deck = compile(".options dialect=hspice\n.param a={pwr(-2,3)}\nR1 a 0 1");
    assert_eq!(deck.parameters["a"], -8.0);
}
