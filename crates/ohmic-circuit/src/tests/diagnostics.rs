use super::*;

/// The mistake is found in a circuit that is otherwise complete, and marked.
#[track_caller]
fn check(text: &str, code: &str, marked: &str) {
    let found = problems(&format!(
        "{text}\nV1 a 0 1\nR1 a 0 1\n.param p=1\n.model dm d\n.model nm nmos\n\
         .subckt sub x y w=1\nRs x y {{w}}\n.ends"
    ));
    assert_eq!(found, [(code, marked.to_owned())], "{text}");
}

#[test]
fn elements() {
    for (text, code, marked) in [
        ("Z1 a 0 0 mm", "E0606", "mm"),
        ("Y1 a 0 b 0 mm", "E0606", "mm"),
        ("1a a 0 1", "E0601", "1a"),
        ("R2 a", "E0602", "R2 a"),
        ("R2 a 0", "E0602", "R2 a 0"),
        ("L2 a 0", "E0602", "L2 a 0"),
        ("K1 L1 0.5", "E0602", "K1 L1 0.5"),
        ("B1 a 0", "E0602", "B1 a 0"),
        ("B1 a 0 v=1 i=1", "E0602", "B1 a 0 v=1 i=1"),
        ("R2 a 0 1 foo=2", "E0603", "foo"),
        ("D1 a 0 dm w=1 vt=2", "E0603", "vt"),
        ("J1 a 0 0 jm icvds=1\n.model jm njf", "E0603", "icvds"),
        ("J1 a 0 0 jm icvgs=1\n.model jm njf", "E0603", "icvgs"),
        ("V2 a 0 1 m=2", "E0603", "m"),
        ("R2 a 0 1 2", "E0604", "2"),
        ("V2 a 0 1 2", "E0604", "V2"),
        ("E1 a 0 a 0 1 2", "E0604", "2"),
        ("D1 a 0 dm on", "E0604", "on"),
        ("R2 a 0 1k5", "E0202", "1k5"),
        ("R2 a 0 zz", "E0606", "zz"),
        ("D1 a 0 zz", "E0606", "zz"),
        ("D1 a 0 nm", "E0607", "nm"),
        ("M1 a 0 0 nm", "E0602", "M1 a 0 0 nm"),
        ("X1 a 0 zz", "E0608", "zz"),
        ("X1 a sub", "E0609", "X1 a sub"),
        ("X1 a 0 sub q=1", "W0601", "q"),
        ("X1 a 0 sub m=0", "E0605", "0"),
        ("F1 a 0 V9 1", "E0610", "V9"),
        ("F1 a 0 R1 1", "E0610", "R1"),
        ("K1 V1 R1 0.5", "E0610", "V1"),
        ("B1 a 0 i=i(r9)", "E0610", "i"),
        ("B1 a 0 i=v(zz)", "E0615", "v"),
        ("E1 a 0 zz 0 1", "E0615", "zz"),
        ("R1 a 0 2", "E0611", "R1 a 0 1"),
        ("E1 a 0 freq {v(a)} {1}", "E0602", "E1 a 0 freq {v(a)} {1}"),
        ("V2 a 0 sound(1 2)", "E0613", "sound"),
        ("V2 a 0 trnoise(0 0 0 0 1)", "W0602", "trnoise"),
        ("V2 a 0 trnoise(1 -1n)", "E0605", "trnoise"),
        ("V2 a 0 trrandom(7 1n)", "E0605", "trrandom"),
        ("V2 a 0 portnum 1 pwr -1", "E0605", "pwr"),
        ("V2 a 0 pulse(0 1 0 1 1 1 1 5 0)", "E0605", "pulse"),
        ("V2 a 0 pulse(1)", "E0605", "pulse"),
        ("V2 a 0 pwl(1 2 3)", "E0605", "pwl"),
        ("V2 a 0 pwl(2 0 1 0)", "E0605", "pwl"),
        ("V2 a 0 pwl(0 0 1 0) r=0.5", "E0605", "pwl"),
        ("V2 a 0 pwl(0 0 0 1)", "W0602", "pwl"),
        ("V2 a 0 sffm(0 1 1 5 1)", "W0602", "sffm"),
        ("C2 a 0 {v(a)} ic=1", "E0613", "ic"),
        ("L2 a 0 flux=1", "E0605", "flux"),
        ("L2 a 0 {time}\nL3 a 0 1\nK1 L2 L3 0.5", "E0610", "L2"),
        ("R2 a 0 {v(a)} l=1u", "E0603", "l"),
        ("R2 a 0 {zz}", "E0203", "zz"),
        ("R2 a 0 {1/0}", "E0206", "/"),
        ("B1 a 0 i=idtmod(v(a))", "E0209", "idtmod"),
        ("B1 a 0 i=idt(v(a),0,v(a))", "E0209", "idt"),
        ("B1 a 0 i=idt(v(a),v(a))", "E0205", "idt"),
        ("G1 a 0 poly(1) a 0", "E0602", "G1 a 0 poly(1) a 0"),
        ("G1 a 0 poly(1.5) a 0 1", "E0605", "1.5"),
    ] {
        check(text, code, marked);
    }
}

