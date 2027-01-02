//! Netlists in the dialects of HSPICE, `PSpice` and `LTspice`. Every row of
//! the table in `docs/guide/dialects.md` has a test here or in `ohmic-syntax`.

use std::fs;

use Dialect::{Hspice, Ltspice, Ngspice, Pspice};

use super::files::Folder;
use super::*;
use crate::elaborate::Draft;
use ohmic_device::{AnalysisSpec, DcSweep, ElementKind, Waveform};

fn compile_as(dialect: Dialect, body: &str) -> Compiled {
    let context = LoadContext { dialect: Some(dialect), ..LoadContext::default() };
    compile_in(body, &[], &context)
}

fn clean_as(dialect: Dialect, body: &str) -> Compiled {
    let compiled = compile_as(dialect, body);
    assert!(compiled.diagnostics.is_empty(), "{body}\n{:#?}", compiled.diagnostics);
    compiled
}

fn codes_as(dialect: Dialect, body: &str) -> Vec<&'static str> {
    compile_as(dialect, body).diagnostics.iter().map(|found| found.code).collect()
}

#[test]
fn the_netlist_or_the_caller_chooses_the_dialect() {
    let body = "R1 a 0 {pwr(-2, 2)}\n.options reltol=1e-4 dialect=PSpice ; yes";
    assert_eq!(clean(body).ohms("r1"), 4.0);
    // The caller wins, and says so.
    let compiled = compile_as(Hspice, body);
    assert_eq!((compiled.ohms("r1"), compiled.problems()[0].0), (-4.0, "W0703"));
    for line in ["dialect=basic", "dialect", "dialect=", "reltol=1e-4\n+ dialect=ltspice"] {
        let found = compile(&format!("R1 a 0 1\n.options {line}")).diagnostics;
        assert!(found.iter().any(|found| found.code.starts_with('E')), "{line}");
    }
    assert_eq!(clean("R1 a 0 1\n.param my_dialect=3").ohms("r1"), 1.0);
    for (name, expected) in [("ngspice-hs", -8.0), ("hspice", -8.0), ("ngspice", 8.0)] {
        let body = format!("R1 a 0 {{(-2)**3}}\n.options dialect={name}");
        assert_eq!(clean(&body).ohms("r1"), expected, "{name}");
    }
}

#[test]
fn numbers_have_the_suffixes_of_their_program() {
    for (dialect, text, expected) in [
        (Ngspice, "2x", 2.0),
        (Hspice, "2x", 2e6),
        (Pspice, "5A", 5.0),
        (Ltspice, "4k7", 4700.0),
        (Ltspice, "{2*4k7}", 9400.0),
        (Pspice, "1MEG", 1e6),
        (Pspice, "1mil", 25.4e-6),
        (Ltspice, "3\u{b5}", 3e-6),
    ] {
        let ohms = clean_as(dialect, &format!("R1 a 0 {text}")).ohms("r1");
        assert!((ohms / expected - 1.0).abs() < 1e-12, "{dialect} {text}: {ohms}");
    }
}

#[test]
fn whole_libraries_are_read_with_lib() {
    let library = "R9 z 0 1\n.model dx d\n.subckt part a\nR1 a 0 1\n.ends\n";
    let folder = Folder::new(&[("models/part.lib", library)]);
    for name in ["models/part.lib", "\"models\\part.lib\""] {
        let main = format!(".lib {name}");
        let (cards, problems, _) = folder.read_as(Some(Pspice), &main);
        assert_eq!((cards.len(), problems.len()), (5, 0), "{name}");
        let (cards, problems, _) = folder.read_as(Some(Ltspice), &main);
        assert_eq!(cards, [".model dx d", ".subckt part a", "R1 a 0 1", ".ends"]);
        assert_eq!(problems[0].code, "W0401");
        assert!(folder.read_as(None, &main).1.iter().any(|found| found.code == "E0405"));
    }
    // Files with sections keep them.
    let folder = Folder::new(&[("a.lib", ".lib tt\n.param x=1\n.endl\n")]);
    let (cards, problems, _) = folder.read_as(Some(Ltspice), ".lib a.lib tt");
    assert_eq!((cards, problems.len()), (vec![".param x=1".to_owned()], 0));
}

#[test]
fn files_may_be_in_latin_1_or_utf_16() {
    let folder = Folder::new(&[]);
    fs::create_dir_all(folder.path()).unwrap();
    let text = "C1 a 0 3\u{b5}F\n";
    let latin: Vec<u8> = text.chars().map(|c| c as u8).collect();
    let wide = |bytes: fn(u16) -> [u8; 2]| -> Vec<u8> {
        std::iter::once(0xfeff).chain(text.encode_utf16()).flat_map(bytes).collect()
    };
    let ended = [text.as_bytes(), &[0x1a]].concat();
    for bytes in [ended, latin, wide(u16::to_le_bytes), wide(u16::to_be_bytes), text.into()] {
        fs::write(folder.path().join("part.inc"), bytes).unwrap();
        let (cards, problems, _) = folder.read_as(None, ".include part.inc");
        assert_eq!((cards, problems.len()), (vec!["C1 a 0 3\u{b5}F".to_owned()], 0));
    }
}

#[test]
fn models_can_be_derived_from_others() {
    let compiled = clean_as(
        Pspice,
        "Q1 a b c Q1\nQ2 a b c Q2\nQ3 a b c Q3\nQ4 a b c Q4
         .model Q2 AKO:Q1 NPN(BF=50)\n.model Q1 NPN(IS=1f BF=100 VAF=80)
         .model Q3 AKO:Q2 (VAF=20)\n.model Q4 NPN(AKO:Q3 RB=5)",
    );
    let cards = ["q1", "q2", "q3", "q4"].map(|name| compiled.spec(name).model.clone().unwrap());
    assert!(cards.iter().all(|card| card.kind == "npn"));
    assert_eq!(show(&cards[1].params), "is=0.000000000000001 bf=50 vaf=80");
    assert_eq!(show(&cards[3].params), "is=0.000000000000001 bf=50 vaf=20 rb=5");
    for (models, expected) in [
        (".model A AKO:B D\n.model B AKO:A D", "E0606"),
        (".model A AKO:C D", "E0606"),
        (".model A AKO:B D\n.model B NPN", "E0607"),
    ] {
        assert_eq!(codes_as(Pspice, &format!("D1 a 0 A\n{models}")), [expected], "{models}");
    }
}

