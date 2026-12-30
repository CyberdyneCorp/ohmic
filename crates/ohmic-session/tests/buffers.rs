//! Buffers after IBIS files. `examples/ibis/io_cell.ibs` was made from the transistors beside it,
//! so that its waveforms and the transistors tell what a buffer should do.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::cell::Cell;
use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::{AfterStep, PausedTransient, Pauses, Session};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/ibis");

fn load(body: &str) -> Session {
    let text = format!("test\n{body}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from(FOLDER).join("test.cir"), text, &[]);
    assert!(loaded.diagnostics.is_empty(), "{:#?}", loaded.diagnostics);
    session.unwrap()
}

/// The table of the only analysis.
fn run(body: &str) -> Table {
    let mut session = load(body);
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    session
        .run(&analysis, &mut Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel })
        .unwrap();
    sink.into_tables().remove(0)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let at = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[at.unwrap_or_else(|| panic!("no {name}"))]
}

fn at(times: &[f64], values: &[f64], time: f64) -> f64 {
    let after = times.partition_point(|known| *known < time).clamp(1, times.len() - 1);
    let share = (time - times[after - 1]) / (times[after] - times[after - 1]);
    values[after - 1] + (values[after] - values[after - 1]) * share.clamp(0.0, 1.0)
}

fn value(table: &Table, name: &str, time: f64) -> f64 {
    at(&table.columns[0], column(table, name), time)
}

fn last(table: &Table, name: &str) -> f64 {
    *column(table, name).last().unwrap()
}

/// The largest difference from `start` on.
fn difference(a: &Table, b: &Table, name: &str, start: f64) -> f64 {
    let end = a.columns[0].last().unwrap();
    let times = (0..=2000).map(|step| start + (end - start) * f64::from(step) / 2000.0);
    times.map(|time| (value(a, name, time) - value(b, name, time)).abs()).fold(0.0, f64::max)
}

/// The waveforms of the model `IO`: whether they rise, the voltage at the load, and the points of
/// the typical corner.
fn waveforms() -> Vec<(bool, f64, Vec<f64>, Vec<f64>)> {
    let text = std::fs::read_to_string(PathBuf::from(FOLDER).join("io_cell.ibs")).unwrap();
    let model = text.split("[Model] ").nth(1).unwrap();
    let parts = model.split('[').filter(|part| part.contains("Waveform]"));
    let read = |part: &str| {
        let voltage = part.lines().find_map(|line| line.strip_prefix("V_fixture = ")).unwrap();
        let rows = part.lines().filter(|line| line.contains('n') && !line.contains(['=', ']']));
        let rows = rows.map(|line| {
            let mut words = line.split_whitespace();
            let time: f64 = words.next().unwrap().trim_end_matches('n').parse().unwrap();
            (time * 1e-9, words.next().unwrap().parse::<f64>().unwrap())
        });
        let (times, volts) = rows.unzip();
        (part.starts_with("Rising"), voltage.parse().unwrap(), times, volts)
    };
    parts.map(read).collect()
}

#[test]
fn the_waveforms_of_a_file_come_back_at_their_loads() {
    let all = waveforms();
    assert_eq!(all.len(), 4);
    for (rises, voltage, times, volts) in all {
        let [from, to] = if rises { [0, 1] } else { [1, 0] };
        let table = run(&format!(
            "B1 vdd 0 pad in file=io_cell.ibs model=OUT\nV1 in 0 pwl(0 {from} 1n {from} 1.001n {to})\n\
             R1 pad load 50\nV2 load 0 {voltage}\n.tran 10p 6n 0 10p"
        ));
        let swing = (volts[0] - volts.last().unwrap()).abs();
        for (time, expected) in times.iter().zip(&volts) {
            let found = value(&table, "v(pad)", time + 1e-9);
            let miss = (found - expected).abs() / swing;
            assert!(miss < 0.015, "{rises} at {voltage} V, {time:e} s: {found} for {expected}");
        }
    }
}

/// The voltage of `node` with the transistors and with the buffer.
fn both(load: &str, stop: &str) -> [Table; 2] {
    let input = "V1 drive 0 pulse(0 3.3 1n 10p 10p 8n 16n)\nV2 en 0 3.3";
    let end = format!("{input}\n{load}\n.tran 20p {stop} 0 20p");
    [
        format!(
            ".include io_cell.lib\n.temp 50\nVdd vdd 0 3.3\nX1 pad drive en core vdd 0 io_cell\n{end}"
        ),
        format!("B1 vdd 0 pad drive en core file=io_cell.ibs model=IO\n{end}"),
    ]
    .map(|body| run(&body))
}