#[test]
fn commands() {
    for (text, code, marked) in [
        (".foo 1", "E0701", ".foo"),
        (".pss 1k 1u v(a)", "E0703", ".pss"),
        (".disto dec 1 1 10 1", "E0605", "1"),
        (".stb r1 dec 1 1 10", "E0610", "r1"),
        (".stb v9 dec 1 1 10", "E0610", "v9"),
        (".stb dec 1 1 10", "E0703", ".stb"),
        (".stb v1 dec 1 1 10 5", "E0604", "5"),
        ("V2 a 0 distof1 1 2 3", "E0604", "distof1"),
        (".tf v(a) r1", "E0610", "r1"),
        (".tf a v1", "E0703", ".tf"),
        (".tf i(r9) v1", "E0610", "i(r9)"),
        (".tf v(a,a) v1", "E0605", "v(a,a)"),
        (".tf v(a) v1 v1", "E0604", "v1"),
        (".sens v(a) r1", "E0703", "r1"),
        (".sens v(a) ac dec 1 1", "E0703", ".sens"),
        (".pz a 0 a 0 vol", "E0703", ".pz"),
        (".pz a a a 0 vol pz", "E0605", "a a a 0 vol pz"),
        (".pz a 0 a 0 vol pz", "E0605", "a 0 a 0 vol pz"),
        (".pz a 0 zz 0 vol pz", "E0615", "zz"),
        (".sp lin 1 1 1 1 1", "E0604", "1"),
        ("V2 a 0 portnum 1.5", "E0605", "portnum"),
        ("V2 a 0 portnum 1 z0 0", "E0605", "z0"),
        ("I2 a 0 portnum 1", "E0605", "portnum"),
        ("V2 a 0 1 z0 75", "W0701", "V2"),
        (".print sp", "W0704", ".print"),
        (".print", "W0704", ".print"),
        (".plot", "W0704", ".plot"),
        (".save", "E0703", ".save"),
        (".width out=80", "W0701", ".width"),
        (".op 5", "E0604", "5"),
        (".tran 1n", "E0703", ".tran"),
        (".tran 0 1", "E0605", "0 1"),
        (".tran 1 5 6", "E0605", "1 5 6"),
        (".dc v1 0 5", "E0703", ".dc"),
        (".dc v1 0 5 -1", "E0605", "v1"),
        (".dc v9 0 5 1", "E0610", "v9"),
        (".ac foo 1 1 1", "E0703", ".ac"),
        (".ac dec 10 0 1k", "E0605", "dec 10 0 1k"),
        (".ac dec 10 1 1k 5", "E0604", "5"),
        (".noise v(a) r1 dec 1 1 10", "E0610", "r1"),
        (".noise v(zz) v1 dec 1 1 10", "E0615", "v(zz)"),
        (".noise v(a) v1 dec 1 1 10 1.5", "E0605", "1.5"),
        (".options foo=1", "W0702", "foo"),
        (".options reltol=-1", "E0605", "-1"),
        (".options method=euler", "E0605", "method"),
        (".options moscharge=2", "E0605", "moscharge"),
        (".temp 1 2", "W0701", ".temp"),
        (".temp -300", "E0605", "-300"),
        (".ic v(zz)=1", "W0705", "zz"),
        (".ic a=1", "E0703", ".ic"),
        (".save v(zz)", "W0704", "v(zz)"),
        (".save i(r9)", "W0704", "i(r9)"),
        (".save v(zz#mid)", "W0704", "v(zz#mid)"),
        (".op\n.print v(a)", "W0704", "v"),
        (".save @m1[gm", "W0704", "@m1[gm"),
        (".tran 1 2\n.print tran v(a)*v(zz)", "W0704", "v"),
        (".ac lin 1 1 1\n.print ac max(v(a),2)", "W0704", "max"),
        (".step v9 0 1 1", "E0610", "v9"),
        (".step p 0 1 1", "E0610", "p"),
        (".step b1 0 1 1", "E0610", "b1"),
        (".step npn qx(vaf) 0 1 1", "E0613", "qx(vaf)"),
        (".step temp -300 0 100", "E0605", "temp -300 0 100"),
        (".print tran v(a)", "W0704", ".print"),
        (".four 1k v(a)", "W0704", ".four"),
        (".four 0 v(a)", "E0605", "0"),
        (".four 1k", "E0703", ".four"),
        (".step param zz 0 1 1", "E0203", "zz"),
        (".step param p 0 1 -1", "E0605", "param p 0 1 -1"),
        (".step param p 0 1", "E0703", ".step"),
        (".step param p 0 1 1n", "E0605", "param p 0 1 1n"),
        (".param time=1", "E0504", "time"),
        (".model dm d", "W0502", "dm"),
        (".func f(x) {x}\n.func f(x) {2*x}", "E0502", "f"),
        (".subckt sub a\n.ends", "E0502", "sub"),
        (".if zz\n.endif", "E0203", "zz"),
    ] {
        check(text, code, marked);
    }
}