#[test]
fn tolerances_of_models_are_left_out_with_a_warning() {
    let model = ".model D1 D(IS=1f DEV=5% LOT 10% RS=2 DEV/GAUSS 1% TT={2n} LOT/UNIFORM=3%)";
    for dialect in [Pspice, Ltspice] {
        let compiled = compile_as(dialect, &format!("D1 a 0 D1\n{model}"));
        assert_eq!(compiled.problems(), [("W0601", "DEV".to_owned())]);
        let card = compiled.spec("d1").model.clone().unwrap();
        assert_eq!(show(&card.params), "is=0.000000000000001 rs=2 tt=0.000000002");
    }
    // In ngspice they are parameters that no model has.
    let compiled = compile_as(Ngspice, &format!("D1 a 0 D1\n{model}"));
    let card = compiled.spec("d1").model.clone();
    assert!(card.is_none_or(|card| card.params.get("lot").is_some()));
}

#[test]
fn models_set_temperatures() {
    let compiled = clean_as(
        Pspice,
        "R1 a 0 quiet 1k\nD1 a 0 hot\nD2 a 0 warm\nD3 a 0 near temp=5\nD4 a 0 near
         .model quiet RES(R=1 T_ABS=-273.15)\n.model hot D(T_ABS=100 T_MEASURED=25)
         .model warm AKO:hot D(T_REL_LOCAL=10)\n.model near D(T_REL_GLOBAL=3)",
    );
    for (name, params) in [
        ("r1", "scale=1 noisy=0"),
        ("d1", "temp=100"),
        ("d2", "temp=110"),
        ("d3", "temp=5"),
        ("d4", "dtemp=3"),
    ] {
        assert_eq!(show(&compiled.spec(name).params), params, "{name}");
    }
    assert_eq!(show(&compiled.spec("d1").model.clone().unwrap().params), "tnom=25");
    let alone = "D1 a 0 m\n.model m D(T_REL_LOCAL=3)";
    assert_eq!(codes_as(Pspice, alone), ["E0605"]);
}

#[test]
fn a_negative_hysteresis_makes_a_smooth_switch_in_ltspice() {
    let body = "R1 c 0 1\nS1 a 0 c 0 m\n.model m SW(Ron=2 Vt=1 Vh=-0.25)";
    let card = clean_as(Ltspice, body).spec("s1").model.clone().unwrap();
    assert_eq!(
        (&*card.kind, &*show(&card.params)),
        ("vswitch", "roff=1000000000000 voff=0.75 von=1.25 ron=2")
    );
    assert_eq!(clean_as(Ngspice, body).spec("s1").model.clone().unwrap().kind, "sw");
}

/// The names, nodes and parameters of all elements.
fn elements(compiled: &Compiled) -> Vec<String> {
    let name = |node: &Unknown| compiled.elaborator.layout.name(*node);
    let show = |draft: &Draft| {
        let nodes: Vec<_> = draft.spec.terminals.iter().map(name).collect();
        let params = show(&draft.spec.params);
        format!("{} {} {params}", draft.spec.name, nodes.join(" ")).trim_end().to_owned()
    };
    compiled.elaborator.drafts.iter().map(show).collect()
}

#[test]
fn parts_of_ltspice_have_parasitics() {
    let compiled = clean_as(
        Ltspice,
        "C1 a b 1u Rser=1m Lser=2n RLshunt=3 Rpar=4Meg Cpar=5p m=2\nL1 a b 1m Rser=0 Rpar=1k
         V1 a 0 5 Rser=0.1 Cpar=1n\nB1 b 0 I=V(a) Rpar=10\nR1 b 0 1",
    );
    assert_eq!(
        elements(&compiled),
        [
            "c1#rser a c1#rser m=2",
            "c1#lser c1#lser b m=2",
            "c1#rlshunt c1#lser b m=2",
            "c1#rpar a b m=2",
            "c1#cpar a b m=2",
            "c1 c1#rser c1#lser m=2",
            "l1#rpar a b",
            "l1 a b",
            "v1#rser a v1#rser",
            "v1#cpar a 0",
            "v1 v1#rser 0",
            "b1#rpar b 0",
            "b1 b 0",
            "r1 b 0",
        ]
    );
    for (body, code) in [
        ("C1 a 0 1u Rser=-1", "E0605"),
        ("L1 a 0 1u Rpar=0", "E0605"),
        ("L1 a 0 1u Lser=1n", "E0603"),
        ("L1 a 0 Hc=16 Bs=0.44 Br=0.1 A=1u Lm=1m Lg=0 N=10", "E0613"),
    ] {
        assert_eq!(codes_as(Ltspice, body), [code], "{body}");
    }
    assert_eq!(codes_as(Ngspice, "C1 a 0 1u Rser=1"), ["E0603"]);
    let varying = clean_as(Ltspice, "R1 a 0 R=1k*(1+V(a)) tc1=1m");
    assert!(matches!(varying.spec("r1").kind, ElementKind::BehavioralCurrent(_)));
}

#[test]
fn descriptions_of_parts_give_a_warning() {
    let body =
        "C1 a 0 1u V=25 Irms=2 mfg=\"KEMET\" pn=\"C1210 X\" type=\"X5R\"\nR1 a 0 1k tol=1 pwr=0.1";
    let compiled = compile_as(Ltspice, body);
    let problems = compiled.problems();
    assert_eq!(problems.len(), 7);
    assert!(problems.iter().all(|(code, _)| *code == "W0601"), "{problems:?}");
}

#[test]
fn values_in_passive_models_are_factors_in_pspice() {
    let body = "R1 a 0 rm 1k\nR2 a 0 1k\n.model rm RES(R=2)";
    let scale = |dialect| clean_as(dialect, body).spec("r1").params.number("scale");
    assert_eq!((scale(Pspice), scale(Ngspice)), (Some(2.0), None));
    let body = "C1 a 0 cm 1u\nR1 a 0 1\nL1 a 0 lm 1u\n.model cm CAP(C=3)\n.model lm IND(L=4)";
    let compiled = clean_as(Pspice, body);
    let scale = |name: &str| compiled.spec(name).params.number("scale");
    assert_eq!((scale("c1"), scale("l1")), (Some(3.0), Some(4.0)));
}

#[test]
fn ideal_diodes_are_sources() {
    let model = |params: &str| format!("D1 a 0 m\n.model m D({params})");
    let compiled = clean_as(Ltspice, &model("Ron=0.1 Roff=1k Vfwd=0.5 epsilon=0.2 Iave=3"));
    assert!(matches!(compiled.spec("d1").kind, ElementKind::BehavioralCurrent(_)));
    assert!(matches!(clean_as(Ltspice, &model("Is=1f")).spec("d1").kind, ElementKind::Diode));
    for (params, code) in [("Ron=0", "E0605"), ("Vfwd=1 Ilimit=3", "E0603")] {
        assert_eq!(codes_as(Ltspice, &model(params)), [code], "{params}");
    }
}

