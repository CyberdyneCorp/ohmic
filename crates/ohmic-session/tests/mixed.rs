//! Circuits with digital parts, checked against results worked out by hand.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, SimError};
use ohmic_results::{Quantity, Table, interpolate};
use ohmic_session::{BatchSettings, Session};

const NS: f64 = 1e-9;

fn try_run(text: &str) -> Result<Table, SimError> {
    let (session, loaded) = Session::parse("deck.cir".into(), text.to_owned(), &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut outcome = points.remove(0).analyses.remove(0);
    outcome.error.take().map_or_else(|| Ok(outcome.tables.remove(0)), Err)
}

fn run(text: &str) -> Table {
    try_run(text).unwrap()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`: {:?}", table.info.variables))]
}

/// The times, in nanoseconds, at which a digital node changes, and its new
/// levels.
fn changes(table: &Table, name: &str) -> Vec<(f64, f64)> {
    let (time, level) = (column(table, "time"), column(table, name));
    let rows = time.iter().zip(level.windows(2));
    let changed = rows.filter(|(_, pair)| pair[0] != pair[1]);
    changed.map(|(time, pair)| (time / NS, pair[1])).collect()
}

fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!((found - expected).abs() <= tolerance, "{found} instead of {expected}");
}

fn assert_changes(table: &Table, name: &str, expected: &[(f64, f64)], tolerance: f64) {
    let found = changes(table, name);
    let agree = found.len() == expected.len()
        && found.iter().zip(expected).all(|(a, b)| a.1 == b.1 && (a.0 - b.0).abs() <= tolerance);
    assert!(agree, "{name}: {found:?} instead of {expected:?}");
}

const BRIDGES: &str = "\
bridges
Vin in 0 pwl(0 0 100n 1)
A1 [in] [d] ad
A2 d n inv
A3 [n] [out] da
Rout out 0 1k
.model ad adc_bridge(in_low=0.2 in_high=0.8 rise_delay=3n fall_delay=5n)
.model inv d_inverter(rise_delay=2n fall_delay=1n)
.model da dac_bridge(out_low=1 out_high=5 t_rise=8n t_fall=4n)
";

/// The input passes 0.2 V at 20 ns and 0.8 V at 80 ns. The output falls at 1 V
/// per nanosecond, first to the middle and then to the low level.
#[test]
fn events_have_exact_times_whatever_the_step() {
    for tran in [".tran 1n 100n", ".tran 20n 100n 0 50n"] {
        let table = run(&format!("{BRIDGES}{tran}\n.end\n"));
        assert_changes(&table, "v(d)", &[(23.0, 0.5), (83.0, 1.0)], 1e-6);
        assert_changes(&table, "v(n)", &[(24.0, 0.5), (84.0, 0.0)], 1e-6);
        let (time, out) = (column(&table, "time"), column(&table, "v(out)"));
        let points = [(10.0, 5.0), (24.0, 5.0), (25.0, 4.0), (26.0, 3.0), (60.0, 3.0), (84.0, 3.0)];
        for (at, volts) in points.into_iter().chain([(85.5, 1.5), (86.0, 1.0), (99.5, 1.0)]) {
            let found = interpolate(time, out, at * NS).unwrap();
            assert_close(found, volts, 1e-5);
        }
        // Analog steps end where the ramps begin and end.
        for corner in [24.0, 26.0, 84.0, 86.0] {
            let nearest = time.iter().map(|time| (time / NS - corner).abs()).reduce(f64::min);
            assert!(nearest.unwrap() < 1e-6, "{corner}");
        }
    }
}

#[test]
fn digital_nodes_are_columns_with_steps() {
    let table = run(&format!("{BRIDGES}.tran 1n 100n\n.end\n"));
    let node = table.info.variables.iter().find(|variable| variable.name == "v(d)").unwrap();
    assert_eq!(node.quantity, Quantity::Logic);
    let time = column(&table, "time");
    assert!(time.windows(2).all(|pair| pair[0] <= pair[1]));
    // Two rows at 23 ns, one with each level.
    let rows: Vec<_> = time.iter().zip(column(&table, "v(d)")).collect();
    let at: Vec<_> = rows.iter().filter(|(time, _)| (*time / NS - 23.0).abs() < 1e-6).collect();
    assert_eq!(at.iter().map(|(_, level)| **level).collect::<Vec<_>>(), [0.0, 0.5]);
}

/// The period of an RC oscillator that switches between 1 V and 2 V. A supply
/// of 3 V makes both halves equal.
fn half_period(tau: f64) -> f64 {
    let ramp = 1.0;
    // For 2 ns after the threshold the drive stays, then it falls for 1 ns.
    let start = 3.0 - (-2.0 / tau).exp();
    let slope = 3.0 * tau / ramp;
    let end = slope + (start - 3.0 - slope) * (-ramp / tau).exp();
    2.0 + ramp + tau * end.ln()
}

#[test]
fn an_oscillator_has_the_right_period() {
    let deck = |tran: &str| {
        format!(
            "oscillator
A1 [cap] [d] ad
.model ad adc_bridge(in_low=2 in_high=1)
A2 d n inv
.model inv d_inverter
A3 [n] [drive] da
.model da dac_bridge(out_low=0 out_high=3)
R1 drive cap 1k
C1 cap 0 100p
.ic v(cap)=0
{tran}
.end
"
        )
    };
    let expected = half_period(100.0);
    // What remains is the error of the integration, which falls with the square
    // of the step. The time of the switching adds nothing to it.
    for (tran, tolerance) in [
        (".tran 100n 2u 0 100n uic", 0.3),
        (".tran 1n 2u uic", 0.01),
        (".tran 1n 2u 0 0.1n uic", 1e-4),
    ] {
        let table = run(&deck(tran));
        let edges = changes(&table, "v(d)");
        assert!(edges.len() > 20);
        // The first half starts from 0 V and is longer.
        for pair in edges.windows(2) {
            assert_close(pair[1].0 - pair[0].0, expected, tolerance);
        }
    }
    // At rest it has no answer.
    let error = try_run(&deck(".op")).unwrap_err().to_string();
    assert!(error.contains("no operating point"), "{error}");
}

/// Five inverters with an analog node between each two.
#[test]
fn the_operating_point_goes_back_and_forth() {
    let mut deck = "chain
V1 n0 0 3
.model ad adc_bridge(in_low=1 in_high=2)
.model inv d_inverter
.model da dac_bridge(out_low=0 out_high=3)
"
    .to_owned();
    for i in 0..5 {
        let next = i + 1;
        deck +=
            &format!("A{i}a [n{i}] [d{i}] ad\nA{i}b d{i} e{i} inv\nA{i}c [e{i}] [n{next}] da\n");
        deck += &format!("R{i} n{next} 0 1k\n");
    }
    let table = run(&format!("{deck}.op\n.end\n"));
    for i in 0..=5 {
        let expected = if i % 2 == 0 { 3.0 } else { 0.0 };
        assert_close(column(&table, &format!("v(n{i})"))[0], expected, 1e-9);
    }
}

/// ngspice gives the same voltages.
#[test]
fn an_unknown_level_has_its_own_voltage() {
    let deck = |model: &str| {
        format!(
            "unknown
V1 a 0 0.5
A1 [a] [d] ad
.model ad adc_bridge
A2 [d] [out] da
R1 out 0 1k
.model da dac_bridge({model})
.op
.end
"
        )
    };
    for (model, expected) in [
        ("out_low=1 out_high=5 out_undef=2", 2.0),
        ("out_low=1 out_high=5", 3.0),
        ("out_high=5", 0.5),
    ] {
        assert_close(column(&run(&deck(model)), "v(out)")[0], expected, 1e-9);
    }
}

#[test]
fn a_sweep_remembers_the_digital_state() {
    for (sweep, expected) in [("0 3 0.25", 2.0), ("3 0 -0.25", 0.75)] {
        let table = run(&format!(
            "hysteresis
V1 a 0 0
A1 [a] [d] ad
.model ad adc_bridge(in_low=2 in_high=1)
.dc V1 {sweep}
.end
"
        ));
        let input = column(&table, "v(a)");
        let level = column(&table, "v(d)");
        let first = level.windows(2).position(|pair| pair[0] != pair[1]).unwrap() + 1;
        // Falling, the output changes at 1 V itself.
        let expected = if expected < 1.0 { 1.0 } else { expected };
        assert_close(input[first], expected, 1e-9);
    }
}

#[test]
fn a_divider_by_four_counts() {
    let table = run("counter
Vc c 0 pulse(0 1 4.5n 1n 1n 9n 20n)
A1 [c] [clk] ad
.model ad adc_bridge(in_low=0.5 in_high=0.5)
A2 n1 clk null null q1 n1 ff
A3 n2 q1 null null q2 n2 ff
.model ff d_dff(clk_delay=0.5n rise_delay=0.25n fall_delay=0.5n)
.tran 1n 170n
.end
");
    // Clock edges come at 6 ns and every 20 ns after that.
    let every = |start: f64, step: f64, delays: [f64; 2]| -> Vec<(f64, f64)> {
        let edges = (0..).map(|k| (start + step * f64::from(k), k % 2));
        let edges = edges.map(|(at, k)| (at + delays[k as usize], f64::from(1 - k)));
        edges.take_while(|(at, _)| *at < 170.0).collect()
    };
    assert_changes(&table, "v(q1)", &every(6.0, 20.0, [0.75, 1.0]), 1e-6);
    assert_changes(&table, "v(q2)", &every(6.75, 40.0, [0.75, 1.0]), 1e-6);
}

#[test]
fn a_source_plays_its_file() {
    let file = std::env::temp_dir().join(format!("ohmic-pattern-{}.txt", std::process::id()));
    std::fs::write(&file, "* time a b\n0 0s 1s\n10n 1s 1s\n25n Uz 0r\n").unwrap();
    let deck = format!(
        "pattern
R1 x 0 1
A1 [a b] src
.model src d_source(input_file=\"{}\")
.tran 1n 40n
.end
",
        file.display()
    );
    let table = run(&deck);
    std::fs::remove_file(&file).unwrap();
    assert_changes(&table, "v(a)", &[(10.0, 1.0), (25.0, 0.5)], 1e-6);
    assert_changes(&table, "v(b)", &[(25.0, 0.0)], 1e-6);
}

/// The currents and voltages that XSPICE (ngspice 47) gives for this netlist.
#[test]
fn analog_models_agree_with_xspice() {
    let table = run("models
V1 in 0 1
R1 in a 1k
A1 %i a %id(b 0) amp
A2 %vnam(v1) %v(c) amp
A3 %vd(in b) %vd(e f) amp
A4 [in b] %i g sum
A5 in h lim
R2 b 0 1k
R3 c 0 1k
R4 e 0 1k
R5 f 0 1k
R6 g 0 1
R7 h 0 1k
.model amp gain(gain=2 in_offset=1m out_offset=1u)
.model sum summer(in_offset=[1 2] in_gain=[3 4] out_gain=5 out_offset=6)
.model lim limit(gain=2 out_lower_limit=0 out_upper_limit=2 limit_range=0.1)
.op
.end
");
    for (name, expected) in [
        ("v(b)", -4.001),
        ("v(c)", 1e-6),
        ("v(e)", 5.002_001),
        ("v(f)", -5.002),
        ("v(g)", 4.02),
        ("v(h)", 1.975),
        ("i(a1#in0)", 1e-3),
    ] {
        assert_close(column(&table, name)[0], expected, 1e-6);
    }
}

const RESONATOR: &str = "\
resonator
V1 in 0 1 ac 1
A1 in out f
R1 out 0 1k
.model f s_xfer(num_coeff=[1] den_coeff=[1 0.5 1] denormalized_freq=1meg gain=2)
";

/// `2 / (p^2 + p/2 + 1)` with `p = s / 1e6`, from rest.
#[test]
fn a_transfer_function_answers_a_step() {
    let table = run(&format!("{RESONATOR}.tran 50n 20u 0 5n\n.end\n"));
    let (decay, rate) = (0.25, (1.0_f64 - 0.0625).sqrt());
    for (time, out) in column(&table, "time").iter().zip(column(&table, "v(out)")) {
        let t = time * 1e6;
        let ringing = (rate * t).cos() + decay / rate * (rate * t).sin();
        assert_close(*out, 2.0 * (1.0 - (-decay * t).exp() * ringing), 1e-5);
    }
}

/// Free ringing of `z'' / w^2 + z' / 2w + z = 0` from `z = 0.7` and `z' = 0.3 w`,
/// times 6. ngspice starts at the same 4.2 V.
#[test]
fn a_transfer_function_starts_from_its_integrators() {
    let table = run("ringing
V1 in 0 0
A1 in out f
R1 out 0 1k
.model f s_xfer(num_coeff=[6] den_coeff=[2 1 2] denormalized_freq=1meg int_ic=[0.3meg 0.7])
.tran 50n 20u 0 5n
.end
");
    let (decay, rate) = (0.25, (1.0_f64 - 0.0625).sqrt());
    for (time, out) in column(&table, "time").iter().zip(column(&table, "v(out)")) {
        let t = time * 1e6;
        let ringing = 0.7 * (rate * t).cos() + (0.3 + decay * 0.7) / rate * (rate * t).sin();
        assert_close(*out, 6.0 * (-decay * t).exp() * ringing, 1e-4);
    }
}

#[test]
fn a_transfer_function_answers_small_signals() {
    let table = run(&format!("{RESONATOR}.ac dec 5 1k 10meg\n.end\n"));
    let out = column(&table, "v(out)");
    for (row, frequency) in column(&table, "frequency").chunks(2).enumerate() {
        let w = frequency[0] * std::f64::consts::TAU / 1e6;
        let (re, im) = (1.0 - w * w, 0.5 * w);
        let size = 2.0 / (re * re + im * im);
        assert_close(out[2 * row], size * re, 1e-9);
        assert_close(out[2 * row + 1], -size * im, 1e-9);
    }
}

/// A `bidi_bridge` between the analog node `a` and the digital node `d`.
const TWO_WAYS: &str = "\
two ways
Ab [a] [d] null br
.model br bidi_bridge()
";

/// The values of ngspice 47.
#[test]
fn a_two_way_bridge_drives_what_the_digital_side_drives() {
    let bus = "\
Vd din 0 pulse(0 1 20n 0.1n 0.1n 1)
Ve en 0 pwl(0 1 60n 1 60.1n 0)
Aa [din en] [data enable] levels
At data enable d gate
.model levels adc_bridge(in_low=0.4 in_high=0.6)
.model gate d_tristate(delay=1n)
R1 a 0 10k
C1 a 0 1p
.tran 0.1n 200n
.end
";
    let table = run(&format!("{TWO_WAYS}{bus}"));
    assert_close(interpolate(&table.columns[0], column(&table, "v(a)"), 10e-9).unwrap(), 0.0, 1e-6);
    let high = interpolate(&table.columns[0], column(&table, "v(a)"), 50e-9).unwrap();
    assert_close(high, 3.2934, 1e-3);
    // The bridge drives the digital node too, with the level of the analog node. Once
    // the gate lets go, that keeps `d` up until the capacitor is empty.
    let expected = [(22.07, 0.5), (23.63, 1.0), (76.2, 0.5), (98.16, 0.0)];
    assert_changes(&table, "v(d)", &expected, 0.8);
    let end = interpolate(&table.columns[0], column(&table, "v(a)"), 200e-9).unwrap();
    assert!(end.abs() < 1e-3, "{end}");
}

/// The values of ngspice 47: a digital node that others only read does not pull the
/// analog node, whatever level the bridge finds there.
#[test]
fn a_two_way_bridge_does_not_hear_itself() {
    for (level, inverted) in [(0.0, 1.0), (0.5, 0.5), (3.3, 0.0)] {
        let text = format!(
            "{TWO_WAYS}V1 s 0 {level}\nR1 s a 100k\nAi d e inv\n.model inv d_inverter()\n\
             .op\n.tran 1n 20n\n.end\n"
        );
        let table = run(&text);
        assert_close(column(&table, "v(a)")[0], level, 1e-6);
        assert_close(column(&table, "v(e)")[0], inverted, 1e-9);
    }
}

/// Two bridges on one digital node carry a level from one analog side to the other
/// and do not hold it by themselves at the operating point.
#[test]
fn two_way_bridges_in_a_row_pass_a_level() {
    for (level, far) in [(0.0, 0.0), (3.3, 3.2353)] {
        let text = format!(
            "{TWO_WAYS}V1 s 0 {level}\nRs s a 100\nAc [c] [d] null br\nR2 c 0 1k\n.op\n.end\n"
        );
        let table = run(&text);
        assert_close(column(&table, "v(a)")[0], level, 1e-6);
        assert_close(column(&table, "v(c)")[0], far, 1e-3);
    }
}

/// A resistive level goes through the resistance `r_high`, here half of 3.3 V.
#[test]
fn a_two_way_bridge_passes_a_weak_level_weakly() {
    let table = run(&format!("{TWO_WAYS}Ap d up\n.model up d_pullup\nR1 a 0 10k\n.op\n.end\n"));
    assert_close(column(&table, "v(a)")[0], 1.65, 1e-3);
}

/// Between its two voltages the clock is neither low nor high, but it can only
/// go up once, so that the flip-flop toggles with every period.
#[test]
fn a_slow_clock_from_a_bridge_is_known() {
    let table = run("a divider
.options dialect=pspice
V1 a 0 PULSE(0 1 10n 10n 10n 40n 100n)
A1 [a one] [clk hi] ad
.model ad adc_bridge(in_low=0.1 in_high=0.9)
V2 one 0 1
V3 r 0 PULSE(1 0 1n 1n 1n 2n 1)
A2 [r] [clr] ad
U1 JKFF(1) $G_DPWR $G_DGND hi clr clk hi hi q qb fast io
.model fast ueff
.model io uio
.tran 1n 500n
.end
");
    // Unknown for as long as the clock takes, then the other level.
    let levels: Vec<_> = changes(&table, "v(q)").into_iter().filter(|edge| edge.0 > 5.0).collect();
    let expected = [1.0, 0.0, 1.0, 0.0, 1.0].into_iter().enumerate().flat_map(|(period, level)| {
        let end = 70.0 + 100.0 * period as f64;
        [(end - 8.0, 0.5), (end, level)]
    });
    let expected: Vec<_> = expected.collect();
    assert_eq!(levels.len(), expected.len(), "{levels:?}");
    for (found, expected) in levels.iter().zip(&expected) {
        assert_eq!(found.1, expected.1, "{levels:?}");
        assert_close(found.0, expected.0, 0.01);
    }
}