#[test]
fn models_are_checked_when_used() {
    check(".model x hisim\nM1 a 0 0 0 x", "E0607", "hisim");
    // Unused models of other simulators do no harm.
    clean(".model x hisim\nR1 a 0 1");
}

#[test]
fn the_nodes_of_a_transistor_must_fit_its_model() {
    let cards = ".model p vdmos\n.model n nmos\n.model q npn";
    for element in [
        "M1 d g 0 0 p",
        "M1 d g 0 j c p",
        "M1 d g 0 p thermal",
        "M1 d g 0 j p thermal",
        "M1 d g 0 n",
        "M1 d g 0 0 b n",
        "Q1 d g 0 0 b q",
    ] {
        let found = problems(&format!("{cards}\n{element}"));
        assert_eq!(found, [("E0602", element.to_owned())], "{element}");
    }
}

#[test]
fn all_mistakes_are_reported_at_once_and_in_order() {
    let found = problems(
        "R1 a 0 zz\n.foo\nD1 a 0 nomodel\nV1 a 0 1 bogus=1\nR2 a 0 {1+}\nX1 a nosub\n.tran 1",
    );
    let codes: Vec<_> = found.iter().map(|(code, _)| *code).collect();
    assert_eq!(codes, ["E0606", "E0701", "E0606", "E0603", "E0201", "E0608", "E0703"]);
}

#[test]
fn one_mistake_does_not_cause_others() {
    // `v1`, `p` and the model are lost, so nothing that uses them is reported.
    assert_eq!(problems("V1 a 0 {1+}\nR1 a 0 1\nF1 a 0 v1 1\nB1 a 0 i=i(v1)")[0].0, "E0201");
    assert_eq!(problems("V1 a 0 {1+}\nR1 a 0 1\nF1 a 0 v1 1\n.dc v1 0 1 1").len(), 1);
    assert_eq!(problems(".param p={1+}\nR1 a 0 {p}\nR2 a 0 p").len(), 1);
    assert_eq!(problems(".param p={1/0} q={p}\nR1 a 0 {q}\nR2 a 0 {p}").len(), 1);
    assert_eq!(problems(".include \"missing.lib\"\nD1 a 0 dm\nX1 a sub").len(), 1);
}