#[test]
fn transient_analyses_have_the_forms_of_their_program() {
    let times = |dialect, text: &str| {
        let compiled = clean_as(dialect, &format!("R1 a 0 1\n{text}"));
        let AnalysisSpec::Tran { step, stop, uic, .. } = compiled.elaborator.requests.analyses[0]
        else {
            panic!("{text}")
        };
        (step, stop, uic)
    };
    assert_eq!(times(Ltspice, ".tran 2"), (0.002, 2.0, false));
    assert_eq!(times(Ltspice, ".tran 0 2 0 1m uic"), (0.001, 2.0, true));
    assert_eq!(times(Pspice, ".TRAN 1m 2 SKIPBP"), (0.001, 2.0, true));
    let compiled = compile_as(Pspice, "R1 a 0 1\n.TRAN/OP 1m 2");
    assert_eq!(compiled.problems(), [("W0105", ".TRAN/OP".to_owned())]);
    assert_eq!(compiled.elaborator.requests.analyses.len(), 1);
    assert_eq!(codes_as(Ngspice, "R1 a 0 1\n.tran 2"), ["E0703"]);
    assert_eq!(codes_as(Hspice, "R1 a 0 1\n.tran 1n 2n sweep x 1 2 1"), ["E0610"]);
}

#[test]
fn analyses_of_hspice_have_sweeps_of_their_own() {
    let sweeps = |text: &str| {
        let body = "V1 a 0 1\nR1 a 0 'r'\nC1 a 0 'c'\n.param r=1 c=1p";
        let deck = clean_as(Hspice, &format!("{body}\n{text}")).elaborator;
        let sweeps = deck.requests.sweeps.into_iter().map(|sweep| {
            let names: Vec<_> = sweep.targets.iter().map(ToString::to_string).collect();
            (names.join(" "), sweep.rows, sweep.analyses)
        });
        (deck.requests.analyses.len(), sweeps.collect::<Vec<_>>())
    };
    let of = |name: &str, values: &[f64]| {
        (1, vec![(name.to_owned(), values.iter().map(|value| vec![*value]).collect(), vec![0])])
    };
    for (text, name, values) in [
        ("r 1 3 1", "r", &[1.0, 2.0, 3.0][..]),
        ("r start=1 stop=2 step=1", "r", &[1.0, 2.0]),
        ("r lin 3 1 5", "r", &[1.0, 3.0, 5.0]),
        ("r dec 1 1 100", "r", &[1.0, 10.0, 100.0]),
        ("r oct 1 1 4", "r", &[1.0, 2.0, 4.0]),
        ("r poi 2 7 5", "r", &[7.0, 5.0]),
        ("temp -40 125 165", "temper", &[-40.0, 125.0]),
        ("v1 0 1 1", "v1", &[0.0, 1.0]),
    ] {
        assert_eq!(sweeps(&format!(".tran 1n 2n sweep {text}")), of(name, values), "{text}");
    }
    // The table may come later, its rows end anywhere, and its points are shared.
    let table = ".data d r c\n1 1p 2\n+ 2p\n.enddata";
    let rows = vec![vec![1.0, 1e-12], vec![2.0, 2e-12]];
    let text = format!(".op\n.tran 1n 2n sweep data=d\n{table}\n.ac dec 1 1 10 SWEEP DATA = d");
    assert_eq!(sweeps(&text), (3, vec![("r c".to_owned(), rows.clone(), vec![1, 2])]));
    assert_eq!(
        sweeps(&format!("{table}\n.dc data=d")),
        (1, vec![("r c".to_owned(), rows, vec![0])])
    );
    let nested = sweeps(&format!("{table}\n.dc data=d sweep temp 0 100 100")).1;
    assert_eq!(nested[0].0, "r c temper");
    assert_eq!(nested[0].1[1..3], [vec![2.0, 2e-12, 0.0], vec![1.0, 1e-12, 100.0]]);
}

#[test]
fn mistakes_in_tables_and_sweeps_are_reported() {
    for (text, code) in [
        (".data d r c\n1 2 3\n.enddata", "E0605"),
        (".data d r\n.enddata", "E0703"),
        (".data d\n1 2\n.enddata", "E0703"),
        (".data d r r\n1 2\n.enddata", "E0703"),
        (".data d x\n1 2\n.enddata", "E0203"),
        (".data d r\n1\n.enddata\n.data d r\n1\n.enddata", "E0502"),
        (".data d temp\n-300\n.enddata", "E0605"),
        (".data d r\n1", "E0108"),
        (".tran 1n 2n sweep data=d", "E0610"),
        (".tran 1n 2n sweep", "E0703"),
        (".tran 1n 2n sweep r 1 2", "E0703"),
        (".tran 1n 2n sweep r 1 2 3 4", "E0703"),
        (".tran 1n 2n sweep r poi 3 1 2", "E0703"),
        (".tran 1n 2n sweep r 1 2 -1", "E0605"),
        (".tran 1n 2n sweep r lin 1 1 2", "E0605"),
        (".tran 1n 2n sweep r 1 2 1\n.step param r 1 2 1", "E0703"),
        (".temp 0 50\n.tran 1n 2n sweep temp 1 2 1", "E0703"),
        (".op sweep r 1 2 1", "E0613"),
    ] {
        let text = format!("R1 a 0 'r'\n.param r=1 c=1\n{text}");
        assert_eq!(codes_as(Hspice, &text), [code], "{text}");
    }
}

#[test]
fn four_takes_a_number_of_harmonics() {
    let four = |dialect, text: &str| {
        let deck = clean_as(dialect, &format!("V1 a 0 1\n.tran 1u 1m\n{text}")).elaborator;
        let found = deck.requests.fourier[0].clone();
        (found.harmonics, found.periods, found.signals.join(" "))
    };
    for dialect in [Pspice, Ltspice] {
        assert_eq!(four(dialect, ".FOUR 60k 20 V(a) I(V1)"), (Some(20), None, "v(a) i(v1)".into()));
        assert_eq!(four(dialect, ".FOUR 60k V(a)"), (None, None, "v(a)".into()));
    }
    assert_eq!(four(Ltspice, ".four 60k 5 3 V(a)"), (Some(5), Some(3), "v(a)".into()));
    for (dialect, text) in [
        (Pspice, ".four 60k 0 V(a)"),
        (Pspice, ".four 60k 2.5 V(a)"),
        (Ltspice, ".four 60k 9 -1 V(a)"),
    ] {
        let text = format!("V1 a 0 1\n.tran 1u 1m\n{text}");
        assert_eq!(codes_as(dialect, &text), ["E0605"], "{text}");
    }
    assert_eq!(codes_as(Pspice, "V1 a 0 1\n.tran 1u 1m\n.four 60k 20"), ["E0703"]);
}

