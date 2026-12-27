//! Digital code models against ngspice 47.
//!
//! Each netlist in `files/digital` has a file beside it with the levels that
//! ngspice printed with `eprint`.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{BatchSettings, Session};

fn run(path: &Path) -> Table {
    run_text(path, std::fs::read_to_string(path).unwrap())
}

fn run_text(path: &Path, text: String) -> Table {
    let (session, loaded) = Session::parse(path.to_owned(), text, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    points.remove(0).analyses.remove(0).tables.remove(0)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`"))]
}

/// The first level and every change, as `time:level` with times in nanoseconds.
fn history(table: &Table, node: &str) -> Vec<(f64, char)> {
    let (times, levels) = (column(table, "time"), column(table, &format!("v({node})")));
    let letter = |level: f64| match level {
        0.0 => '0',
        1.0 => '1',
        _ => 'U',
    };
    let mut found = vec![(0.0, letter(levels[0]))];
    for (time, &level) in times.iter().zip(levels) {
        if found[found.len() - 1].1 != letter(level) {
            found.push((time / 1e-9, letter(level)));
        }
    }
    found
}

fn assert_like_ngspice(name: &str) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/digital");
    let table = run(&folder.join(format!("{name}.cir")));
    let expected = std::fs::read_to_string(folder.join(format!("{name}.ngspice"))).unwrap();
    for line in expected.lines().filter(|line| !line.starts_with('*')) {
        let mut words = line.split(' ');
        let node = words.next().unwrap();
        let expected: Vec<(f64, char)> = words
            .map(|word| {
                let (time, level) = word.split_once(':').unwrap();
                (time.parse().unwrap(), level.chars().next().unwrap())
            })
            .collect();
        let found = history(&table, node);
        let agree = found.len() == expected.len()
            && found.iter().zip(&expected).all(|(a, b)| a.1 == b.1 && (a.0 - b.0).abs() < 1e-3);
        assert!(agree, "{name}, {node}: {found:?} instead of {expected:?}");
    }
}

#[test]
fn flip_flops_and_latches() {
    assert_like_ngspice("flops");
}

#[test]
fn dividers_tables_and_state_machines() {
    assert_like_ngspice("logic");
}

#[test]
fn memories() {
    assert_like_ngspice("ram");
}

fn assert_history(table: &Table, node: &str, expected: &[(f64, char)]) {
    let found = history(table, node);
    let agree = found.len() == expected.len()
        && found.iter().zip(expected).all(|(a, b)| a.1 == b.1 && (a.0 - b.0).abs() < 1e-3);
    assert!(agree, "{node}: {found:?} instead of {expected:?}");
}

/// The input rises through the range in 1 us, so that each step of the number
/// takes 250 ns. ngspice 47 switches at the same inputs.
#[test]
fn a_converter_with_two_bits() {
    let text = "converter
v1 a 0 pwl(0 -0.2 1.4u 1.2)
r1 a 0 1
a1 [a] [b1 b0] up
a2 [a] [c1 c0] down
.model up adc_bridge(in_low=0 in_high=1 rise_delay=5n fall_delay=20n)
.model down adc_bridge(in_low=1 in_high=0)
.tran 10n 1.4u
.end
";
    let table = run_text(Path::new("deck.cir"), text.to_owned());
    assert_history(&table, "b1", &[(0.0, '0'), (705.0, '1')]);
    assert_history(&table, "b0", &[(0.0, '0'), (455.0, '1'), (720.0, '0'), (955.0, '1')]);
    assert_history(&table, "c1", &[(0.0, '1'), (701.0, '0')]);
    assert_history(&table, "c0", &[(0.0, '1'), (451.0, '0'), (701.0, '1'), (951.0, '0')]);
}

/// At 0.5 V the first oscillator runs at 1.5 MHz, a quarter of a period ahead. The
/// control of the second one rises from 0 to 1 V in 10 us, so that its phase is
/// `0.1 t + 0.045 t^2` with `t` in microseconds. The duty of the third one is
/// `t / 10`, and its output rises where that and the phase add up to a period.
#[test]
fn digital_oscillators() {
    let text = "oscillators
v1 c 0 0.5
v2 r 0 pwl(0 0 10u 1)
v3 s 0 pwl(0 -1 10u 1)
a1 c o1 steady
a2 r o2 sweep
a3 s o3 pulses
.model steady d_osc(duty_cycle=0.4 init_phase=90 rise_delay=10n fall_delay=20n)
.model sweep d_osc(freq_array=[1e5 1e6])
.model pulses d_pwm
.tran 10n 3u
.end
";
    let table = run_text(Path::new("deck.cir"), text.to_owned());
    let periods = |phase: f64| phase / 1.5 * 1e3;
    let expected = [0.35, 0.75, 1.35, 1.75, 2.35, 2.75, 3.35, 3.75, 4.35].map(periods);
    let delayed = expected
        .iter()
        .enumerate()
        .map(|(index, time)| if index % 2 == 0 { (time + 10.0, '1') } else { (time + 20.0, '0') });
    let expected: Vec<_> = std::iter::once((0.0, '0')).chain(delayed).collect();
    assert_history(&table, "o1", &expected);
    let half = ((0.1_f64.powi(2) + 4.0 * 0.045 * 0.5).sqrt() - 0.1) / 0.09;
    let found = history(&table, "o2");
    assert!(found.len() == 2 && (found[1].0 - 1e3 * half - 1.0).abs() < 0.5, "{found:?}");
    let rise = |period: f64| period / 1.1 * 1e3 + 1.0;
    let expected = [
        (0.0, '0'),
        (rise(1.0), '1'),
        (1001.0, '0'),
        (rise(2.0), '1'),
        (2001.0, '0'),
        (rise(3.0), '1'),
    ];
    assert_history(&table, "o3", &expected);
}

/// A level becomes a number, waits for the next clock, is scaled and becomes a
/// voltage. ngspice 47 gives the same numbers at the same times, except that a
/// gain leaves its `ic` there after twice its delay.
const NUMBERS: &str = "numbers
v1 a 0 pwl(0 0 20n 0 20.001n 1)
v2 b 0 pulse(0 1 9.999n 1p 1p 10n 20n)
r1 a b 1k
a1 [a b] [d c] ad
.model ad adc_bridge(in_low=0.5 in_high=0.5 rise_delay=1p fall_delay=1p)
a2 d null x number
.model number d_to_real(zero=-1 one=2 delay=2n)
a3 x c y wait
.model wait real_delay(delay=3n)
a4 y w scale
.model scale real_gain(in_offset=0.5 gain=3 out_offset=1 delay=1n ic=7)
a5 ~x s sum
a6 y s sum
.model sum real_gain
a7 w out bridge
.model bridge real_to_v(gain=0.5 transition_time=4n)
r2 out 0 1k
";

fn assert_numbers(table: &Table, node: &str, expected: &[(f64, f64)]) {
    let (times, values) = (column(table, "time"), column(table, node));
    let mut found = vec![(0.0, values[0])];
    for (time, &value) in times.iter().zip(values) {
        if found[found.len() - 1].1 != value {
            found.push((time / 1e-9, value));
        }
    }
    let agree = found.len() == expected.len()
        && found.iter().zip(expected).all(|(a, b)| a.1 == b.1 && (a.0 - b.0).abs() < 0.01);
    assert!(agree, "{node}: {found:?} instead of {expected:?}");
}

#[test]
fn numbers_instead_of_levels() {
    let text = format!("{NUMBERS}.tran 1n 50n\n.end\n");
    let table = run_text(Path::new("deck.cir"), text);
    assert_numbers(&table, "v(x)", &[(0.0, -1.0), (22.0, 2.0)]);
    // The clock rises at 10 ns, 30 ns and 50 ns.
    assert_numbers(&table, "v(y)", &[(0.0, 0.0), (13.0, -1.0), (33.0, 2.0)]);
    assert_numbers(&table, "v(w)", &[(0.0, 7.0), (1.0, 2.5), (14.0, -0.5), (34.0, 8.5)]);
    let sum = [(0.0, 0.0), (1.0, 1.0), (14.0, 0.0), (23.0, -3.0), (34.0, 0.0)];
    assert_numbers(&table, "v(s)", &sum);
    let (times, output) = (column(&table, "time"), column(&table, "v(out)"));
    let ramps = [(0.5, 3.5), (3.0, 2.375), (10.0, 1.25), (16.0, 0.5), (30.0, -0.25), (36.0, 2.0)];
    for (time, volts) in ramps {
        let found = ohmic_results::interpolate(times, output, time * 1e-9).unwrap();
        assert!((found - volts).abs() < 5e-3, "{found} instead of {volts} at {time}");
    }
}

#[test]
fn memories_have_a_limit_together() {
    let address = |ram: usize| (0..24).map(|line| format!("a{ram}_{line} ")).collect::<String>();
    let rams = |count: usize| {
        let ram = |i| format!("a{i} [d{i}] [q{i}] [{}] w{i} [s{i}] m\n", address(i));
        let text = (0..count).map(ram).collect::<String>();
        format!("t\n{text}.model m d_ram\n.op\n.end\n")
    };
    let load = |count| Session::parse("deck.cir".into(), rams(count), &[]);
    assert!(load(4).0.is_some());
    let (session, loaded) = load(5);
    assert!(session.is_none());
    let found = format!("{:?}", loaded.diagnostics);
    assert!(found.contains("all memories together have up to 67108864 bits"), "{found}");
}

/// At rest every device has its starting value.
#[test]
fn numbers_at_rest() {
    let text = format!("{NUMBERS}.op\n.end\n");
    let table = run_text(Path::new("deck.cir"), text);
    for (node, expected) in [("x", -1.0), ("y", 0.0), ("w", 7.0), ("out", 3.5)] {
        assert_eq!(column(&table, &format!("v({node})")), [expected], "{node}");
    }
}
