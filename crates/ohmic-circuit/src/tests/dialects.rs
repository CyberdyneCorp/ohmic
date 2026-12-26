//! Netlists in the dialects of HSPICE, `PSpice` and `LTspice`. Every row of
//! the table in `docs/guide/dialects.md` has a test here or in `ohmic-syntax`.

use std::fs;

use Dialect::{Hspice, Ltspice, Ngspice, Pspice};

use super::files::Folder;
use super::*;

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
    for bytes in [latin, wide(u16::to_le_bytes), wide(u16::to_be_bytes), text.into()] {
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
    assert!(codes_as(Ngspice, &format!("D1 a 0 D1\n{model}")).contains(&"E0604"));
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
        ("r1", "noisy=0"),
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