#[test]
fn noise_takes_the_frequencies_of_ac() {
    let body = "V1 a 0 AC 1\nR1 a b 1k\nR2 b 0 1k\n.param r=1";
    let own = |text: &str| {
        let deck = clean_as(Ngspice, &format!("{body}\n{text}")).elaborator;
        deck.requests.analyses.last().cloned()
    };
    let expected = own(".noise v(b) v1 dec 10 1 1k");
    for dialect in [Pspice, Hspice] {
        for text in [".AC DEC 10 1 1k\n.NOISE V(b) V1", ".NOISE V(b) V1 dec 10 1 1k"] {
            let deck = clean_as(dialect, &format!("{body}\n{text}")).elaborator;
            assert_eq!(deck.requests.analyses.last().cloned(), expected, "{text}");
        }
        // The analysis may stand first. The last number thins out a listing, but
        // no results.
        let text = format!("{body}\n.NOISE V(b) V1 10\n.AC DEC 10 1 1k");
        let deck = clean_as(dialect, &text).elaborator;
        assert_eq!(deck.requests.analyses.first().cloned(), own(".noise v(b) v1 dec 10 1 1k 1"));
        assert_eq!(codes_as(dialect, &format!("{body}\n.NOISE V(b) V1 10")), ["E0703"]);
    }
    assert_eq!(codes_as(Ngspice, &format!("{body}\n.ac dec 1 1 10\n.noise v(b) v1")), ["E0703"]);
    let swept = format!("{body}\n.noise v(b) v1\n.ac dec 10 1 1k sweep r 1 2 1");
    assert_eq!(clean_as(Hspice, &swept).elaborator.requests.sweeps[0].analyses, [0, 1]);
}

#[test]
fn temperatures_make_a_sweep() {
    for dialect in [Hspice, Pspice, Ltspice] {
        let deck = clean_as(dialect, "R1 a 0 1\n.temp -40 25 125").elaborator;
        assert_eq!(deck.requests.steps[0].values, [-40.0, 25.0, 125.0]);
        assert_eq!(deck.requests.steps[0].target.to_string(), "temper");
        assert!((deck.options.temperature - 233.15).abs() < 1e-9);
    }
    // ngspice stays at 27 degrees, even beside another temperature.
    let list = compile_as(Ngspice, "R1 a 0 1\n.options temp=60\n.temp -40 25");
    assert_eq!(list.diagnostics[0].code, "W0701");
    assert_eq!(codes_as(Pspice, "R1 a 0 1\n.temp 1 2\n.step temp 1 2 1"), ["E0703"]);
    // A parameter of this name would not heat the devices.
    assert_eq!(codes_as(Ltspice, "R1 a 0 1\n.param temp=50"), ["E0504"]);
    assert!(codes_as(Ngspice, "R1 a 0 1\n.param temp=50").is_empty());
}

#[test]
fn sweeps_may_name_their_spacing_in_pspice() {
    for text in [".DC LIN V1 0 5 1", ".DC V1 LIN 0 5 1", ".DC V1 0 5 1"] {
        let deck = clean_as(Pspice, &format!("V1 a 0 1\n{text}")).elaborator;
        let sweep = DcSweep { target: "v1".to_owned(), start: 0.0, stop: 5.0, step: 1.0 };
        assert_eq!(deck.requests.analyses, [AnalysisSpec::Dc(vec![sweep])], "{text}");
    }
    for text in [".DC V1 LIST 1 2", ".DC DEC V1 1 2 3", ".DC PARAM x 1 2 1"] {
        assert_eq!(codes_as(Pspice, &format!("V1 a 0 1\n{text}")), ["E0613"], "{text}");
    }
}

#[test]
fn sources_of_hspice_have_kinds_and_limits() {
    let body = "R1 a b 1\nV1 b 0 1\nE1 c 0 VCVS a b 3\nF1 c 0 CCCS V1 3\nG1 c 0 VCCS a b 3 MAX=5
                H1 d 0 CCVS V1 2 MIN=-1 MAX=1\nE2 e 0 VOL='v(a)*2' MAX=1";
    let compiled = clean_as(Hspice, body);
    let kind = |name: &str| compiled.spec(name).kind.clone();
    assert!(matches!(kind("e1"), ElementKind::Vcvs { gain: 3.0, .. }));
    assert!(matches!(kind("f1"), ElementKind::Cccs { gain: 3.0, .. }));
    assert!(matches!(kind("g1"), ElementKind::BehavioralCurrent(_)));
    assert!(matches!(kind("h1"), ElementKind::BehavioralVoltage(_)));
    assert!(matches!(kind("e2"), ElementKind::BehavioralVoltage(_)));
    for (source, code) in [
        ("E3 e 0 OPAMP a b", "E0613"),
        ("G3 e 0 VCR a b 3", "E0613"),
        ("E3 e 0 a b 1 MIN=2 MAX=1", "E0605"),
    ] {
        assert_eq!(codes_as(Hspice, &format!("R1 a b 1\nR2 a e 1\n{source}")), [code], "{source}");
    }
}

#[test]
fn hspice_lets_parameters_of_the_main_circuit_win() {
    let body = "X1 a part w=3\nX2 a part\n.param w=1\n.subckt part a w=2\nR1 a 0 {w}\n.ends\n.protect\n.unprotect";
    let ohms = |options: &str| {
        let compiled = clean_as(Hspice, &format!("{body}\n{options}"));
        [compiled.ohms("x1.r1"), compiled.ohms("x2.r1")]
    };
    assert_eq!(ohms(""), [1.0, 1.0]);
    assert_eq!(ohms(".option parhier=global"), [1.0, 1.0]);
    assert_eq!(ohms(".option parhier=local"), [3.0, 2.0]);
    assert_eq!(clean_as(Pspice, &body.replace(".protect\n.unprotect", "")).ohms("x1.r1"), 3.0);
    assert_eq!(codes_as(Hspice, "R1 a 0 1\n.option scalm=1u"), ["E0605"]);
    assert_eq!(codes_as(Pspice, "R1 a 0 1\n.alter\nR1 a 0 2"), ["E0702", "E0611"]);
}

#[test]
fn files_are_found_in_any_case() {
    let folder = Folder::new(&[("Part.LIB", "R1 a 0 1\n")]);
    let main = ".include part.lib";
    assert_eq!(folder.read_as(Some(Pspice), main).0, ["R1 a 0 1"]);
    // The file system of a Mac finds it in any case by itself.
    if !folder.path().join("part.lib").exists() {
        // ngspice does not find it, but some of its examples count on that.
        let (cards, diagnostics, _) = folder.read_as(None, main);
        assert_eq!((cards, diagnostics[0].code), (vec!["R1 a 0 1".to_owned()], "W0403"));
    }
}

