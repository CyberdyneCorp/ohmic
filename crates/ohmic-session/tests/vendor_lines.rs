//! The transmission lines of `PSpice` and HSPICE, compared with a `P`, `Y` or
//! `T` that has the same matrices. `coupled_lines.rs` compares these with the
//! telegraph equations.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{BatchSettings, Session};

const DRIVE: &str = "V1 in 0 ac 1 pulse(0 1 0.2n 0.3n 0.3n 5n 20n)\nRi in a1 50\nRo b1 0 60\n";
const PAIR: &str = "Rq a2 0 40\nRf b2 0 70\n";

/// The three matrices of the example in the `PSpice` guide, as a `P`.
const COUPLED: &str = ".model m cpl r=0.31 0 0.29 l=0.38u 0.04u 0.33u\n\
                       + g=6.3u 0 6.0u c=76p -6p 71p length=1";

/// Loads a netlist in the folder of the tests, or returns what is wrong with it.
fn load(dialect: &str, text: &str) -> Result<(Session, Vec<String>), Vec<String>> {
    let text = format!("lines\n.options dialect={dialect}\n{text}\n.end\n");
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests");
    let (session, loaded) = Session::parse(folder.join("deck.cir"), text, &[]);
    let messages: Vec<String> =
        loaded.diagnostics.iter().map(|found| found.message.clone()).collect();
    session.map(|session| (session, messages.clone())).ok_or(messages)
}

