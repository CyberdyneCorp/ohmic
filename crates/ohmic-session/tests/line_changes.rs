//! Changed parameters of transmission lines: `alter`, sweeps and `.sens`.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{BatchSettings, DeviceSetting, Session, Variation};

const ENDS: &str = "V1 in 0 dc 1 ac 1 pulse(0 1 0.1n 0.2n 0.2n 9n 20n)\nRi in a 30\nRo b 0 70\n";
/// Ends for a second conductor.
const MORE_ENDS: &str = "Rj c 0 40\nRp d 0 90\n";

const LOSSLESS: &str = "T1 a 0 b 0 z0=50 td=1n";
const LOSSY: &str = "O1 a 0 b 0 lo\n.model lo ltra r=9 l=250n g=4m c=100p len=0.7";
const SIMPLE: &str = "Y1 a 0 b 0 lo len=0.7\n.model lo txl r=9 l=250n c=100p length=3";
/// Its losses mix the modes.
const COUPLED: &str = "P1 a c 0 b d 0 lo len=0.7\n.model lo cpl r=9 1 30 l=300n 60n 250n\n\
                       + g=4m -1m 7m c=100p -20p 130p";
/// It has modes of its own.
const PAIR: &str = "P1 a c 0 b d 0 lo\n.model lo cpl r=9 1 9 l=300n 60n 300n\n\
                    + g=4m -1m 4m c=100p -20p 100p length=0.7";

const GROWING: &str = "Y1 a 0 b 0 lo\n\
                       .model lo txl r=9 l=250n c=100p rs=2m gd=5p length=0.7";
/// The losses that grow mix the modes.
const GROWING_PAIR: &str = "P1 a c 0 b d 0 lo\n.model lo cpl r=9 1 9 l=300n 60n 300n\n\
                            + g=0 0 0 c=100p -20p 100p rs=2m 0 3m gd=5p 0 9p length=0.7";