#[test]
fn a_buffer_does_what_its_transistors_do_on_other_loads() {
    let line = "T1 pad 0 far 0 z0=50 td=1n\nC1 far 0 3p";
    let cases = [
        (line, "far", 0.12),
        ("R1 pad a 30\nT1 a 0 far 0 z0=50 td=1n\nC1 far 0 3p", "far", 0.08),
        ("C1 pad 0 20p", "pad", 0.08),
    ];
    for (load, node, most) in cases {
        let [transistors, buffer] = both(load, "16n");
        let miss = difference(&transistors, &buffer, &format!("v({node})"), 0.0);
        assert!(miss < most, "{load}: {miss} V");
    }
}

#[test]
fn edges_that_come_early_do_not_jump() {
    for width in ["0.05n", "0.2n", "0.5n", "1n"] {
        let table = run(&format!(
            "B1 vdd 0 pad in file=io_cell.ibs model=OUT\nV1 in 0 pulse(0 1 1n 10p 10p {width} 1.3n)\n\
             R1 pad 0 50\n.tran 0.1n 10n"
        ));
        let rows = table.columns[0].windows(2).zip(column(&table, "v(pad)").windows(2));
        for (times, volts) in rows {
            // The steepest edge of the file has 9 V/ns.
            let most = 2e10 * (times[1] - times[0]) + 1e-4;
            assert!((volts[1] - volts[0]).abs() < most, "{width}, {:e} s: {volts:?}", times[1]);
        }
        // 9 periods with 2 edges.
        assert!(table.columns[0].len() < 18 * 120, "{} points", table.columns[0].len());
    }
}

#[test]
fn an_output_that_is_switched_off_lets_go() {
    let table =
        run("B1 vdd 0 pad in en core file=io_cell.ibs model=IO xv_pu=up xv_pd=down\nV1 in 0 1\n\
         V2 en 0 pwl(0 1 1n 1 1.01n 0 8n 0 8.01n 1)\nR1 pad 0 1k\n.tran 0.1n 14n");
    let near = |name: &str, time: f64, expected: f64| {
        let found = value(&table, name, time);
        assert!((found - expected).abs() < 1e-2, "{name} at {time:e}: {found} for {expected}");
    };
    near("v(up)", 0.9e-9, 1.0);
    near("v(up)", 7e-9, 0.0);
    near("v(down)", 7e-9, 0.0);
    // C_comp has discharged through 1 kOhm for some 5 ns, which take 2.6 ns each.
    assert!(value(&table, "v(pad)", 7.9e-9) < 0.4);
    near("v(up)", 13.9e-9, 1.0);
    // The receiver follows the pin.
    let core = column(&table, "v(core)");
    assert!((core[0] - 1.0).abs() < 1e-6 && core.iter().any(|v| v.abs() < 1e-6));
    near("v(core)", 13.9e-9, 1.0);
}

#[test]
fn an_output_that_stays_off_only_has_its_clamps_and_capacitance() {
    let pad = |buffer: &str| {
        run(&format!(
            "B1 vdd 0 pad {buffer}\nV1 a 0 pwl(0 0 1n 1 5n 8)\nR1 a pad 100\n.tran 10p 6n"
        ))
    };
    let off = pad("level file=io_cell.ibs model=IO drive=off");
    let switched_off = pad("0 0 core file=io_cell.ibs model=IO");
    assert!(difference(&off, &switched_off, "v(pad)", 0.0) < 1e-3);
    // A clamp holds it far below the source.
    let end = last(&off, "v(pad)");
    assert!(end > 2.0 && end < 6.0, "{end}");
    assert!((last(&off, "v(level)") - 1.0).abs() < 1e-6);
    // An output without an enable has no other way.
    let output = pad("level file=io_cell.ibs model=OUT drive=off");
    assert!(last(&output, "v(pad)") > 2.0);
}

#[test]
fn a_receiver_has_two_thresholds() {
    // Vinl is 0.8 V and Vinh 2 V. The ramp has 1 V/ns up to 3 V, and falls after that.
    let table =
        run("B1 vc 0 rx core file=io_cell.ibs model=IN\nV1 rx 0 pwl(0 0 3n 3 6n 0)\n.tran 50p 6n");
    let (times, core) = (&table.columns[0], column(&table, "v(core)"));
    let changes: Vec<f64> = (1..core.len())
        .filter(|at| (core[*at] - core[at - 1]).abs() > 0.5)
        .map(|at| times[at])
        .collect();
    assert_eq!(changes.len(), 2, "{changes:?}");
    // The step after the crossing shows the new level.
    assert!((changes[0] - 2e-9).abs() < 2e-11 && (changes[1] - 5.2e-9).abs() < 2e-11);
}