#[test]
fn transistor_models_may_set_a_size() {
    let body = "M1 a b 0 0 m W=3u\nM2 a b 0 0 n\nR1 b 0 1
                .model m NMOS(L=2u W=4u)\n.model n AKO:m NMOS(W=5u)";
    let compiled = clean_as(Pspice, body);
    let sizes =
        ["m1", "m2"].map(|name| ["l", "w"].map(|size| compiled.spec(name).params.number(size)));
    assert_eq!(sizes, [[Some(2e-6), Some(3e-6)], [Some(2e-6), Some(5e-6)]]);
}

#[test]
fn expressions_of_pspice_read_gmin() {
    let body = "R1 a 0 {GMIN*1e12}\n.options gmin=2e-12";
    assert!((clean_as(Pspice, body).ohms("r1") - 2.0).abs() < 1e-12);
    assert_eq!(clean_as(Pspice, "R1 a 0 {gmin}\n.param gmin=3").ohms("r1"), 3.0);
    assert!(!codes_as(Ngspice, body).is_empty());
}

/// What a source with `laplace` accepts and refuses, and why.
#[test]
fn transfer_functions_are_checked() {
    for (dialect, form, code, message) in [
        (Pspice, "LAPLACE {V(a)} = {exp(s)}", "E0605", "before the input"),
        (Pspice, "LAPLACE {V(a)} = {exp(-s*s)}", "E0210", "ratio of polynomials"),
        (Pspice, "LAPLACE {V(a)} = {1-exp(-s)}", "E0210", "different delays"),
        (Pspice, "FREQ {V(a)} = (1k,0,0) (2k,0)", "E0602", "three numbers"),
        (Pspice, "FREQ {V(a)} = (2k,0,0) (1k,0,0)", "E0605", "must rise"),
        (Pspice, "FREQ {V(a)} = MAG (2k,-1,0)", "E0605", "not possible"),
        (Hspice, "FREQ a 0 1k 0 0 LEVEL=1", "W0601", "`level` has no effect"),
        (Pspice, "LAPLACE {V(a)} = {1/sqrt(s+1)}", "E0210", "ratio of polynomials"),
        (Pspice, "LAPLACE {V(a)} = {1/(1+s**1.5)}", "E0210", "ratio of polynomials"),
        (Pspice, "LAPLACE {V(a)} = {1/(1+s*time)}", "E0203", "time"),
        (Pspice, "LAPLACE {V(a)} = {1/(1+s*V(a))}", "E0208", "voltage"),
        (Pspice, "LAPLACE {V(a)} = {1/(s-s)}", "E0210", "divides by zero"),
        (Pspice, "LAPLACE {V(a)} = {1/(1+s)**101}", "E0210", "above 100"),
        (Pspice, "LAPLACE {V(a)} = {1u*s}", "E0605", "not proper"),
        (Pspice, "LAPLACE {V(a)} = {(1+s)^3/(1+s*2)^2}", "E0605", "degree 3"),
        (Pspice, "LAPLACE a 0 1 / 1 1", "E0605", "in braces"),
        (Ltspice, "a 0 Laplace=s", "E0605", "not proper"),
        (Ltspice, "a 0 Laplace=1/(1+s) nfft=1000", "W0601", "`nfft` has no effect"),
        (Hspice, "LAPLACE a 0 0 1 / 1", "E0605", "not proper"),
        (Hspice, "LAPLACE a 0 1 1", "E0602", "both sides"),
        (Hspice, "LAPLACE a 0 1 / 1 / 1", "E0605", "only one"),
        (Hspice, "LAPLACE a 0 1 / 0 0", "E0605", "divides by zero"),
        (Hspice, "LAPLACE a 0 1 / 1 1 MAX=1", "E0613", "limits"),
        (Hspice, "LAPLACE a 0 1 / 1 1 MAXF=1", "W0601", "`maxf` has no effect"),
        (Hspice, "LAPLACE a 0 1 / 1 1 TC1=1", "E0603", "tc1"),
        (Hspice, "POLE a 0 1 / 1 1", "E0602", "pairs"),
    ] {
        let compiled = compile_as(dialect, &format!("R1 a 0 1\nR2 b 0 1\nE1 b 0 {form}"));
        let [found] = &compiled.diagnostics[..] else {
            panic!("{form}: {:#?}", compiled.diagnostics)
        };
        assert_eq!(found.code, code, "{form}");
        assert!(found.message.contains(message), "{form}: {}", found.message);
    }
}

/// Outside a function of `s` the caret stays logical, and only HSPICE gives
/// `pole` a meaning.
#[test]
fn forms_of_transfer_functions_do_not_change_others() {
    let body = "V1 a 0 1\nR1 b 0 {2^0}\nE1 b 0 LAPLACE {V(a)^0} = {1/(1+s)^2}";
    assert_eq!(clean_as(Pspice, body).ohms("r1"), 1.0);
    let node = "V1 pole 0 1\nE1 b 0 pole 0 2\nR1 b 0 1";
    for dialect in [Ngspice, Pspice, Hspice] {
        clean_as(dialect, node);
    }
}

/// `Z` and `B` are other devices in `PSpice`, and `LTspice` has its IGBT, too.
#[test]
fn z_and_b_follow_the_dialect() {
    let igbt = ".model m NIGBT(AREA=2E-5)";
    let compiled = clean_as(Pspice, &format!("Z1 a b 0 m WB=91u KP=0.3\nR1 a b 1\n{igbt}"));
    let spec = compiled.spec("z1");
    assert!(matches!(spec.kind, ElementKind::Igbt) && spec.terminals.len() == 3);
    assert_eq!(spec.params.number("wb"), Some(91e-6));
    let compiled = clean_as(Ltspice, &format!("Z1 a b 0 m 1e-5 m=2 off\nR1 a b 1\n{igbt}"));
    let spec = compiled.spec("z1");
    assert!(matches!(spec.kind, ElementKind::Igbt));
    assert_eq!(spec.params.number("area"), Some(1e-5));
    let compiled = clean_as(Ltspice, "Z1 a b 0 m\nR1 a b 1\n.model m NMF(BETA=1m)");
    assert!(matches!(compiled.spec("z1").kind, ElementKind::Mesfet));

    let gasfet = "R1 a b 1\n.model m GASFET(VTO=-2)";
    let compiled = clean_as(Pspice, &format!("B1 a b 0 m 1.5\nB2 a b 0 m AREA=2\n{gasfet}"));
    for (name, area) in [("b1", 1.5), ("b2", 2.0)] {
        let spec = compiled.spec(name);
        assert!(matches!(spec.kind, ElementKind::Gasfet));
        assert_eq!(spec.params.number("area"), Some(area));
    }
    // PSpice has no other `B`, but ngspice reads one in decks for PSpice.
    let source = clean_as(Pspice, "B1 a 0 I={V(a)*2}\nR1 a 0 1");
    assert!(!matches!(source.spec("b1").kind, ElementKind::Gasfet));
}