fn run(dialect: &str, text: &str) -> Table {
    let (session, messages) = load(dialect, text).unwrap_or_else(|found| panic!("{found:?}"));
    assert!(messages.is_empty(), "{messages:?}");
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.tables.remove(0)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`: {:?}", table.info.variables))]
}

/// Checks that lines of another program give the waveforms of ours.
#[track_caller]
fn assert_same(dialect: &str, theirs: &str, ours: &str, signals: &[&str]) {
    assert_same_in("\n.tran 10p 8n", dialect, theirs, ours, signals);
}

/// The same for small signals.
#[track_caller]
fn assert_same_response(dialect: &str, theirs: &str, ours: &str, signals: &[&str]) {
    assert_same_in("\n.ac dec 5 1meg 100g", dialect, theirs, ours, signals);
}

#[track_caller]
fn assert_same_in(analysis: &str, dialect: &str, theirs: &str, ours: &str, signals: &[&str]) {
    let [theirs, ours] = [(dialect, theirs), ("ngspice", ours)]
        .map(|(dialect, line)| run(dialect, &format!("{DRIVE}{line}{analysis}")));
    for name in signals {
        let (theirs, ours) = (column(&theirs, name), column(&ours, name));
        assert_eq!(theirs.len(), ours.len(), "{name}");
        let largest = theirs.iter().zip(ours).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(largest < 1e-9, "{name}: {largest:e}");
    }
    assert!(column(&ours, signals[0]).iter().any(|value| value.abs() > 1e-3));
}

#[test]
fn lossy_lines_of_pspice() {
    let ours = "Y1 a1 0 b1 0 m\n.model m txl r=.311 l=.378u g=6.27u c=67.3p length=0.5";
    for theirs in [
        "T4 a1 0 b1 0 LEN=0.5 R=.311 L=.378u G=6.27u C=67.3p",
        "T5 a1 0 b1 0 TMOD 0.5\n.model TMOD TRN (R=.311 L=.378u G=6.27u C=67.3p)",
        "T5 a1 0 b1 0 TMOD R={rr}\n.param rr=.311\n.model TMOD TRN R=9 L=.378u G=6.27u C=67.3p LEN=0.5",
    ] {
        assert_same("pspice", theirs, ours, &["v(b1)", "v(a1)"]);
    }
    let theirs = "T5 a1 0 b1 0 TMOD\n.model TMOD TRN (Z0=70 TD=1n)";
    assert_same("pspice", theirs, "T5 a1 0 b1 0 z0=70 td=1n", &["v(b1)"]);
}

#[test]
fn coupled_lines_of_pspice() {
    let ours = format!("{PAIR}P1 a1 a2 0 b1 b2 0 m\n{COUPLED}");
    let lines = "T1 a1 0 b1 0 R=.31 L=.38u G=6.3u C=70p LEN=1\n\
                 T2 a2 0 b2 0 R=.29 L=.33u G=6.0u C=65p LEN=1";
    for coupling in ["K12 T1 T2 Lm=.04u Cm=6p", "K12 T2 T1 Lm=.04u Cm=-6p"] {
        let theirs = format!("{PAIR}{coupling}\n{lines}");
        assert_same("pspice", &theirs, &ours, &["v(b2)", "v(a2)", "v(b1)"]);
    }
    // Three lines whose middle one joins the others, in a subcircuit.
    let theirs = format!(
        "{PAIR}Re a3 0 30\nRg b3 0 30\nX1 a1 a2 a3 b1 b2 b3 three\n\
         .subckt three a1 a2 a3 b1 b2 b3\n{lines}\nT3 a3 0 b3 0 R=.3 L=.4u G=6u C=60p LEN=1\n\
         K23 T3 T2 Lm=.05u Cm=5p\nK12 T1 T2 Lm=.04u Cm=6p\n.ends"
    );
    let ours = format!(
        "{PAIR}Re a3 0 30\nRg b3 0 30\nP1 a1 a2 a3 0 b1 b2 b3 0 m\n\
         .model m cpl r=0.31 0 0 0.29 0 0.3 l=0.38u 0.04u 0 0.33u 0.05u 0.4u\n\
         + g=6.3u 0 0 6.0u 0 6u c=76p -6p 0 76p -5p 65p length=1"
    );
    assert_same("pspice", &theirs, &ours, &["v(b3)", "v(b2)", "v(a2)"]);
}

/// The return has 1 ohm and 10 nH per metre.
const LINE_OF_W: &str = "P1 a1 a2 0 b1 b2 0 m\n\
                         .model m cpl r=6 1 7 l=310n 50n 290n g=2m -1m 3m\n\
                         + c=110p -20p 130p length=0.3";

#[test]
fn matrix_lines_of_hspice() {
    let ours = format!("{PAIR}{LINE_OF_W}");
    let model = "+ Lo=300n\n+ 40n 280n\n+ Co=110p\n+ -20p 130p Ro=5 0 6 Go=2m -1m 3m\n\
                 + Rognd=1 Lgnd=10n Rs=0 0 0 Gd=0 0 0";
    for theirs in [
        format!(
            "W1 a1 a2 0 b1 b2 0 RLGCMODEL=mm N=2 L=0.3\n.model mm W MODELTYPE=RLGC N=2\n{model}"
        ),
        format!("W1 N=2 a1 a2 0 b1 b2 0 L=0.3 RLGCMODEL=mm\n.model mm W MODELTYPE=RLGC\n{model}"),
        "W1 N=2 a1 a2 0 b1 b2 0 RLGCfile=files/Pair.rlc l=0.3".to_owned(),
        "W1 N=2 a1 a2 0 b1 b2 0 RLGCfile='files/Pair.rlc' l=0.3".to_owned(),
    ] {
        assert_same("hspice", &format!("{PAIR}{theirs}"), &ours, &["v(b2)", "v(a2)", "v(b1)"]);
    }
}

#[test]
fn lines_with_branches_of_hspice() {
    let ours = format!("{PAIR}{LINE_OF_W}");
    let model = "U LEVEL=3 ELEV=2 PLEV=1 NL=2 LLEV=0 L11=310n L12=50n L22=290n\n\
                 + CR1=90p CR2=110p C12=20p GR1=1m GR2=2m G12=1m RRR=1";
    for (line, resistances) in [
        ("U1 a1 a2 0 b1 b2 0 mm L=0.3", "R11=5 R22=6"),
        ("U1 a1 a2 0 b1 b2 0 mm L=0.3", "R1C=4 R1S=1 R2C=6"),
        ("W1 a1 a2 0 b1 b2 0 UMODEL=mm N=2 L=0.3", "R1C=5 R2C=6"),
    ] {
        let theirs = format!("{PAIR}{line}\n.model mm {model} {resistances}");
        assert_same("hspice", &theirs, &ours, &["v(b2)", "v(a2)", "v(b1)"]);
    }
    let theirs = "T1 a1 0 b1 0 Z0=70 TD=5n L=0.3";
    assert_same("hspice", theirs, "T1 a1 0 b1 0 z0=70 td=1.5n", &["v(b1)"]);
}

/// Functions of `s` as in the libraries of `PSpice`: `sqrt(2*s)` has the real
/// part `sqrt(w)`, and `abs(s)` is `w`.
#[test]
fn growing_losses_of_pspice() {
    let card = ".model m txl r=.311 l=.378u g=0 c=67.3p length=0.5";
    // 1 mohm times sqrt(2 pi), and 1 fS times 2 pi.
    let ours = format!("Y1 a1 0 b1 0 m\n{card} rs=2.506628274631m gd=6.283185307180f");
    let losses = "R={.311+1m*sqrt(2*s)} G={abs(s)*1f}";
    for theirs in [
        format!("T4 a1 0 b1 0 LEN=0.5 {losses} L=.378u C=67.3p"),
        format!("T5 a1 0 b1 0 TMOD\n.model TMOD TRN {losses} L=.378u C=67.3p LEN=0.5"),
        format!(
            "T5 a1 0 b1 0 TMOD {losses}\n.model TMOD TRN R={{9*sqrt(s)}} L=.378u C=67.3p LEN=0.5"
        ),
    ] {
        assert_same_response("pspice", &theirs, &ours, &["v(b1)", "v(a1)"]);
    }
    let theirs = format!(
        "{PAIR}K12 T1 T2 Lm=.04u Cm=6p\nT1 a1 0 b1 0 R={{.31+1m*sqrt(2*s)}} L=.38u G=6.3u C=70p LEN=1\n\
         T2 a2 0 b2 0 R=.29 L=.33u G={{6.0u+1f*abs(s)}} C=65p LEN=1"
    );
    let ours = format!(
        "{PAIR}P1 a1 a2 0 b1 b2 0 m\n{COUPLED} rs=2.506628274631m 0 0 gd=0 0 6.283185307180f"
    );
    assert_same_response("pspice", &theirs, &ours, &["v(b2)", "v(b1)"]);
}

#[test]
fn growing_losses_of_hspice() {
    let ours = format!("{PAIR}{LINE_OF_W} rs=3m 1m 4m gd=2p -1p 3p fgd=20g");
    let model = "W MODELTYPE=RLGC N=2 Lo=310n 50n 290n Co=110p -20p 130p\n\
                 + Ro=6 1 7 Go=2m -1m 3m Gd=2p -1p 3p";
    let line = "W1 a1 a2 0 b1 b2 0 RLGCMODEL=mm N=2 L=0.3 fgd=20g";
    for theirs in [
        format!("{line}\n.model mm {model} Rs=3m 1m 4m"),
        format!("{line}\n.model mm {model} Rs=2m 0 3m Rsgnd=1m"),
        format!("{line} scale_rs=2\n.model mm {model} Rs=1.5m 0.5m 2m"),
        format!("{line} includersimag=yes\n.model mm {model} Rs=3m 1m 4m"),
    ] {
        assert_same_response(
            "hspice",
            &format!("{PAIR}{theirs}"),
            &ours,
            &["v(b2)", "v(a2)", "v(b1)"],
        );
    }
    let theirs = format!("{PAIR}W1 a1 a2 0 b1 b2 0 RLGCFILE=files/skin.rlc N=2 L=0.1");
    let ours = format!(
        "{PAIR}P1 a1 a2 0 b1 b2 0 m\n.model m cpl r=0 0 0 l=1u 0 1u c=1n 0 1n g=0 0 0 rs=1m 0 1m length=0.1"
    );
    assert_same_response("hspice", &theirs, &ours, &["v(b1)", "v(a1)"]);
    let theirs = "W1 a1 0 b1 0 UMODEL=mm N=1 L=0.1\n\
                  .model mm U LEVEL=3 ELEV=2 L11=1u CR1=1n R1C=2 R1S=1m";
    let ours = "Y1 a1 0 b1 0 m\n.model m txl r=2 l=1u c=1n rs=1m length=0.1";
    assert_same_response("hspice", theirs, ours, &["v(b1)", "v(a1)"]);
}

#[test]
fn mistakes_are_named() {
    let pspice = |line: &str| ("pspice", format!("R1 a 0 1\nR2 b 0 1\nR3 c 0 1\nR4 d 0 1\n{line}"));
    let hspice = |line: &str| ("hspice", format!("R1 a 0 1\nR2 b 0 1\nR3 c 0 1\nR4 d 0 1\n{line}"));
    let line = "T1 a 0 b 0 LEN=1 L=1u C=1n\nT2 c 0 d 0 LEN=1 L=1u C=1n\n";
    let of_w = |rest: &str| {
        hspice(&format!("W1 a 0 b 0 RLGCMODEL=m N=1 L=1\n.model m W MODELTYPE=RLGC N=1 {rest}"))
    };
    let of_u = |rest: &str| hspice(&format!("U1 a 0 b 0 m L=1\n.model m U LEVEL=3 {rest}"));
    for ((dialect, text), message) in [
        (pspice("T1 a 0 b 0 L=1u C=1n"), "needs `len`"),
        (pspice("T1 a 0 b 0 LEN=1 L=1u C=1n Z0=50"), "either `z0`"),
        (pspice("T1 a 0 b 0 LEN=1 R={1+s} L=1u C=1n"), "function of `s` is not supported"),
        (pspice("T1 a 0 b 0 m 1\n.model m TRN R={exp(s)} L=1u C=1n"), "function of `s` is not"),
        (pspice("T1 a 0 b 0 LEN=1 R={abs(s)} L=1u C=1n"), "`r` of a line can only grow"),
        (pspice("T1 a 0 b 0 LEN=1 G={sqrt(s)} L=1u C=1n"), "`g` of a line can only grow"),
        (pspice("T1 a 0 b 0 LEN=1 R={-sqrt(s)} L=1u C=1n"), "`rs` is -"),
        (pspice("T1 a 0 b 0 LEN=1 R={sqrt(s)} C=1n"), "`rs` or `gd` needs `l`"),
        (pspice("T1 a 0 b 0 LEN=1 G={abs(s)} L=1u C=1n"), "`gd` is too large for `c`"),
        (pspice("T1 a 0 b 0 m 1\n.model m TRN RS=1 L=1u C=1n"), "no parameter `rs`"),
        (pspice("T1 a 0 b 0 m 1\n.model m TRN L=1u C=1n W=2"), "no parameter `w`"),
        (pspice("T1 a 0 b 0 m 1\n.model m D"), "needs `trn`"),
        (pspice(&format!("{line}K1 T1 T2 LM=0.1u")), "needs `lm` and `cm`"),
        (pspice(&format!("{line}K1 T1 T3 LM=0.1u CM=1p")), "no line `t3`"),
        (pspice(&format!("{line}K1 T1 T1 LM=0.1u CM=1p")), "to itself"),
        (pspice(&format!("{line}K1 T1 T2 LM=0.1u CM=1p\nK2 T2 T1 LM=0.1u CM=1p")), "already"),
        (pspice(&format!("{line}K1 T1 T2 LM=2u CM=1p")), "positive definite"),
        (
            pspice("T1 a 0 b 0 LEN=1 L=1u C=1n\nT2 c 0 d 0 LEN=2 L=1u C=1n\nK1 T1 T2 LM=0 CM=0"),
            "same `len`",
        ),
        (
            pspice("T1 a 0 b 0 LEN=1 L=1u C=1n\nT2 c a d 0 LEN=1 L=1u C=1n\nK1 T1 T2 LM=0 CM=0"),
            "currents return",
        ),
        (
            pspice("T1 a 0 b 0 Z0=1 TD=1\nT2 c a d 0 LEN=1 L=1u C=1n\nK1 T1 T2 LM=0 CM=0"),
            "in place of `z0`",
        ),
        (of_w("Lo=1u Co=1n Rs=-1m"), "`rs` must not have a negative eigenvalue"),
        (of_w("Lo=1u Co=1n Gd=-1f"), "`gd` must not have a negative eigenvalue"),
        (of_w("Lo=1u Co=1n Gd=1n"), "`gd` is too large for `c`"),
        // Of the capacitance 1e-8 would be left.
        (of_w("Lo=1u Co=1n Gd=0.99657866n"), "`gd` is too large for `c`"),
        (pspice("Y1 a 0 b 0 m LEN=1\n.model m TXL L=1u C=1n GD=0.99657866n"), "`gd` is too large"),
        (pspice("Y1 a 0 b 0 m LEN=1\n.model m TXL L=1u C=1n GD=1f FGD=1e200"), "`fgd` is 1e200"),
        (pspice("Y1 a 0 b 0 m LEN=1\n.model m TXL L=1u C=1n GD=1f FGD=-1"), "`fgd` is -1"),
        (of_w("Lo=1u Co=1n Gd=1f wp=3"), "`wp`, which makes `gd` a single relaxation"),
        (of_w("Co=1n Rs=1m"), "`rs` or `gd` needs `l`"),
        (of_w("Lo=1u 2u 3u Co=1n"), "has 3 values, but 1 conductors need 1"),
        (of_w("Lo=1u Co=1n Xo=3"), "no parameter `xo`"),
        (hspice("W1 a 0 b 0 RLGCMODEL=m N=2 L=1\n.model m W MODELTYPE=RLGC"), "conductors is 2"),
        (hspice("W1 a 0 b 0 RLGCMODEL=m N=1\n.model m W MODELTYPE=RLGC"), "its length `l`"),
        (hspice("W1 a 0 b 0 RLGCMODEL=m N=1 L=1\n.model m W MODELTYPE=TABLE"), "modeltype=rlgc"),
        (hspice("W1 a 0 b 0 SMODEL=m N=1 L=1"), "`smodel` of a line is not supported"),
        (hspice("W1 a 0 b 0 RLGCFILE=files/none.rlc N=1 L=1"), "cannot read `files/none.rlc`"),
        (hspice("W1 a c 0 b d 0 RLGCFILE=files/short.rlc N=2 L=0.1"), "needs 2 to 6 matrices"),
        (of_u("ELEV=1 WD=1m"), "needs `elev=2`"),
        (of_u("ELEV=2 L11=1u CR1=1n LLEV=1"), "llev=1"),
        (of_u("ELEV=2 L11=1u CR1=1n CP1=1p"), "parameter `cp1`"),
        (of_u("ELEV=2 L11=1u CR1=1n C12=1p"), "parameter `c12`"),
    ] {
        let found = load(dialect, &text).map(|_| ()).unwrap_err();
        assert!(found.iter().any(|found| found.contains(message)), "{text}: {found:?}");
    }
}

#[test]
fn parameters_without_effect_are_reported() {
    let text = "R1 a 0 1\nR2 b 0 1\nU1 a 0 b 0 m L=1 LUMPS=10\nW1 a 0 b 0 UMODEL=m L=1 DELAYOPT=1 \
                INCLUDERSIMAG=NO INCLUDEGDIMAG=NO\n\
                .model m U LEVEL=3 ELEV=2 L11=1u CR1=1n\n.op";
    let (_, messages) = load("hspice", text).unwrap();
    assert_eq!(messages.len(), 4, "{messages:?}");
    assert!(messages.iter().all(|message| message.contains("has no effect")), "{messages:?}");
}
