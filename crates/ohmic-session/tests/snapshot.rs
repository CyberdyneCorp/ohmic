//! Transient analyses that go on from a file.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::cell::Cell;
use std::path::PathBuf;

use ohmic_base::{CancelToken, SimResult};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::{AfterStep, PausedTransient, Pauses, Session};

fn load(body: &str) -> Session {
    let (session, loaded) =
        Session::parse(PathBuf::from("test.cir"), format!("test\n{body}\n.end\n"), &[]);
    session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics))
}

/// Runs until `points` more have been computed, from the start or from `from`.
fn go(
    session: &mut Session,
    from: Option<PausedTransient>,
    points: usize,
) -> SimResult<(Table, Option<PausedTransient>)> {
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let count = Cell::new(0);
    let mut after_step = || {
        count.set(count.get() + 1);
        if count.get() == points { AfterStep::Pause } else { AfterStep::GoOn }
    };
    let mut pauses = Pauses { after_step: Some(&mut after_step), ..Pauses::default() };
    let paused = match from {
        Some(from) => session.resume_transient(&analysis, (from, false), &mut pauses, &mut run)?,
        None => session.begin_transient(&analysis, &mut pauses, &mut run)?,
    };
    Ok((sink.into_tables().remove(0), paused))
}

fn save(session: &Session, paused: &mut PausedTransient) -> SimResult<Vec<u8>> {
    let mut bytes = Vec::new();
    paused.write(&session.deck().circuit, &mut bytes).map(|()| bytes)
}

fn read(session: &Session, mut bytes: &[u8]) -> SimResult<PausedTransient> {
    PausedTransient::read(&session.deck().circuit, &session.analyses()[0], &mut bytes)
}

fn bits(table: &Table) -> Vec<Vec<u64>> {
    table.columns.iter().map(|column| column.iter().map(|v| v.to_bits()).collect()).collect()
}

const RECTIFIER: &str = "V1 a 0 sin(0 5 1meg)\nL1 a b 1u\nD1 b c dm\nC1 c 0 1n\nR1 c 0 1k\n\
                         .model dm d(is=1e-14 cjo=5p tt=5n)\n.tran 10n 3u";

/// Pauses after some points, writes a file and goes on in a new session. The rows are those of an
/// analysis without a pause.
fn compare(body: &str) {
    let (whole, _) = go(&mut load(body), None, usize::MAX).unwrap();
    for points in [1, 2, 7, 40, 90] {
        let mut first = load(body);
        let (before, paused) = go(&mut first, None, points).unwrap();
        let bytes = save(&first, &mut paused.unwrap()).unwrap();
        let mut second = load(body);
        let paused = read(&second, &bytes).unwrap();
        // Writing what was just read gives the same file.
        let mut again = read(&second, &bytes).unwrap();
        assert_eq!(save(&second, &mut again).unwrap(), bytes);
        let (after, end) = go(&mut second, Some(paused), usize::MAX).unwrap();
        assert!(end.is_none());
        let joined = bits(&before).into_iter().zip(bits(&after));
        let joined: Vec<_> = joined.map(|(a, b)| [a, b].concat()).collect();
        assert!(joined == bits(&whole), "{points} points of\n{body}");
    }
}

#[test]
fn the_rest_is_the_same_bit_by_bit() {
    compare(RECTIFIER);
    compare(&format!("{RECTIFIER}\n.options method=gear maxord=3"));
    compare(&format!("{RECTIFIER} uic\n.ic v(c)=1"));
    compare(&format!("{RECTIFIER} 0.5u"));
    compare(&format!("{RECTIFIER}\n.options interp"));
    compare(
        "V1 a 0 pulse(0 1 0.1u 1n 1n 0.5u 1u)\nR1 a b 1k\nC1 b 0 0.1n\nL1 b c 1u\nR2 c 0 50\n\
             .tran 10n 5u",
    );
    compare(
        "V1 a 0 sin(0 1 1meg)\nB1 b 0 V=v(a)^3+idt(v(a))*1e6\nR1 b c 1k\nC1 c 0 1p\n\
             E1 d 0 c 0 2\nR2 d 0 1k\nB2 e 0 V=ddt(v(c))*1e-7\nR3 e 0 1k\n.tran 10n 5u",
    );
}

#[test]
fn resting_transistors_go_on_the_same() {
    // The first chain of inverters is at work and the others rest.
    let mut body = "Vd v 0 1.2\nVl low 0 0\nVc clk 0 pulse(0 1.2 20p 20p 20p 80p 0.2n)\n\
                    .model nm nmos(level=14)\n.model pm pmos(level=14)\n"
        .to_owned();
    for chain in 0..12 {
        let mut from = if chain == 0 { "clk".to_owned() } else { "low".to_owned() };
        for stage in 0..3 {
            let to = format!("n{chain}_{stage}");
            body += &format!(
                "Mp{to} {to} {from} v v pm w=1u l=0.1u\nMn{to} {to} {from} 0 0 nm w=0.5u l=0.1u\n\
                 C{to} {to} 0 1f\n"
            );
            from = to;
        }
    }
    compare(&format!("{body}.tran 5p 0.4n"));
}