/// The model temperatures of `PSpice` work for these devices, too, and a
/// subcircuit multiplies them.
#[test]
fn devices_of_pspice_in_subcircuits() {
    let compiled = clean_as(
        Pspice,
        "X1 a b 0 sw PARAMS: SIZE=2 M=3\nR1 a b 1\n\
         .subckt sw c g e PARAMS: SIZE=1\nZ1 c g e m AREA={SIZE*1E-5}\nB1 c g e n {SIZE}\n\
         .model m NIGBT(T_MEASURED=25)\n.model n GASFET(T_ABS=50)\n.ends",
    );
    let igbt = compiled.spec("x1.z1");
    assert_eq!((igbt.params.number("area"), igbt.params.number("m")), (Some(2e-5), Some(3.0)));
    let gasfet = compiled.spec("x1.b1");
    assert_eq!((gasfet.params.number("area"), gasfet.params.number("m")), (Some(2.0), Some(3.0)));
    assert_eq!(gasfet.params.number("temp"), Some(50.0));
}

/// The rows of the guide that say "Error": the message or the marked text has
/// the name of what is not supported.
#[test]
fn what_is_not_supported_is_named() {
    for (dialect, statement, name) in [
        (Hspice, "G1 a 0 VCCAP a 0 1p 2", "vccap"),
        (Hspice, "B1 a 0 I='idtmod(v(a))'", "idtmod"),
        (Hspice, ".data set MER file=x\n.enddata", ".data"),
        (Hspice, ".tran 1n 2n sweep monte=5", "monte"),
        (Hspice, ".tran data=set", "data"),
        (Pspice, ".data set x", ".data"),
        (Pspice, ".alter", ".alter"),
        (Hspice, ".lib part.lib", ".lib"),
        (Pspice, "U1 RAM(2,4) p g a b c d e f", "ram"),
        (Pspice, "Z1 a b 0 m\n.model m NMF", "nigbt"),
        (Ltspice, "Z1 a b 0 m\n.model m PIGBT", "pigbt"),
        (Ngspice, "Z1 a b 0 m\n.model m NIGBT", "nigbt"),
        (Ltspice, "B1 a b 0 m\n.model m GASFET", "v=expression"),
        (Hspice, "Z1 a b 0 m", "element type `z`"),
        (Pspice, "G1 a 0 VALUE={SDT(V(a),V(a))}", "sdt"),
        (Pspice, "E1 b 0 CHEBYSHEV {V(a)} = LP (1 2) 1 50", "chebyshev"),
        (Pspice, ".MC 5 TRAN V(a) YMAX", ".mc"),
        (Pspice, ".WCASE TRAN V(a) YMAX", ".wcase"),
        (Pspice, ".SAVEBIAS file OP", ".savebias"),
        (Pspice, ".STEP D m(IS) 1 2 1", "model"),
        (Ltspice, "A1 a 0 0 0 0 b 0 0 BUF", "buf"),
        (Ltspice, "B1 a 0 I=idt(V(a),0,V(a))", "idt"),
        (Ltspice, "B1 a 0 I=delay(V(a),1n)", "delay"),
        (Ltspice, "I1 a 0 SINE(0 1 1k 0 0 0 10)", "sine"),
        (Ltspice, ".tran 1 startup", "startup"),
        (Ltspice, ".tran 1 steady", "steady"),
    ] {
        let compiled = compile_as(dialect, &format!("R1 a 0 1\nR2 b 0 1\n{statement}"));
        let is_named = compiled.diagnostics.iter().any(|found| {
            let text = &compiled.text[found.span.start as usize..found.span.end as usize];
            let is_in = |text: &str| text.to_lowercase().contains(&name.to_lowercase());
            found.code.starts_with('E') && (is_in(&found.message) || is_in(text))
        });
        assert!(is_named, "{statement}: {:#?}", compiled.diagnostics);
    }
}

#[test]
fn lossless_lines_are_the_same_in_every_dialect() {
    for dialect in [Ngspice, Hspice, Pspice, Ltspice] {
        clean_as(dialect, "V1 a 0 1\nR2 b 0 50\nT1 a 0 b 0 Z0=50 TD=1n");
        clean_as(dialect, "V1 a 0 1\nR2 b 0 50\nT1 a 0 b 0 Z0=50 F=1MEG NL=0.5");
    }
    let rc_line = "V1 a 0 1\nR2 b 0 50\nU1 a b 0 m L=1\n.model m URC(rperl=1 cperl=1p)";
    clean_as(Ltspice, rc_line);
}

#[test]
fn a_plus_sign_makes_a_time_of_pwl_relative() {
    let points = |dialect, text: &str| {
        let compiled = clean_as(dialect, &format!("V1 a 0 {text}\nR1 a 0 1"));
        let ElementKind::VoltageSource(source) = &compiled.spec("v1").kind else {
            panic!("{text}")
        };
        match source.waveform.clone() {
            Some(Waveform::Pwl { points, .. }) => points,
            other => panic!("{other:?}"),
        }
    };
    let text = "PWL(0 0 +1 2 3 +4 +2 5) AC 1";
    for dialect in [Pspice, Ltspice] {
        assert_eq!(points(dialect, text), [(0.0, 0.0), (1.0, 2.0), (3.0, 4.0), (5.0, 5.0)]);
    }
    assert_eq!(points(Ngspice, "PWL(0 0 +1 2 +3 4)"), [(0.0, 0.0), (1.0, 2.0), (3.0, 4.0)]);
}

#[test]
fn hspice_orders_the_values_of_am_in_its_own_way() {
    let compiled = clean_as(Hspice, "V1 a 0 AM(10 2 100 1k 1m)\nR1 a 0 1");
    let ElementKind::VoltageSource(source) = &compiled.spec("v1").kind else { panic!() };
    let (phases, td) = ([0.0; 2], 1e-3);
    let expected =
        Waveform::Am { vo: 0.0, vmo: 20.0, vma: 10.0, fm: 100.0, fc: 1000.0, td, phases };
    assert_eq!(source.waveform, Some(expected));
}