#[test]
fn a_receiver_compares_with_its_own_ground() {
    let table =
        run("B1 v g pad core file=io_cell.ibs model=IN power=off\nV1 g 0 -5\nV2 v 0 -1.7\n\
                     V3 pad 0 -1.8\n.op");
    assert!((last(&table, "v(core)") - 1.0).abs() < 1e-6);
}

#[test]
fn a_digital_net_drives_a_buffer() {
    let (session, _) = Session::parse(
        PathBuf::from(FOLDER).join("test.cir"),
        "test\nV1 clock 0 pulse(0 3.3 1n 0.1n 0.1n 5n 10n)\nA1 [clock] [c] adc\nA2 c q inv\n\
         .model adc adc_bridge(in_low=1 in_high=2)\n.model inv d_inverter(rise_delay=1n fall_delay=1n)\n\
         B1 vdd 0 pad q file=io_cell.ibs model=OUT\nR1 pad 0 50\n.tran 0.1n 10n\n.end\n"
            .to_owned(),
        &[],
    );
    let mut session = session.unwrap();
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    let table = sink.into_tables().remove(0);
    assert!(value(&table, "v(pad)", 0.9e-9) > 2.2);
    // One nanosecond in the inverter, and the falling edge of the file.
    assert!(value(&table, "v(pad)", 1.9e-9) > 2.2 && value(&table, "v(pad)", 5e-9) < 0.01);
}

#[test]
fn a_pin_has_its_package() {
    let rest = "V1 in 0 pulse(0 1 1n 0.1n 0.1n 5n 10n)\nT1 pad 0 far 0 z0=50 td=0.5n\n\
                C1 far 0 2p\n.tran 20p 10n 0 20p";
    let pin =
        run(&format!("B1 vdd 0 pad in file=io_cell.ibs component=Demo pin=2 typ=max\n{rest}"));
    let written = run(&format!(
        "B1 vdd 0 die in file=io_cell.ibs model=OUT typ=max\nRp die m 120m\nLp m pad 3.5n\n\
         Cp pad 0 0.7p\n{rest}"
    ));
    let miss = difference(&pin, &written, "v(far)", 0.0);
    assert!(miss < 5e-3, "{miss} V");
    let bare = run(&format!("B1 vdd 0 pad in file=io_cell.ibs model=OUT typ=max\n{rest}"));
    assert!(difference(&pin, &bare, "v(far)", 0.0) > 0.1);
}

#[test]
fn small_signals_see_the_capacitance_and_the_slope() {
    let table = run("B1 vdd 0 pad in en core file=io_cell.ibs model=IO\nV1 in 0 0\nV2 en 0 0\n\
         V3 pad 0 1.65 ac 1\n.ac lin 1 100meg 100meg");
    let current = column(&table, "i(v3)")[1].abs();
    // C_comp is 2.625 pF.
    let expected = 2.0 * std::f64::consts::PI * 100e6 * 2.625e-12;
    assert!((current / expected - 1.0).abs() < 1e-3, "{current} for {expected}");
}

#[test]
fn corners_change_strength_and_supply() {
    let levels = ["typ", "min", "max", "slow", "fast"].map(|corner| {
        let table = run(&format!(
            "B1 vdd 0 pad in file=io_cell.ibs model=OUT typ={corner}\nV1 in 0 1\nR1 pad 0 50\n.op"
        ));
        (last(&table, "v(vdd)"), last(&table, "v(pad)"))
    });
    assert!((levels[0].0 - 3.3).abs() < 1e-3 && (levels[1].0 - 3.0).abs() < 1e-3);
    assert!((levels[2].0 - 3.6).abs() < 1e-3);
    assert!(levels[1].1 < levels[0].1 && levels[0].1 < levels[2].1);
    assert!((levels[3].1 - levels[1].1).abs() < 1e-9 && (levels[4].1 - levels[2].1).abs() < 1e-9);
}