fn try_load(text: &str) -> (Option<Session>, Vec<String>) {
    let text = format!("lines\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    (session, loaded.diagnostics.iter().map(|found| found.message.clone()).collect())
}

fn load(text: &str) -> Session {
    let (session, messages) = try_load(text);
    session.unwrap_or_else(|| panic!("{messages:?}"))
}

fn run(session: &Session) -> Table {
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

fn alter(session: &mut Session, instance: &str, parameter: &str, value: f64) -> Result<(), String> {
    let (instance, parameter) = (instance.to_owned(), parameter.to_owned());
    let setting = DeviceSetting { instance, parameter, value };
    session.alter(&setting).map_err(|error| error.to_string())
}

/// A changed line is the one that a netlist with the new value has.
#[test]
fn altered_lines_are_those_of_another_netlist() {
    let coupled = |length: &str| format!("{MORE_ENDS}{}", PAIR.replace("length=0.7", length));
    let pspice = |r: &str| {
        format!(
            ".options dialect=pspice\n{MORE_ENDS}T1 a 0 b 0 len=1 r={r} l=300n g=0 c=100p\n\
             T2 c 0 d 0 len=1 r=9 l=300n g=0 c=100p\nK1 T1 T2 lm=50n cm=10p"
        )
    };
    for (line, (name, parameter, value), changed) in [
        (LOSSLESS.to_owned(), ("t1", "z0", 80.0), "T1 a 0 b 0 z0=80 td=1n".to_owned()),
        (LOSSLESS.to_owned(), ("t1", "td", 2e-9), "T1 a 0 b 0 z0=50 td=2n".to_owned()),
        ("T1 a 0 b 0 zo=50 f=1g".to_owned(), ("t1", "nl", 0.5), LOSSLESS.replace("1n", "0.5n")),
        (SIMPLE.to_owned(), ("y1", "len", 1.4), SIMPLE.replace("0.7", "1.4")),
        (
            coupled("length=3").replacen(" lo", " lo len=0.7", 1),
            ("p1", "len", 1.4),
            coupled("length=1.4"),
        ),
        (pspice("9"), ("t1", "r", 5.0), pspice("5")),
        (pspice("9"), ("k1", "lm", 90e-9), pspice("9").replace("50n", "90n")),
        (
            "U1 a b 0 m l=1 n=9\n.model m urc".to_owned(),
            ("u1", "l", 2.0),
            "U1 a b 0 m l=2 n=9\n.model m urc".to_owned(),
        ),
    ] {
        for analysis in [".tran 50p 6n", ".ac lin 1 200meg 200meg"] {
            let mut session = load(&format!("{ENDS}{line}\n{analysis}"));
            let before = run(&session);
            // Another change before and one after must stay.
            alter(&mut session, "ro", "r", 75.0).unwrap();
            alter(&mut session, name, parameter, value).unwrap();
            alter(&mut session, "ri", "r", 35.0).unwrap();
            let ends = ENDS.replace("70", "75").replace("in a 30", "in a 35");
            let expected = run(&load(&format!("{ends}{changed}\n{analysis}")));
            let found = run(&session);
            assert_eq!(column(&found, "v(b)"), column(&expected, "v(b)"), "{name} {parameter}");
            assert_ne!(column(&found, "v(b)"), column(&before, "v(b)"));
        }
    }
}

#[test]
fn points_and_blocks_change_lines() {
    let session = load(&format!("{ENDS}{LOSSLESS}\n.ac lin 1 100meg 100meg"));
    let (instance, parameter) = ("t1".to_owned(), "z0".to_owned());
    let point = Variation::of_device(DeviceSetting { instance, parameter, value: 80.0 });
    let found = run(&session.at(&point).0.unwrap());
    let line = LOSSLESS.replace("50", "80");
    let expected = run(&load(&format!("{ENDS}{line}\n.ac lin 1 100meg 100meg")));
    assert_eq!(column(&found, "v(b)"), column(&expected, "v(b)"));
    let cancel = CancelToken::default();
    // An `.alter` block keeps what was changed before.
    let deck = format!(
        ".options dialect=hspice\n{ENDS}{LOSSLESS}\n.ac lin 1 100meg 100meg\n.alter\nRo b 0 90"
    );
    let mut session = load(&deck);
    alter(&mut session, "t1", "z0", 80.0).unwrap();
    let points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let expected = load(&deck.replace("z0=50", "z0=80"));
    let expected = expected.run_all(&BatchSettings::new(&cancel)).unwrap();
    assert_eq!(points.len(), 2);
    for (found, expected) in points.iter().zip(&expected) {
        let [found, expected] =
            [found, expected].map(|point| column(&point.analyses[0].tables[0], "v(b)"));
        assert_eq!(found, expected);
    }
}

#[test]
fn wrong_changes_are_named_and_change_nothing() {
    for (line, name, parameter, value, message) in [
        (LOSSLESS, "t1", "z0", -1.0, "must be greater than zero"),
        (LOSSLESS, "t1", "f", 1e9, "`f` has no effect on `t1`, which has `td`"),
        (LOSSLESS, "t1", "r", 1.0, "`t1` has no parameter `r`"),
        (LOSSY, "o1", "r", 1.0, "`o1` has no parameter `r`"),
        (SIMPLE, "y1", "len", 0.0, "must be greater than zero"),
    ] {
        let mut session = load(&format!("{ENDS}{line}\n.ac lin 1 100meg 100meg"));
        let before = run(&session);
        let error = alter(&mut session, name, parameter, value).unwrap_err();
        assert!(error.contains(message), "{error}");
        assert_eq!(run(&session).columns, before.columns);
    }
}

/// `.sens` against the difference of two netlists.
#[test]
fn sensitivities_are_derivatives() {
    let pair = format!("{MORE_ENDS}{PAIR}");
    let coupled = format!("{MORE_ENDS}{COUPLED}");
    let growing_pair = format!("{MORE_ENDS}{GROWING_PAIR}");
    let hspice = ".options dialect=hspice\nT1 a 0 b 0 z0=50 td=2n l=0.5";
    let pspice = ".options dialect=pspice\nT1 a 0 b 0 len=0.7 r=9 l=250n g=4m c=100p";
    let table = ".options dialect=hspice\nW1 a 0 b 0 n=1 l=0.7 rlgcmodel=lo\n\
                 .model lo w modeltype=rlgc n=1 lo=250n co=100p ro=9 go=4m";
    for (line, column_name, old, center) in [
        (LOSSLESS, "t1_z0", "z0=50", 50.0),
        (LOSSLESS, "t1_td", "td=1n", 1e-9),
        (hspice, "t1_td", "td=2n", 2e-9),
        (hspice, "t1_l", "l=0.5", 0.5),
        (LOSSY, "o1:r", "r=9", 9.0),
        (LOSSY, "o1:l", "l=250n", 250e-9),
        (LOSSY, "o1:g", "g=4m", 4e-3),
        (LOSSY, "o1:c", "c=100p", 100e-12),
        (LOSSY, "o1:len", "len=0.7", 0.7),
        (pspice, "t1_r", "r=9", 9.0),
        (pspice, "t1_l", "l=250n", 250e-9),
        (pspice, "t1_g", "g=4m", 4e-3),
        (pspice, "t1_c", "c=100p", 100e-12),
        (pspice, "t1_len", "len=0.7", 0.7),
        (table, "w1_l", "l=0.7", 0.7),
        (SIMPLE, "y1_len", "len=0.7", 0.7),
        (SIMPLE, "y1:r", "r=9", 9.0),
        (GROWING, "y1:rs", "rs=2m", 2e-3),
        (GROWING, "y1:gd", "gd=5p", 5e-12),
        (GROWING, "y1:c", "c=100p", 100e-12),
        (GROWING, "y1:length", "length=0.7", 0.7),
        (&*growing_pair, "p1:length", "length=0.7", 0.7),
        (&*pair, "p1:length", "length=0.7", 0.7),
        (&*coupled, "p1_len", "len=0.7", 0.7),
    ] {
        assert_eq!(line.matches(old).count(), 1, "{line}");
        let (name, _) = old.split_once('=').unwrap();
        for sweep in ["", "ac lin 1 170meg 170meg"] {
            let analysis = if sweep.is_empty() { ".op".to_owned() } else { format!(".{sweep}") };
            let output = |value: f64| {
                let line = line.replace(old, &format!("{name}={value:e}"));
                let table = run(&load(&format!("{ENDS}{line}\n{analysis}")));
                let values = column(&table, "v(b)");
                Complex64::new(values[0], values.get(1).copied().unwrap_or(0.0))
            };
            let step = 1e-4 * center;
            let expected = (output(center + step) - output(center - step)) / (2.0 * step);
            let table = run(&load(&format!("{ENDS}{line}\n.sens v(b) {sweep}")));
            let has_column =
                table.info.variables.iter().any(|variable| variable.name == column_name);
            if sweep.is_empty() && !has_column {
                // Nothing changes at rest.
                assert!(expected.norm() * center < 1e-9, "{column_name}: {expected}");
                continue;
            }
            let values = column(&table, column_name);
            let found = Complex64::new(values[0], values.get(1).copied().unwrap_or(0.0));
            let error = (found - expected).norm() / expected.norm();
            assert!(error < 1e-6, "{column_name} {sweep}: {found} instead of {expected}");
        }
    }
}

#[test]
fn missing_columns_are_reported() {
    let (session, messages) = try_load(&format!("{ENDS}{MORE_ENDS}{COUPLED}\n.sens v(b)"));
    assert!(session.is_some());
    assert!(messages.iter().any(|text| text.contains("none for its matrices")), "{messages:?}");
}