#[test]
fn analyses_of_hspice_count_points_and_have_parts() {
    let sweep = |text: &str| {
        let deck = clean_as(Hspice, &format!("V1 a 0 1\nR1 a 0 1\n{text}")).elaborator;
        deck.requests.analyses[0].clone()
    };
    // Eleven points from 20 to 30, and not steps of 30 from 11 to 20.
    let target = "v1".to_owned();
    let expected = DcSweep { target, start: 20.0, stop: 30.0, step: 1.0 };
    assert_eq!(sweep(".dc V1 LIN 11 20 30"), AnalysisSpec::Dc(vec![expected]));
    for (text, code) in [
        (".dc V1 LIN 1 20 30", "E0605"),
        (".dc V1 LIN 2.5 20 30", "E0605"),
        (".tran 1n 10n 0.1n 100n", "E0613"),
    ] {
        assert_eq!(codes_as(Hspice, &format!("V1 a 0 1\nR1 a 0 1\n{text}")), [code], "{text}");
    }
}

#[test]
fn hspice_starts_at_25_degrees_and_uses_nominal_values() {
    let compiled = clean_as(Hspice, "R1 a 0 'r'\nR2 a 0 'r'\n.param r='agauss(1k, 100, 3)'");
    assert_eq!((compiled.ohms("r1"), compiled.ohms("r2")), (1000.0, 1000.0));
    let options = &compiled.elaborator.options;
    assert_eq!((options.temperature, options.nominal_temperature), (298.15, 298.15));
    let options = clean_as(Hspice, "R1 a 0 1\n.option tnom=27\n.temp 50").elaborator.options;
    assert_eq!((options.temperature, options.nominal_temperature), (323.15, 300.15));
}

#[test]
fn parameters_of_every_outer_circuit_win_in_hspice() {
    let body = "X1 a one w=5\n.subckt one a w=1\nR1 a 0 'w'\nX2 a two w=3\n.ends
                .subckt two a w=2 v=4\nR1 a 0 'w'\nR2 a 0 'v'\n.ends";
    let compiled = clean_as(Hspice, body);
    let ohms = ["x1.r1", "x1.x2.r1", "x1.x2.r2"].map(|name| compiled.ohms(name));
    assert_eq!(ohms, [5.0, 5.0, 4.0]);
}

#[test]
fn power_transistors_of_ltspice_have_a_fourth_node() {
    let body = |bulk: &str| format!("R1 d s 1\nR2 g 0 1\nM1 d g s {bulk} m\n.model m VDMOS(Kp=2)");
    assert_eq!(clean_as(Ltspice, &body("s")).spec("m1").terminals.len(), 3);
    assert_eq!(codes_as(Ltspice, &body("0")), ["E0602"]);
    assert_eq!(codes_as(Ngspice, &body("s")), ["E0602"]);
}

#[test]
fn brackets_mark_the_substrate_in_pspice() {
    let compiled = clean_as(Pspice, "Q1 c b 0 [SUB] m 2\nR1 sub 0 1\nR2 c b 1\n.model m NPN");
    let spec = compiled.spec("q1");
    assert_eq!(spec.terminals[3], compiled.node("sub"));
    assert_eq!(spec.params.number("area"), Some(2.0));
}

#[test]
fn a_measurement_may_leave_out_its_analysis() {
    for dialect in [Hspice, Ltspice] {
        let body = "R1 a 0 1\n.tran 1n 1u\n.meas top max v(a)\n.meas TRAN low min v(a)\n\
                    .meas pssinfo f find frequency\n.meas hb h max vm(a)";
        let measures = clean_as(dialect, body).elaborator.requests.measures;
        let texts: Vec<&str> = measures.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "tran top max v(a)",
                "TRAN low min v(a)",
                "pssinfo f find frequency",
                "hb h max vm(a)"
            ]
        );
    }
}

#[test]
fn initial_voltages_that_an_analysis_misses_give_a_warning() {
    let codes =
        |dialect, analysis: &str| codes_as(dialect, &format!("R1 a 0 1\n.ic v(a)=1\n{analysis}"));
    for dialect in [Pspice, Hspice] {
        assert_eq!(codes(dialect, ".op"), ["W0701"]);
        // The transient analysis that `.pss` starts with holds them.
        assert_eq!(codes(dialect, ".pss 1k 1m a 20 3"), [""; 0]);
        assert_eq!(codes(dialect, ""), ["W0701"]);
        assert_eq!(codes(dialect, ".ac dec 1 1 10"), ["W0701"]);
        assert!(codes(dialect, ".tran 1n 1u").is_empty());
    }
    assert!(codes(Ngspice, ".op").is_empty() && codes(Ltspice, ".op").is_empty());
}

#[test]
fn levels_that_mean_another_model_are_errors() {
    let codes =
        |dialect, level| codes_as(dialect, &format!("M1 a a 0 0 m\n.model m NMOS(LEVEL={level})"));
    assert_eq!(codes(Pspice, "8"), ["E0613"]);
    assert_eq!((codes(Hspice, "8"), codes(Hspice, "14")), (vec!["E0613"], vec!["E0613"]));
    for (dialect, level) in [(Pspice, "6"), (Pspice, "9"), (Hspice, "6"), (Ltspice, "9")] {
        assert_eq!(codes(dialect, level), ["E0613"], "{dialect} {level}");
    }
    for (dialect, level) in [(Ltspice, "6"), (Ngspice, "6"), (Ngspice, "9")] {
        assert!(codes(dialect, level).is_empty(), "{dialect} {level}");
    }
    for (dialect, level) in [(Ltspice, "8"), (Hspice, "49"), (Pspice, "7"), (Ngspice, "8")] {
        assert!(codes(dialect, level).is_empty(), "{dialect} {level}");
    }
    let bipolar =
        |dialect, level| codes_as(dialect, &format!("Q1 a a 0 q\n.model q NPN(LEVEL={level})"));
    assert_eq!((bipolar(Pspice, "4"), bipolar(Pspice, "9")), (vec!["E0613"], vec!["E0613"]));
    let jfet = |dialect| codes_as(dialect, "J1 a a 0 q\n.model q NJF(LEVEL=2)");
    assert_eq!((jfet(Hspice), jfet(Ngspice)), (vec!["E0613"], vec![]));
    for (dialect, level) in [(Ltspice, "9"), (Hspice, "4"), (Pspice, "1"), (Ngspice, "4")] {
        assert!(bipolar(dialect, level).is_empty(), "{dialect} {level}");
    }
}