/// A warning about a statement leaves nothing out, so what is missing is a
/// mistake of its own.
#[test]
fn a_warning_does_not_hide_missing_names() {
    let other_end = ".subckt sub x\nRs x 0 1\n.ends other\nV1 a 0 1\nX1 a sub";
    let loose = "V1 a 0 1)\nR1 a 0 1";
    for (warning, circuit) in [("W0301", other_end), ("W0104", loose)] {
        for (line, code) in [
            ("D1 a 0 zz", "E0606"),
            ("X2 a zz", "E0608"),
            ("R2 a 0 {zz}", "E0203"),
            ("F1 a 0 V9 1", "E0610"),
        ] {
            let found = problems(&format!("{circuit}\n{line}"));
            let codes: Vec<&str> = found.iter().map(|(code, _)| *code).collect();
            assert_eq!(codes, [warning, code], "{line}");
        }
    }
}

#[test]
fn a_mistake_in_a_subcircuit_is_reported_once() {
    let found = problems(".subckt s a\nR1 a 0 {zz}\n.ends\nX1 a s\nX2 a s\nX3 a s");
    assert_eq!(found, [("E0203", "zz".to_owned())]);
}

#[test]
fn only_initial_voltages_belong_in_subcircuits() {
    let found = problems(".subckt s a\nR1 a 0 1\n.tran 1 2\n.ends\nX1 a s");
    assert_eq!(found, [("E0703", ".tran".to_owned())]);
}

#[test]
fn an_empty_netlist_is_an_error() {
    for text in ["", "title", "title\n* nothing\n.end\n"] {
        let loaded = load(PathBuf::from("x.cir"), text.to_owned(), &[]);
        assert!(loaded.deck.is_none());
        assert_eq!(loaded.diagnostics[0].code, "E0616");
    }
}

/// Pieces of statements for the test below.
const WORDS: [&str; 64] = [
    "R1",
    "C2",
    "L1",
    "L2",
    "K1",
    "V1",
    "I1",
    "E1",
    "F1",
    "G1",
    "H1",
    "B1",
    "D1",
    "Q1",
    "J1",
    "M1",
    "S1",
    "W1",
    "X1",
    "X2",
    ".subckt",
    ".ends",
    ".param",
    ".func",
    ".model",
    ".if",
    ".else",
    ".endif",
    ".ic",
    ".dc",
    ".tran",
    ".step",
    ".save",
    ".options",
    ".noise",
    "a",
    "b",
    "0",
    "s",
    "dm",
    "d",
    "npn",
    "p",
    "p=1",
    "p={q+1}",
    "q={p}",
    "f(x)",
    "{x*p}",
    "poly(1)",
    "poly",
    "table",
    "value",
    "pulse(0 1)",
    "pwl",
    "m=2",
    "param",
    "list",
    "v(a)",
    "i(v1)",
    "v={v(a,b)}",
    "=",
    "(",
    "{1/0}",
    "1k",
];

/// Random statements, some of which are meaningful, must never cause a panic,
/// an endless loop or a diagnostic outside the text.
#[test]
fn nonsense_is_only_ever_an_error() {
    let mut state = 1u32;
    let mut random = |below: usize| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 16) as usize % below
    };
    for _ in 0..3000 {
        let mut text = "title\n".to_owned();
        for _ in 0..1 + random(12) {
            for _ in 0..1 + random(7) {
                text.push_str(WORDS[random(WORDS.len())]);
                text.push(' ');
            }
            text.push('\n');
        }
        let loaded = load(PathBuf::from("/nowhere/x.cir"), text.clone(), &[]);
        let failed =
            loaded.diagnostics.iter().any(|found| found.severity == ohmic_base::Severity::Error);
        assert_eq!(loaded.deck.is_none(), failed, "{text}\n{:?}", loaded.diagnostics);
        for found in &loaded.diagnostics {
            assert!(text.get(found.span.start as usize..found.span.end as usize).is_some());
        }
    }
}