#[test]
fn supplies_of_the_circuit_can_feed_a_buffer() {
    let table = run(
        "B1 vdd 0 pad in file=io_cell.ibs model=OUT power=off\nVs supply 0 3.3\nRs supply vdd 5\n\
         V1 in 0 1\nR1 pad 0 50\n.op",
    );
    // All the current of the load comes from the supply.
    let current = last(&table, "v(pad)") / 50.0;
    assert!((3.3 - last(&table, "v(vdd)") - 5.0 * current).abs() < 1e-3);
    assert!((last(&table, "i(vs)") + current).abs() < 1e-5);
}

#[test]
fn inductances_in_both_supplies_bounce_and_come_to_rest() {
    // With shares below zero the voltages went on to teravolts.
    for corner in ["typ", "min", "max"] {
        let table = run(&format!(
            "B1 v g pad in file=io_cell.ibs model=OUT power=off typ={corner}\nVs vs 0 3.3\n\
             Ls vs v 2n\nLg g 0 2n\nV1 in 0 pulse(0 1 1n 0.1n 0.1n 5n 10n)\nC1 pad 0 20p\n\
             .tran 20p 20n"
        ));
        for name in ["v(v)", "v(g)", "v(pad)"] {
            let far = column(&table, name).iter().find(|v| !(-2.0..5.5).contains(*v));
            assert_eq!(far, None, "{name} in {corner}");
        }
        // The ground bounces when the output falls, and all is at rest 3 ns later.
        assert!(column(&table, "v(g)").iter().any(|v| *v > 0.2), "{corner}");
        assert!(value(&table, "v(g)", 20e-9).abs() < 0.02 && value(&table, "v(pad)", 5.9e-9) > 3.0);
    }
}

#[test]
fn a_sweep_switches_at_half_a_volt() {
    let table =
        run("B1 vdd 0 pad in file=io_cell.ibs model=OUT\nV1 in 0 0\nR1 pad 0 50\n.dc V1 0 1 0.1");
    let pad = column(&table, "v(pad)");
    assert!(pad[..=5].iter().all(|v| v.abs() < 0.01) && pad[6..].iter().all(|v| *v > 2.0));
}

#[test]
fn an_open_drain_pulls_only_down() {
    let table = run(
        "B1 vdd 0 pad in file=io_cell.ibs model=DRAIN\nV1 in 0 pulse(0 1 1n 0.1n 0.1n 10n 20n)\n\
         R1 pad up 50\nV2 up 0 3.3\n.tran 0.1n 20n",
    );
    assert!(value(&table, "v(pad)", 0.5e-9) < 1.2);
    assert!((value(&table, "v(pad)", 10e-9) - 3.3).abs() < 0.01);
    assert!(value(&table, "v(pad)", 19e-9) < 1.2);
}

#[test]
fn copies_share_the_work() {
    let sub = ".subckt cell p i v\nB1 v 0 p i file=io_cell.ibs component=Demo pin=2\n.ends";
    let end = "V1 in 0 pulse(0 1 1n 0.1n 0.1n 5n 10n)\n.tran 0.1n 10n 0 50p";
    let two = run(&format!("{sub}\nX1 pad in vdd cell m=2\nC1 pad 0 20p\nR1 pad 0 25\n{end}"));
    let one = run(&format!("{sub}\nX1 pad in vdd cell\nC1 pad 0 10p\nR1 pad 0 50\n{end}"));
    let miss = difference(&two, &one, "v(pad)", 0.0);
    assert!(miss < 5e-3, "{miss} V");
}

/// Runs until `points` more have been computed, from the start or from `from`.
fn go(
    session: &mut Session,
    from: Option<PausedTransient>,
    points: usize,
) -> (Table, Option<PausedTransient>) {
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
        Some(from) => session.resume_transient(&analysis, (from, false), &mut pauses, &mut run),
        None => session.begin_transient(&analysis, &mut pauses, &mut run),
    };
    (sink.into_tables().remove(0), paused.unwrap())
}

#[test]
fn a_transient_goes_on_after_a_pause_in_the_middle_of_an_edge() {
    let body = "B1 vdd 0 pad in file=io_cell.ibs model=OUT\nR1 pad 0 50\n\
                V1 in 0 pulse(0 1 1n 0.1n 0.1n 0.5n 1.7n)\n.tran 0.1n 5n";
    let (whole, _) = go(&mut load(body), None, usize::MAX);
    for points in [1, 25, 60, 100, 170] {
        let mut session = load(body);
        let (before, paused) = go(&mut session, None, points);
        let (after, _) = go(&mut session, paused, usize::MAX);
        for ((before, after), whole) in
            before.columns.iter().zip(&after.columns).zip(&whole.columns)
        {
            assert!([&before[..], after].concat() == *whole, "{points}");
        }
    }
}