/// The analysis keeps as many past points as the highest order so far needed.
#[test]
fn an_analysis_goes_on_after_another_maxord() {
    let body = "V1 a 0 sin(0 1 1meg)\nR1 a b 1k\nC1 b 0 100p\nL1 b c 10u\nR2 c 0 50\n.tran 10n 4u";
    let with_order = |order| load(&format!("{body}\n.options method=gear maxord={order}"));
    for (before, after) in [(6, 2), (2, 6)] {
        let (_, paused) = go(&mut with_order(before), None, 40).unwrap();
        let mut session = with_order(after);
        let (_, paused) = go(&mut session, paused, 40).unwrap();
        let mut paused = paused.unwrap();
        let bytes = save(&session, &mut paused).unwrap();
        let (whole, _) = go(&mut session, Some(paused), usize::MAX).unwrap();
        let paused = read(&session, &bytes).unwrap();
        let (rest, _) = go(&mut session, Some(paused), usize::MAX).unwrap();
        assert!(bits(&rest) == bits(&whole), "{before} {after}");
    }
}

#[test]
fn transistors_go_on_the_same() {
    let ring = "V1 v 0 pulse(0 3 0 1n 1n 1 1)\n\
                .subckt inv a y v\nMn y a 0 0 nm w=4u l=1u\nMp y a v v pm w=8u l=1u\nC1 y 0 10f\n.ends\n\
                X1 a b v inv\nX2 b c v inv\nX3 c a v inv\n.tran 0.1n 40n\n";
    for models in [
        ".model nm nmos(vto=0.7 kp=100u tox=20n cgso=1e-10)\n.model pm pmos(vto=-0.7 kp=40u tox=20n)",
        ".model nm nmos(level=8 version=3.3.0)\n.model pm pmos(level=8 version=3.3.0)",
        ".model nm nmos(level=14)\n.model pm pmos(level=14)",
    ] {
        compare(&format!("{ring}{models}"));
    }
    compare(
        "V1 a 0 sin(0 1 10meg)\nV2 c 0 5\nR1 a b 1k\nR2 c d 1k\nQ1 d b 0 qm\n\
             .model qm npn(bf=100 cje=1p cjc=1p tf=0.1n rb=100)\n.tran 1n 400n",
    );
}

#[test]
fn a_device_from_its_doping_goes_on_the_same() {
    compare(
        "V1 a 0 sin(0 1 10meg)\nR1 a b 100\nD1 b 0 dn area=1000\n.model dn numd level=1\n\
         + options defa=1p\n+ x.mesh loc=0 n=1\n+ x.mesh loc=2 n=51\n+ domain num=1 material=1\n\
         + material num=1 silicon\n+ doping unif n.type conc=1e15\n\
         + doping gauss p.type conc=1e19 x.l=0 x.h=0 char.l=0.2\n.tran 1n 200n",
    );
}

/// A node behind a resistance so small that the solver needs more digits.
#[test]
fn a_matrix_that_needs_more_digits_goes_on_the_same() {
    compare(
        "V1 a 0 sin(0 1 1meg)\nR1 a b 1u\nC1 b c 1e-21\nR2 c d 1u\nR3 d 0 1e12\nR4 a 0 1k\n\
             .tran 10n 3u",
    );
}

#[test]
fn only_the_same_circuit_goes_on() {
    let mut session = load(RECTIFIER);
    let (_, paused) = go(&mut session, None, 20).unwrap();
    let bytes = save(&session, &mut paused.unwrap()).unwrap();
    for (from, to, problem) in [
        ("R1 c 0 1k", "R1 c 0 1.0001k", "differs"),
        ("is=1e-14", "is=1.1e-14", "differs"),
        ("sin(0 5 1meg)", "sin(0 5 1.1meg)", "differs"),
        ("R1 c 0", "R1 b 0", "differs"),
        // This does not show at the present voltages.
        ("cjo=5p", "cjo=5p bv=90", "differs"),
        ("C1 c 0 1n", "C1 c 0 1n\nR7 x 0 1", "another circuit"),
        (".tran", ".options reltol=1e-4\n.tran", "options"),
        (".tran", ".temp 50\n.tran", "options"),
        ("3u", "4u", "another `.tran`"),
    ] {
        let error = read(&load(&RECTIFIER.replace(from, to)), &bytes).unwrap_err().to_string();
        assert!(error.contains(problem), "{to}: {error}");
    }
    // What changes nothing does not matter.
    assert!(read(&load(&format!("* a comment\n{RECTIFIER}\n.print tran v(c)")), &bytes).is_ok());
}

/// Nothing that a file holds may crash or take more memory than the circuit needs.
#[test]
fn a_damaged_file_is_an_error() {
    let mut session = load(RECTIFIER);
    let (_, paused) = go(&mut session, None, 20).unwrap();
    let bytes = save(&session, &mut paused.unwrap()).unwrap();
    for length in 0..bytes.len() {
        assert!(read(&session, &bytes[..length]).is_err(), "{length}");
    }
    assert!(read(&session, &[&bytes[..], b"x"].concat()).is_err());
    for at in 0..bytes.len() / 8 {
        for word in [0, 1, u64::MAX, 1 << 40, f64::NAN.to_bits(), f64::INFINITY.to_bits()] {
            let mut other = bytes.clone();
            other[8 * at..][..8].copy_from_slice(&word.to_le_bytes());
            assert!(other == bytes || read(&session, &other).is_err(), "{at} {word:x}");
        }
    }
}

#[test]
fn what_devices_keep_themselves_is_an_error() {
    for (body, what) in [
        ("V1 a 0 1\nT1 a 0 b 0 z0=50 td=1n\nR1 b 0 50\n.tran 1n 10n", "transmission lines"),
        (
            "V1 a 0 1\nR2 a 0 1\nA1 [a] [d] adc\n.model adc adc_bridge\n.tran 1n 10n",
            "digital parts",
        ),
    ] {
        let mut session = load(body);
        let (_, paused) = go(&mut session, None, 3).unwrap();
        let error = save(&session, &mut paused.unwrap()).unwrap_err().to_string();
        assert!(error.contains(what), "{error}");
    }
}