#[test]
fn every_element_that_the_models_reject_is_reported() {
    let text = "title\nV1 a 0 1\nM1 a a 0 0 mm\nM2 a a 0 0 mm\nR1 a 0 1\nD1 a 0 dd\n\
                .model mm nmos bogus=1\n.model dd d bogus=2\n";
    let loaded = load(PathBuf::from("x.cir"), text.to_owned(), &[]);
    let marked: Vec<_> = loaded
        .diagnostics
        .iter()
        .map(|found| (found.code, &text[found.span.start as usize..found.span.end as usize]))
        .collect();
    // `m2` has the same problem as `m1`.
    assert_eq!(marked, [("E0614", "M1 a a 0 0 mm"), ("E0614", "D1 a 0 dd")]);
}

#[test]
fn a_rejected_transistor_does_not_blame_the_coils() {
    let found = |model: &str| -> Vec<(&str, String)> {
        let text = format!(
            "title\nK1 L1 L2 0.9\nL1 a 0 1m\nL2 b 0 1m\nR1 b 0 1\nV1 a 0 1\nQ1 a a 0 q\n\
             .model q npn({model})\n"
        );
        let loaded = load(PathBuf::from("x.cir"), text.clone(), &[]);
        let marked = |span: Span| text[span.start as usize..span.end as usize].to_owned();
        loaded.diagnostics.iter().map(|found| (found.code, marked(found.span))).collect()
    };
    assert_eq!(found("bogus=1"), [("E0614", "Q1 a a 0 q".to_owned())]);
    // What the data sheet of a transistor says has no effect.
    let ignored = ["bvcbo", "bvbe"].map(|name| ("W0601", name.to_owned()));
    assert_eq!(found("bvcbo=50 bvbe=5"), ignored);
}

#[test]
fn ratings_and_data_sheet_entries_are_warnings_where_they_stand() {
    let text = "title\nV1 a 0 1\nX1 a sub\nX2 a sub\nC1 a 0 1n bv_max=16\n.subckt sub a\n\
                D1 a 0 dx\n.model dx d(is=1e-14 mfg=OnSemi rth0=3 bv_max=60)\n.ends\n\
                .model unused npn vce_max=40\n";
    let load = |text: &str| load(PathBuf::from("/nowhere/test.cir"), text.to_owned(), &[]);
    let loaded = load(text);
    assert!(loaded.deck.is_some());
    let marked = |d: &Diagnostic| &text[d.span.start as usize..d.span.end as usize];
    let found: Vec<_> = loaded.diagnostics.iter().map(|d| (d.code, marked(d).trim())).collect();
    let expected = ["C1 a 0 1n bv_max=16", "mfg", "rth0", "bv_max"].map(|text| ("W0601", text));
    assert_eq!(found, expected);
    // An unknown name stays an error, and the warnings stay beside it.
    let loaded = load(&text.replace("is=1e-14", "bogus=1"));
    assert!(loaded.deck.is_none());
    let codes: Vec<_> = loaded.diagnostics.iter().map(|d| d.code).collect();
    assert!(codes.contains(&"E0614") && codes.contains(&"W0601"), "{codes:?}");
}

#[test]
fn steps_that_would_mislead_are_reported() {
    let coupled = "L1 a 0 1u\nL2 b 0 1u\nK1 L1 L2 0.5\nR1 a b 1\n.step L1 1u 2u 1u";
    assert_eq!(problems(coupled), [("E0610", "L1".to_owned())]);
    let waveform = "V1 a 0 sin(0 1 1k)\nR1 a 0 1\n.step V1 1 2 1";
    assert_eq!(problems(waveform), [("W0701", "V1".to_owned())]);
}