/// `PSpice` documents `BV (1 + TBV1 dT)`, ngspice takes `BV - tcv dT`.
#[test]
fn the_breakdown_voltage_rises_with_tbv1() {
    let body = "D1 a 0 m\n.model m D(BV=10 TBV1=1m)";
    let card = |dialect| show(&clean_as(dialect, body).spec("d1").model.clone().unwrap().params);
    for dialect in [Pspice, Ltspice] {
        assert_eq!(card(dialect), "bv=10 tcv=-0.001 tlev=1");
    }
    assert_eq!(card(Ngspice), "bv=10 tbv1=0.001");
}

/// Otherwise the last one of them on the card would win.
#[test]
fn tbv1_replaces_the_coefficients_of_ngspice() {
    for given in ["TLEV=0 TCV=5m TBV1=1m", "TBV1=1m TCV=5m TLEV=0"] {
        let body = format!("D1 a 0 m\n.model m D(BV=10 {given})");
        assert_eq!(codes_as(Ltspice, &body), ["W0601", "W0601"]);
        let compiled = compile(&format!(".options dialect=ltspice\n{body}"));
        let card = show(&compiled.spec("d1").model.clone().unwrap().params);
        assert_eq!(card, "bv=10 tcv=-0.001 tlev=1");
    }
}

#[test]
fn other_defaults_of_a_dialect_give_a_warning() {
    let codes = |dialect, card: &str| {
        codes_as(dialect, &format!("M1 a a 0 0 m L=5u\n.model m NMOS({card} VTO=1)"))
    };
    let several = "LEVEL=3 XJ=0.2u GAMMA=0.5";
    assert_eq!(codes(Hspice, several), ["W0603", "W0603"]);
    assert_eq!(codes(Hspice, "LEVEL=2 XJ=0.2u GAMMA=0.5"), ["W0603"]);
    assert!(codes(Hspice, "LEVEL=3 XJ=0.2u LD=0 GAMMA=0.5 KAPPA=0").is_empty());
    assert!(codes(Hspice, "LEVEL=3 XJ=0.2u LD=0 NSUB=1e15").is_empty());
    for level in ["", "LEVEL=1", "LEVEL=2", "LEVEL=3"] {
        assert_eq!(codes(Hspice, level), ["W0603"], "{level}");
    }
    for dialect in [Ngspice, Pspice, Ltspice] {
        assert!(
            codes(dialect, "LEVEL=3").is_empty() && codes(dialect, several).is_empty(),
            "{dialect}"
        );
    }
    let mesfet = |dialect, card: &str| {
        codes_as(dialect, &format!("Z1 a a 0 m\nR1 a 0 1\n.model m NMF({card})"))
    };
    assert_eq!(mesfet(Ltspice, "VTO=-1"), ["W0603"]);
    assert!(mesfet(Ltspice, "BETA=1m").is_empty() && mesfet(Ngspice, "").is_empty());
}

/// Where the manuals document another default, a deck gets that one.
#[test]
fn transistors_take_the_documented_defaults_of_a_dialect() {
    let deck = "M1 a a 0 0 m L=5u\nM2 a a 0 0 m NRD=2 NRS=3\nM3 a a 0 0 n\n\
                .model m NMOS(LEVEL=3 VTO=1 RSH=30 NSUB=1e15)\n.model n NMOS(LEVEL=1 NSUB=1e15 NLEV=1)";
    for (dialect, squares, law) in [
        (Ngspice, None, None),
        (Pspice, Some(0.0), None),
        (Ltspice, None, Some(0.0)),
        (Hspice, Some(0.0), None),
    ] {
        let compiled = clean_as(dialect, deck);
        let given = |element: &str, name: &str| compiled.spec(element).params.number(name);
        let card = |element: &str| {
            compiled.spec(element).model.as_ref().and_then(|card| card.params.number("nlev"))
        };
        assert_eq!([given("m1", "nrd"), given("m1", "nrs")], [squares; 2], "{dialect}");
        assert_eq!([given("m2", "nrd"), given("m2", "nrs")], [Some(2.0), Some(3.0)], "{dialect}");
        assert_eq!([card("m1"), card("m3")], [law, Some(1.0)], "{dialect}");
    }
}

#[test]
fn a_transient_analysis_of_pspice_may_have_no_print_step() {
    let deck = clean_as(Pspice, "R1 a 0 1\n.TRAN 0 2 0 1m").elaborator;
    let expected =
        AnalysisSpec::Tran { step: 1e-3, stop: 2.0, start: 0.0, max_step: Some(1e-3), uic: false };
    assert_eq!(deck.requests.analyses, [expected]);
}

#[test]
fn a_step_of_ltspice_defines_its_parameter() {
    for step in ["R list 5 10", "R 5 10 5", "R list {2+3} 10"] {
        let body = format!("R1 a 0 {{R}}\n.step param {step}");
        let compiled = clean_as(Ltspice, &body);
        assert_eq!(compiled.ohms("r1"), 5.0, "{step}");
        assert_eq!(compiled.elaborator.requests.steps[0].values, [5.0, 10.0]);
        assert!(!codes_as(Pspice, &body).is_empty());
    }
    // At the other points of the sweep the parameter is given.
    let context = LoadContext { dialect: Some(Ltspice), ..LoadContext::default() };
    let text = "R1 a 0 {R}\n.step param R list 5 10";
    let given = compile_in(text, &[("r", 10.0)], &context);
    assert!(given.diagnostics.is_empty(), "{:?}", given.diagnostics);
    assert_eq!(given.ohms("r1"), 10.0);
    let decades = clean_as(Ltspice, "R1 a 0 {R}\n.step dec param R 1 100 1");
    assert_eq!(decades.elaborator.requests.steps[0].values, [1.0, 10.0, 100.0]);
}

#[test]
fn levels_of_other_programs_are_not_taken_for_those_of_ngspice() {
    let codes = |dialect, level: u32| {
        codes_as(dialect, &format!("M1 d g 0 0 n\nR1 d g 1\nR2 g 0 1\n.model n nmos level={level}"))
    };
    for (dialect, levels) in [(Pspice, &[5, 6][..]), (Hspice, &[4, 5, 10, 55, 58][..])] {
        for level in levels {
            assert!(codes(dialect, *level).contains(&"E0613"), "{dialect} {level}");
        }
    }
    for dialect in [Ngspice, Ltspice, Pspice] {
        assert!(!codes(dialect, 4).contains(&"E0613"), "{dialect}");
    }
}

#[test]
fn only_the_first_mesfet_has_a_beta_that_differs_in_ltspice() {
    let codes = |card: &str| {
        codes_as(Ltspice, &format!("Z1 d g 0 z\nR1 d g 1\nR2 g 0 1\n.model z nmf {card}"))
    };
    assert_eq!(codes(""), ["W0603"]);
    assert!(codes("beta=1m").is_empty());
    assert!(codes("level=2").is_empty());
}
