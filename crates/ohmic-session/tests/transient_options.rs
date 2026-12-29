//! The options `autostop`, `interp`, `xmu` and `ramptime` of transient analyses.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Signal, Silent, Table};
use ohmic_session::Session;

const FILTER: &str = "V1 a 0 sin(0 1 1meg)\nR1 a b 1k\nC1 b 0 0.1n\n.tran 10n 10u\n";

fn load(body: &str) -> Session {
    let text = format!("test\n{body}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    assert_eq!(loaded.diagnostics, [], "{body}");
    session.unwrap()
}

fn solve(session: &mut Session) -> Table {
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    sink.into_tables().remove(0)
}

fn column(table: &Table, name: &str) -> Vec<f64> {
    Signal::resolve(&table.info, name).unwrap().values(table)
}

fn end(table: &Table) -> f64 {
    *table.columns[0].last().unwrap()
}

/// Every form of measurement: where the analysis may end, and that the value is the one of the
/// whole analysis, bit for bit.
#[test]
fn autostop_ends_with_the_last_measurement() {
    for (measure, last) in [
        ("trig v(a) val=0.5 rise=1 targ v(a) val=0.5 rise=2", 1.1e-6),
        ("trig at=1u targ v(b) val=0.2 cross=5", 2.1e-6),
        ("find v(b) at=2u", 2e-6),
        ("find v(b) when v(a)=0.5 cross=4", 1.45e-6),
        ("deriv v(b) at=2u", 2e-6),
        ("when v(b)=0.2 rise=3", 2.2e-6),
        ("when v(a)=v(b) fall=2", 1.35e-6),
        ("max v(b) from=1u to=3u", 3e-6),
        ("min v(b) to=2u", 2e-6),
        ("pp v(b) to=2u", 2e-6),
        ("avg v(b) from=1u to=3u", 3e-6),
        ("rms v(b) from=1u to=3u", 3e-6),
        ("integ v(b) from=0 to=4u", 4e-6),
        ("max_at v(b) to=2u", 2e-6),
        ("max par('v(b)*v(b)') to=2u", 2e-6),
    ] {
        let measure = format!("{FILTER}.meas tran m {measure}\n.meas tran p param='2*m'");
        let mut whole = load(&measure);
        let mut short = load(&format!("{measure}\n.option autostop"));
        let (all, part) = (solve(&mut whole), solve(&mut short));
        assert!(part.complete);
        assert!(
            end(&part) >= 0.9 * last && end(&part) < last + 0.4e-6,
            "{measure}: {}",
            end(&part)
        );
        for (a, b) in part.columns.iter().zip(&all.columns) {
            assert_eq!(a[..], b[..a.len()], "{measure}");
        }
        assert_eq!(short.measure(&[part]), whole.measure(&[all]), "{measure}");
    }
}

#[test]
fn autostop_waits_for_what_can_still_change() {
    for measure in [
        "max v(b)",
        "avg v(b) from=1u",
        "when v(b)=0.2 rise=last",
        "when v(b)=5",
        "max v(b) to=20u",
        "param='1+1'",
        "find v(b) at=2u\n.meas tran n max v(b)",
        "find v(b) at=2u\n.four 1meg v(b)",
    ] {
        let mut session = load(&format!("{FILTER}.option autostop\n.meas tran m {measure}"));
        assert_eq!(end(&solve(&mut session)), 1e-5, "{measure}");
    }
    assert_eq!(end(&solve(&mut load(&format!("{FILTER}.option autostop")))), 1e-5);
    let off = format!("{FILTER}.option autostop=0\n.meas tran m find v(b) at=2u");
    assert_eq!(end(&solve(&mut load(&off))), 1e-5);
}

#[test]
fn interp_gives_rows_at_even_times() {
    let body = "V1 a 0 sin(0 1 1meg)\nR1 a b 1k\nC1 b 0 0.1n\n";
    let own = solve(&mut load(&format!("{body}.tran 10n 2u 0 3n")));
    let even = solve(&mut load(&format!("{body}.tran 10n 2u 0 3n\n.option interp")));
    assert_eq!(even.rows(), 201);
    let (times, values) = (column(&own, "time"), column(&own, "v(b)"));
    for (row, (time, value)) in even.columns[0].iter().zip(column(&even, "v(b)")).enumerate() {
        assert!((time - row as f64 * 1e-8).abs() < 1e-18);
        let after = times.iter().position(|known| known >= time).unwrap().max(1);
        let share = (time - times[after - 1]) / (times[after] - times[after - 1]);
        let expected = values[after - 1] + share * (values[after] - values[after - 1]);
        assert!((value - expected).abs() < 1e-14, "{time}: {value} {expected}");
    }
    let late = solve(&mut load(&format!("{body}.tran 10n 2.005u 1.001u\n.option interp")));
    assert_eq!(late.columns[0][0], 1.001e-6);
    assert!((late.columns[0][1] - 1.011e-6).abs() < 1e-18);
    assert_eq!(end(&late), 2.005e-6);
}

/// A digital node has the level of its time and nothing between two levels.
#[test]
fn interp_does_not_mix_levels() {
    let body = "V1 a 0 pulse(0 5 5n 1n 1n 13n 30n)\nR1 a 0 1k\nA1 [a] [d] adc\nA2 [d] [b] dac\n\
                .model adc adc_bridge\n.model dac dac_bridge\nR2 b 0 1k\n.tran 1n 100n\n.option interp";
    let table = solve(&mut load(body));
    assert_eq!(table.rows(), 101);
    let levels = column(&table, "v(d)");
    assert!(levels.iter().all(|level| [0.0, 0.5, 1.0].contains(level)), "{levels:?}");
    assert!(levels.contains(&0.0) && levels.contains(&1.0));
}

/// `(1-xmu) h` times the new slope and `xmu h` times the last one. With 0 this is backward
/// Euler, whose error over one time constant is about `h/2 e^-1`.
#[test]
fn xmu_damps_the_trapezoidal_rule() {
    let body = "V1 a 0 pulse(0 1 0 1n 1n 1 1)\nR1 a b 1k\nC1 b 0 1u\n.tran 1u 1m 0 20u\n\
                .option reltol=0.5 trtol=1e6 xmu=";
    let error = |xmu: f64| {
        let table = solve(&mut load(&format!("{body}{xmu}")));
        *column(&table, "v(b)").last().unwrap() - (1.0 - (-1.0_f64).exp())
    };
    assert!(error(0.5).abs() < 1e-4);
    let (some, all) = (error(0.4), error(0.0));
    assert!((all + 0.01 * (-1.0_f64).exp()).abs() < 3e-4, "{all}");
    assert!((some - 0.2 * all).abs() < 0.1 * all.abs(), "{some} {all}");
}

/// The numbers are those of ngspice 47.
#[test]
fn ramptime_raises_the_start_of_code_models() {
    let table = |options: &str| {
        solve(&mut load(&format!(
            "V1 a 0 1\nR1 a 0 1k\nR3 c 0 1k\nA2 c 0 cc\n\
             .model cc capacitoric (c=1000e-6 ic=1)\n.tran 0.01 1 {options}"
        )))
    };
    for options in ["\n.option ramptime=0.2 interp", "uic\n.option ramptime=0.2 interp"] {
        let table = table(options);
        let near = |time: f64| {
            let row = table.columns[0].iter().position(|t| (t - time).abs() < 1e-6).unwrap();
            [column(&table, "v(c)")[row], column(&table, "v(a)")[row]]
        };
        assert!((near(0.1)[0] - 0.5).abs() < 1e-6, "{:?}", near(0.1));
        assert!((near(0.2)[0] - 1.0).abs() < 1e-6, "{:?}", near(0.2));
        assert!((near(0.5)[0] - (-0.3_f64).exp()).abs() < 1e-3, "{:?}", near(0.5));
        assert_eq!(near(0.1)[1], 1.0);
    }
    assert!((column(&table(""), "v(c)")[0] - 1.0).abs() < 1e-9);
}