#[test]
fn periodic_statements() {
    for (text, code, marked) in [
        (".pss 1k 1m a 64", code::BAD_COMMAND, ".pss"),
        (".pss 1k 1m a 64 6 5 1m 3", code::BAD_COMMAND, ".pss"),
        (".pss 0 1m a 64 6", code::BAD_VALUE, "0"),
        (".pss 1k -1m a 64 6", code::BAD_VALUE, "-1m"),
        (".pss 1k 1m a 64 1", code::BAD_VALUE, "1"),
        (".pss 1k 1m 0 64 6", code::BAD_VALUE, "0"),
        (".pss 1k 1m r9#branch 64 6", code::BAD_REFERENCE, "r9#branch"),
        (".hb 1k", code::BAD_COMMAND, ".hb"),
        (".hb 1k 2.5", code::BAD_VALUE, "2.5"),
        (".hb 1k 5 f3=2k", code::BAD_COMMAND, ".hb"),
        (".hb 1k 5 f2=3.3k F2=4.4k", code::BAD_COMMAND, "F2"),
        ("V9 a 0 trnoise(1 1u 0 0)\n.pss 1k 1m a 64 6", code::UNSUPPORTED_COMMAND, ".pss"),
        ("V9 a 0 trrandom(1 1u)\n.tran 1u 1m\n.hb 1k 5", code::UNSUPPORTED_COMMAND, ".hb"),
        (".hb 1k 5 order=3", code::BAD_VALUE, "1k 5 order=3"),
        (".hb 1k 5 f2=2.1k osc=a", code::UNSUPPORTED_COMMAND, "1k 5 f2=2.1k osc=a"),
    ] {
        check(text, code, marked);
    }
}

/// ngspice takes the last value without a word.
#[test]
fn a_parameter_given_twice_is_reported_everywhere() {
    for (text, marked) in [
        ("R2 a 0 1 tc1=1m tc1=2m", "tc1"),
        ("R2 a 0 tc1=1m r=1 r=2", "r"),
        ("D1 a 0 dm area=1 m=2 area=3", "area"),
        ("X1 a 0 sub w=2 w=3", "w"),
        ("X1 a 0 sub m=2 m=3", "m"),
        ("D1 a 0 dn\n.model dn d(is=1f is=2f)", "is"),
        ("V2 b 0 pwl(0 0 1 1) td=1 td=2\nR2 b 0 1", "td"),
        (".options reltol=1e-4 reltol=1e-5", "reltol"),
        ("A1 a b am\nR2 b 0 1\n.model am gain(gain=1 gain=2)", "gain"),
        (".ic v(b)=1 v(b)=2\nR2 b 0 1\n.tran 1n 2n", "b"),
        (".nodeset v(b)=1\n.nodeset v(b)=2\nR2 b 0 1", "b"),
    ] {
        check(text, "W0604", marked);
    }
    let compiled = compile("V1 a 0 1\nR1 a 0 5 tc1=1 m=2 m=3 tc1=4");
    assert_eq!(show(&compiled.spec("r1").params), "m=3 tc1=4");
    // Two values for one node would act together.
    let compiled = compile("R1 b 0 1\n.ic v(b)=1 v(b)=2\n.nodeset v(b)=3\n.nodeset v(b)=4");
    let b = compiled.node("b");
    let requests = compiled.elaborator.requests;
    assert_eq!(requests.initial_conditions, [(b, 2.0)]);
    assert_eq!(requests.nodesets, [(b, 4.0)]);
}

/// The places of the nodes in all copies are the same.
#[test]
fn nodes_with_numbers_that_are_analog_too_are_reported_in_order() {
    let copies: String = (0..12).map(|k| format!("X{k} a s\n")).collect();
    let text = format!(
        "V1 a 0 1\nA0 [a] [d] ad\n.model ad adc_bridge\n.global d\n{copies}.subckt s a\n\
         A1 d null q convert\nA2 d null r convert\n.model convert d_to_real\nR1 q 0 1\n\
         R2 r 0 1\n.ends"
    );
    let found: Vec<_> = compile(&text).diagnostics.into_iter().map(|one| one.message).collect();
    let names = ["q", "r"].map(|node| (0..12).map(move |k| format!("x{k}.{node}")));
    let expected = names.into_iter().flatten();
    let expected: Vec<_> = expected
        .map(|name| format!("the node `{name}` is digital here but analog elsewhere"))
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn nodes_that_only_ports_name_are_held() {
    let compiled = compile("V1 a 0 1\nX1 a b s\nX2 a c s\n.subckt s p q\nR1 p 0 1\n.ends");
    let messages: Vec<_> = compiled.diagnostics.iter().map(|one| &one.message[..]).collect();
    assert_eq!(messages, ["no element is connected to `b`, `c`, so they stay at 0 V"]);
    // A name that only a source reads is still a mistake.
    let found =
        problems("V1 a 0 1\nX1 a b s\nE1 c 0 b 0 1\nR1 c 0 1\n.subckt s p q\nR1 p 0 1\n.ends");
    assert_eq!(found, [("E0615", "b".to_owned())]);
}

/// Magic writes capacitors of `0.00fF`, some of them at nodes that nothing else reaches.
#[test]
fn nodes_with_empty_capacitors_only_are_held() {
    let warnings = |text: &str| -> Vec<_> {
        compile(text).diagnostics.into_iter().map(|one| one.message).collect()
    };
    let text = "V1 a 0 1\nR1 a 0 1\nC1 a b 0.00fF\nC2 b c 0.00fF\nC3 c d 1f\nC4 e 0 1f";
    assert_eq!(warnings(text), ["only capacitors of 0 F are connected to `b`, so it stays at 0 V"]);
    let text = "V1 a 0 1\nC1 a b 0\nR1 b 0 1\nC2 b 0 0\n.print tran v(b)\n.tran 1n 1n";
    assert!(warnings(text).is_empty());
    // Such a node exists for a statement that reads it.
    let text = "V1 a 0 1\nC1 a b 0\nB1 c 0 V=v(b)\nR1 c 0 1\n.print tran v(b)\n.tran 1n 1n";
    assert_eq!(warnings(text).len(), 1);
}

/// ngspice has 0 for these in `.ac`. The quantities of a diode are what it has, too.
#[test]
fn a_value_at_rest_is_no_small_signal() {
    let found = |statements: &str| {
        let elements = "V1 a 0 dc 1 ac 1\nR1 a b 1k\nC1 b 0 1n\nD1 b 0 dm\n.model dm d";
        let text = format!("title\n{elements}\n{statements}\n");
        let loaded = load(PathBuf::from("x.cir"), text.clone(), &[]);
        assert!(loaded.deck.is_some(), "{statements}: {:?}", loaded.diagnostics);
        let marked = |span: Span| text[span.start as usize..span.end as usize].to_owned();
        loaded.diagnostics.iter().map(|one| (one.code, marked(one.span))).collect::<Vec<_>>()
    };
    let warned = |marked: &str| vec![("W0710", marked.to_owned())];
    assert_eq!(found(".ac lin 1 1 1\n.save v(b) @r1[i] @c1[v]"), warned("@r1[i]"));
    assert_eq!(found(".ac lin 1 1 1\n.print ac @v1[p]"), warned("@v1[p]"));
    assert_eq!(found(".noise v(b) v1 lin 1 1 1\n.save @r1[i]"), warned("@r1[i]"));
    assert_eq!(found(".disto lin 1 1 1\n.save @c1[q]"), warned("@c1[q]"));
    // Each analysis counts, not only the first one.
    let both = ".ac lin 1 1 1\n.noise v(b) v1 lin 1 1 1\n.print ac v(b)\n.print noise @r1[i]";
    assert_eq!(found(both), warned("@r1[i]"));
    let right = [
        ".ac lin 1 1 1\n.save @d1[id] @r1[r] i(r1)",
        ".ac lin 1 1 1\n.option savecurrents",
        ".tran 1 2\n.save @r1[i]",
        ".ac lin 1 1 1\n.tran 1 2\n.print tran @r1[i]",
    ];
    right.into_iter().for_each(|statements| assert_eq!(found(statements), [], "{statements}"));
}
