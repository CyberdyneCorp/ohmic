//! Analog code models in whole circuits. The numbers are worked out by hand, or
//! come from ngspice 47 where a comment says so.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, SimError};
use ohmic_results::{Table, interpolate};
use ohmic_session::{BatchSettings, Changes, Session};

/// Loads a netlist without its title and end, or returns what is wrong with it.
fn load(text: &str) -> Result<Session, Vec<String>> {
    let text = format!("code models\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    session.ok_or_else(|| loaded.diagnostics.iter().map(|found| found.message.clone()).collect())
}

fn try_run(text: &str) -> Result<Table, SimError> {
    let session = load(text).unwrap_or_else(|found| panic!("{found:?}"));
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

/// The value of a signal at a place on the scale.
fn at(table: &Table, name: &str, x: f64) -> f64 {
    interpolate(&table.columns[0], column(table, name), x).unwrap()
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!((found - expected).abs() <= tolerance, "{found} instead of {expected}");
}

/// One of each model that follows its input at once.
const STATIC: &str = "\
V1 in 0 {vin} ac 1
V2 b 0 0.5
V3 p 0 2
V4 n 0 -1.5
V5 s 0 1
R0 in x 1k
A1 [in b %i x] mult mult
A2 in b divide divide
A3 in p n climit climit
A4 in p n ilimit ilimit
A5 in pwl pwl
A6 [in 0 b 0] %vd or 0 or
A7 in hyst hyst
A8 in (as 0) aswitch
A9 (in 0) (ps 0) pswitch
A10 z 0 zener
A11 b in %i divided divide
R1 mult 0 1k
R2 divide 0 1k
R3 climit 0 1k
R4 ilimit 0 1k
R5 pwl 0 1k
R6 or 0 1k
R7 hyst 0 1k
R8 as s 1k
R9 ps s 1k
R10 in z 100
R11 divided 0 1k
.model mult mult(in_offset=[0.1 0.2 1m] in_gain=[2 3 1000] out_gain=0.5 out_offset=0.25)
.model divide divide(num_offset=0.5 den_gain=2 den_lower_limit=0.4 den_domain=0.2 out_gain=3)
.model climit climit(gain=1.5 upper_delta=0.1 lower_delta=0.2 limit_range=0.3)
.model ilimit ilimit(gain=2 r_out_source=100 r_out_sink=200 i_limit_source=1.2m i_limit_sink=0.9m
+ v_pwr_range=0.5 i_source_range=0.3m i_sink_range=0.3m r_out_domain=0.1)
.model pwl pwl(x_array=[-1 0 1 2] y_array=[1 0 2 2.5] input_domain=0.2)
.model or multi_input_pwl(x=[-1 0 1] y=[0 1 3] model=\"or\")
.model hyst hyst(in_low=-0.5 hyst=0.3 out_upper_limit=2 input_domain=0.1)
.model aswitch aswitch(cntl_on=1.5 r_off=1meg r_on=10)
.model pswitch pswitch(cntl_on=1.5 r_off=1meg r_on=10)
.model zener zener(v_breakdown=1.2 i_breakdown=1m r_breakdown=50 n_forward=1.3)
";

/// The outputs of these models.
const OUTPUTS: [&str; 11] = [
    "v(mult)",
    "v(divide)",
    "v(climit)",
    "v(ilimit)",
    "v(pwl)",
    "v(or)",
    "v(hyst)",
    "v(as)",
    "v(ps)",
    "v(z)",
    "v(divided)",
];

fn static_deck(input: f64, analysis: &str) -> String {
    format!("{}{analysis}", STATIC.replace("{vin}", &input.to_string()))
}

/// The numbers are those of ngspice 47, which finds no operating point for some
/// other inputs.
#[test]
fn operating_points_agree_with_xspice() {
    for (input, expected) in [
        (-2.0, [4.24, -4.5, -1.3, -0.9, 2.0, 2.0, 0.0, 1.0, 0.999_001, -1.297_468, 750.0]),
        (
            -0.55,
            [
                -0.175_25,
                -0.15,
                -0.825,
                -0.883_307,
                0.55,
                2.0,
                0.0,
                0.999_985,
                0.999_001,
                -0.549_954,
                2_727.272_727,
            ],
        ),
        (
            0.95,
            [
                4.549_75,
                4.35,
                1.425,
                1.2,
                1.857_812,
                2.9,
                1.533_333,
                0.405_219,
                0.250_356,
                0.727_473,
                -1_578.947_368,
            ],
        ),
        (
            1.9,
            [12.43, 7.2, 1.9, 1.2, 2.45, 3.0, 2.0, 0.000_464, 0.009_901, 0.782_041, -789.473_684],
        ),
    ] {
        let table = run(&static_deck(input, ".op"));
        for (name, expected) in OUTPUTS.iter().zip(expected) {
            assert_close(column(&table, name)[0], expected, 1e-6 * expected.abs().max(1.0));
        }
    }
}

#[test]
fn small_signals_match_differences() {
    for input in [-1.05, -0.3, 0.12, 0.35, 0.47, 0.97, 1.4] {
        let small = run(&static_deck(input, ".ac lin 1 1 1"));
        let step = 1e-5;
        let options = ".options reltol=1e-9 vntol=1e-12 abstol=1e-15\n.op";
        let [up, down] = [step, -step].map(|by| run(&static_deck(input + by, options)));
        for name in OUTPUTS {
            let slope = (column(&up, name)[0] - column(&down, name)[0]) / (2.0 * step);
            let [re, im] = column(&small, name)[..2] else { panic!("no complex number") };
            let tolerance = 1e-4 * slope.abs().max(1.0);
            assert!((re - slope).abs() <= tolerance, "{name} at {input}: {re} instead of {slope}");
            assert_close(im, 0.0, 1e-12);
        }
    }
}

/// What does not go to the load goes to neither supply.
#[test]
fn a_limited_amplifier_draws_its_current_from_one_supply() {
    for (load, positive, negative) in [(1e3_f64, 1e-3, 0.0), (-1e3, 0.0, 1e-3), (1.0, 2e-3, 0.0)] {
        let table = run(&format!(
            "V1 in 0 {}
V2 p 0 5
V3 n 0 -5
A1 in p n out a
R1 out 0 {}
.model a ilimit(r_out_source=1u r_out_sink=1u i_limit_source=2m i_limit_sink=2m)
.op",
            load.signum(),
            load.abs()
        ));
        assert_close(column(&table, "i(v2)")[0], -positive, 1e-9);
        assert_close(column(&table, "i(v3)")[0], negative, 1e-9);
    }
}

#[test]
fn open_ports_have_their_own_meaning() {
    let table = run("V1 in 0 1
A1 in null null out a
R1 out 0 1k
.model a ilimit(gain=50 i_limit_source=1 r_out_source=1000)
.op");
    // No supply, no limit.
    assert_close(column(&table, "v(out)")[0], 25.0, 1e-6);
    let found = load("V1 a 0 1\nA1 a null m\n.model m pwl(x_array=[0 1] y_array=[0 1])\n.op");
    assert_eq!(found.err().unwrap(), ["the port `out` cannot be left open"]);
}

/// The integral passes the limit by the range, 0.1. When the input changes its sign after 1 ms, it
/// has to come back that far before the output is what it would be without a limit.
#[test]
fn an_integrator_does_not_wind_up() {
    let table = run("V1 in 0 pwl(0 1 1m 1 1.0001m -1)
A1 in out m
R1 out 0 1k
.model m int(gain=1000 out_ic=0.1 out_lower_limit=-0.5 out_upper_limit=0.5 limit_range=0.1)
.tran 10u 3m");
    for (time, expected) in [
        (0.0, 0.1),
        (0.2e-3, 0.3),
        (0.4e-3, 0.475),
        (0.9e-3, 0.5),
        (1.1e-3, 0.475),
        (1.6e-3, 0.0),
        (2.9e-3, -0.5),
    ] {
        assert_close(at(&table, "v(out)", time), expected, 3e-4);
    }
}

/// The steps are long, so that a rate from before the limit would show: half a step of it is 0.0375.
/// ngspice 47 gives the same values.
#[test]
fn an_integrator_leaves_its_limit_on_time_with_any_step() {
    for method in ["trap", "gear"] {
        for (step, input, limits) in [
            ("100u", "0 1", "out_lower_limit=-0.5 out_upper_limit=0.5"),
            ("10u", "0 1", "out_lower_limit=-0.5 out_upper_limit=0.5"),
            ("100u", "0 -1", "out_lower_limit=-0.5 out_upper_limit=0.5"),
        ] {
            let sign = if input == "0 1" { 1.0 } else { -1.0 };
            let table = run(&format!(
                "V1 in 0 pulse({input} 1m 1n 1n 1m 4m)
A1 in o m
R1 o 0 1k
.model m int(in_offset={} gain=1000 out_ic={} {limits})
.options method={method}
.tran {step} 4m",
                -0.25 * sign,
                0.3 * sign
            ));
            for (time, expected) in
                [(1e-3, 0.05), (1.4e-3, 0.35), (1.9e-3, 0.5), (2.2e-3, 0.45), (3e-3, 0.25)]
            {
                assert_close(at(&table, "v(o)", time), sign * expected, 1e-5);
            }
        }
    }
}

/// Here the input leaves zero smoothly. The integral stands from the time at which it has reached
/// the limit until the input changes its sign after 0.5 ms, and follows the cosine from there.
#[test]
fn an_integrator_leaves_its_limit_with_a_smooth_input() {
    let table = run("V1 in 0 sin(0 1 1k)
A1 in o m
R1 o 0 1k
.model m int(gain=6283.185307 out_lower_limit=-1.2 out_upper_limit=1.2 limit_range=1u)
.tran 10u 1m 0 10u");
    for (time, expected) in [(0.2e-3, 0.691), (0.4e-3, 1.2), (0.75e-3, 0.2), (0.9e-3, -0.609)] {
        assert_close(at(&table, "v(o)", time), expected, 2e-3);
    }
}

#[test]
fn integrals_and_derivatives_have_their_phase() {
    let table = run("V1 in 0 0.3 ac 1
A1 in y i
A2 in d d
R1 y 0 1k
R2 d 0 1k
.model i int(gain=100 out_lower_limit=-1 out_upper_limit=1)
.model d d_dt(gain=1m)
.ac dec 1 1 10k");
    for (row, frequency) in column(&table, "frequency").chunks(2).enumerate() {
        let omega = std::f64::consts::TAU * frequency[0];
        let pair = |name: &str| [column(&table, name)[2 * row], column(&table, name)[2 * row + 1]];
        assert_close(pair("v(y)")[1] * omega, -100.0, 1e-9);
        assert_close(pair("v(d)")[1] / omega, 1e-3, 1e-12);
        assert_close(pair("v(y)")[0], 0.0, 1e-9);
        assert_close(pair("v(d)")[0], 0.0, 1e-9);
    }
}

#[test]
fn a_derivative_follows_a_wave() {
    let table = run("V1 in 0 sin(0 1 1k)
A1 in out m
R1 out 0 1k
.model m d_dt(gain=1m out_offset=1 out_lower_limit=-4 out_upper_limit=8)
.tran 5u 2m 0 5u");
    for time in [0.1e-3, 0.4e-3, 0.9e-3, 1.45e-3] {
        let angle = std::f64::consts::TAU * 1e3 * time;
        let expected = (1.0 + std::f64::consts::TAU * angle.cos()).clamp(-4.0, 8.0);
        assert_close(at(&table, "v(out)", time), expected, 5e-3);
    }
}

#[test]
fn a_slew_rate_limits_both_edges() {
    let table = run("V1 in 0 pulse(0 1 1u 1n 1n 5u)
A1 in out m
R1 out 0 1k
.model m slew(rise_slope=0.5meg fall_slope=0.25meg)
.tran 50n 12u 0 50n");
    for (time, expected) in [(1e-6, 0.0), (2e-6, 0.5), (4e-6, 1.0), (8e-6, 0.5), (11e-6, 0.0)] {
        assert_close(at(&table, "v(out)", time), expected, 0.02);
    }
}

#[test]
fn hysteresis_depends_on_the_direction() {
    let table = run("V1 in 0 pwl(0 -1 1 2 2 -1)
A1 in out m
R1 out 0 1k
.model m hyst(hyst=0.25 out_upper_limit=4)
.tran 10m 2 0 10m");
    // The input is 0.5 on the way up and on the way down.
    assert_close(at(&table, "v(out)", 0.5), 1.0, 1e-6);
    assert_close(at(&table, "v(out)", 1.5), 3.0, 1e-6);
    assert_close(at(&table, "v(out)", 0.0), 0.0, 1e-6);
    assert_close(at(&table, "v(out)", 2.0), 0.0, 1e-6);
}

/// The frequency goes from 1 kHz to 3 kHz, so that the phase is a parabola.
const CHIRP: &str = "V1 in 0 pwl(0 0 10m 1)
R1 out 0 1k
A1 in out m
";

fn chirp_phase(time: f64) -> f64 {
    1e3 * time + 1e5 * time * time
}

/// No largest step is given, so the sine itself has to ask for enough points.
#[test]
fn a_sine_needs_no_help_with_its_step() {
    let table = run(&format!(
        "{CHIRP}.model m sine(cntl_array=[0 1] freq_array=[1k 3k] out_low=1 out_high=5)
.tran 1m 10m"
    ));
    for (time, out) in column(&table, "time").iter().zip(column(&table, "v(out)")) {
        let expected = 3.0 + 2.0 * (std::f64::consts::TAU * chirp_phase(*time)).sin();
        assert_close(*out, expected, 2e-3);
    }
    assert!(column(&table, "time").len() > 150);
}

#[test]
fn a_triangle_has_its_corners() {
    let table = run(&format!(
        "{CHIRP}.model m triangle(cntl_array=[0 1] freq_array=[1k 3k] out_low=0 out_high=5 \
         duty_cycle=0.2)
.tran 1m 10m"
    ));
    let out = column(&table, "v(out)");
    for (time, out) in column(&table, "time").iter().zip(out) {
        let share = chirp_phase(*time).fract();
        let expected = if share < 0.2 { 25.0 * share } else { 6.25 * (1.0 - share) };
        assert_close(*out, expected, 2e-3);
    }
    let highest = out.iter().copied().fold(0.0, f64::max);
    assert_close(highest, 5.0, 1e-3);
}

/// Low for 0.6 of the period, then high, with ramps of 10 us and 40 us.
#[test]
fn a_square_has_its_edges() {
    let table = run("V1 in 0 1
R1 out 0 1k
A1 in out m
.model m square(freq_array=[1k 1k] out_low=-1 out_high=1 duty_cycle=0.4 rise_time=10u fall_time=40u)
.tran 100u 3m");
    for (time, expected) in [
        (0.3e-3, -1.0),
        (0.6e-3, -1.0),
        (0.605e-3, 0.0),
        (0.61e-3, 1.0),
        (1.0e-3, 1.0),
        (1.02e-3, 0.0),
        (1.04e-3, -1.0),
        (2.605e-3, 0.0),
    ] {
        assert_close(at(&table, "v(out)", time), expected, 1e-3);
    }
}

/// The clock passes 0.5 at 1.05 ms and again at 2.05 ms and so on. The width of
/// the pulse follows the control, 100 us per volt.
#[test]
fn a_pulse_starts_after_an_edge() {
    let deck = |ports: &str, more: &str| {
        run(&format!(
            "V1 clk 0 pulse(0 1 1m 100u 100u 300u 1m)
V2 c 0 2
V3 clear 0 pwl(0 0 2.2m 0 2.3m 1 2.4m 0)
A1 clk {ports} out m
R1 out 0 1k
.model m oneshot(cntl_array=[0 1] pw_array=[0 100u] rise_delay=20u rise_time=10u fall_delay=30u
+ fall_time=40u {more})
.tran 100u 3m"
        ))
    };
    let check = |table: &Table, points: &[(f64, f64)]| {
        for (time, expected) in points {
            assert_close(at(table, "v(out)", time * 1e-3), *expected, 1e-3);
        }
    };
    // Up from 1.07 to 1.08, and down from 1.08 + 0.2 + 0.03 to 1.35.
    let rising = [(1.07, 0.0), (1.075, 0.5), (1.08, 1.0), (1.31, 1.0), (1.33, 0.5), (1.35, 0.0)];
    check(&deck("c null", ""), &rising);
    check(&deck("c null", ""), &[(2.075, 0.5), (2.33, 0.5)]);
    // The clock falls through 0.5 at 1.45 ms.
    check(&deck("c null", "pos_edge_trig=false"), &[(1.33, 0.0), (1.475, 0.5), (1.73, 0.5)]);
    // Without a control the width is that at 0 V.
    check(&deck("null null", ""), &[(1.075, 0.5), (1.11, 1.0), (1.13, 0.5)]);
    // The clear passes 0.5 at 2.25 ms.
    check(&deck("c clear", ""), &[(1.33, 0.5), (2.25, 1.0), (2.27, 0.5), (2.3, 0.0)]);
}

#[test]
fn a_delay_keeps_the_shape() {
    let table = run("V1 in 0 pulse(0 1 1u 100n 200n 2u)
A1 in out m
R1 out 0 1k
.model m delay(delay=1.5u)
.tran 100n 8u");
    for (time, expected) in
        [(2.5e-6, 0.0), (2.55e-6, 0.5), (2.6e-6, 1.0), (4.6e-6, 1.0), (4.7e-6, 0.5), (4.8e-6, 0.0)]
    {
        assert_close(at(&table, "v(out)", time), expected, 1e-6);
    }
}

/// The delay goes from 0.1 ms to 0.3 ms while the control rises.
#[test]
fn a_control_changes_a_delay() {
    let deck = |model: &str| {
        run(&format!(
            "V1 in 0 sin(0 1 1k)
V2 c 0 pwl(0 0 4m 1)
A1 in out c m
R1 out 0 1k
.model m delay(has_delay_cnt=true {model})
.tran 5u 4m 0 5u"
        ))
    };
    let check = |table: &Table, delay: &dyn Fn(f64) -> f64| {
        for time in [0.5e-3, 1.3e-3, 2.8e-3, 3.9e-3] {
            let angle = std::f64::consts::TAU * 1e3 * (time - delay(time));
            assert_close(at(table, "v(out)", time), angle.sin(), 1e-3);
        }
    };
    check(&deck("delmin=0.1m delmax=0.3m"), &|time| 0.1e-3 + 0.2e-3 * time / 4e-3);
    // Without `delmax` a control of 1 asks for all of the analysis, as in ngspice.
    check(&deck(""), &|time| time);
}

#[test]
fn a_delay_turns_the_phase() {
    let deck = "V1 in 0 0.5 ac 1
A1 in out m
R1 out 0 1k
.model m delay(delay=10u)
";
    let table = run(&format!("{deck}.ac dec 3 100 1meg"));
    for (row, frequency) in column(&table, "frequency").chunks(2).enumerate() {
        let angle = std::f64::consts::TAU * frequency[0] * 10e-6;
        let out = &column(&table, "v(out)")[2 * row..];
        assert_close(out[0], angle.cos(), 1e-12);
        assert_close(out[1], -angle.sin(), 1e-12);
    }
    let error = try_run(&format!("{deck}.pz in 0 out 0 vol pz")).unwrap_err();
    assert!(error.to_string().contains("cannot handle a delay"), "{error}");
}

/// Two windings of 100 and 50 turns on a core with a permeance of 2 uH. The
/// second one has the opposite sense.
const TRANSFORMER: &str = "V1 in 0 0 ac 1 sin(0 1 1k)
R1 in p 10
A1 (p 0) (m1 0) first
A2 (out 0) (m1 m2) second
A3 (m2 0) core
R2 out 0 100
.model first lcouple(num_turns=100)
.model second lcouple(num_turns=50)
.model core core(h_array=[-1000 0 1000] b_array=[-2 0 2] area=1e-4 length=0.1)
";

/// `flux * (1 + s P (N1^2 / R1 + N2^2 / R2)) = P N1 V / R1`, and the output is
/// `-s N2 flux`.
#[test]
fn a_transformer_has_a_lowest_frequency() {
    let table = run(&format!("{TRANSFORMER}.ac dec 2 1 100k"));
    for (row, frequency) in column(&table, "frequency").chunks(2).enumerate() {
        let omega = std::f64::consts::TAU * frequency[0];
        let (gain, tau) = (1e-3, 2.05e-3);
        let size = -omega * gain / (1.0 + (omega * tau).powi(2));
        let out = &column(&table, "v(out)")[2 * row..];
        assert_close(out[0], size * omega * tau, 1e-9);
        assert_close(out[1], size, 1e-9);
    }
    let table = run(&format!("{TRANSFORMER}.tran 10u 20m 15m 10u"));
    let highest = column(&table, "v(out)").iter().copied().fold(0.0, f64::max);
    let ratio = std::f64::consts::TAU * 2.05;
    assert_close(highest, ratio / 2.05 / ratio.hypot(1.0), 1e-3);
}

/// Far beyond its last point the flux hardly grows, so the voltage collapses.
#[test]
fn a_core_saturates() {
    let table = run("I1 0 p sin(0 2 1k)
A1 (p 0) (m 0) w
A2 (m 0) core
R1 p 0 1meg
.model w lcouple(num_turns=100)
.model core core(h_array=[-1100 -1000 1000 1100] b_array=[-2 -2 2 2] area=1e-4 length=0.1)
.options method=gear
.tran 2u 1m 0 2u");
    // 1000 A/m is reached at 1 A. Below it is 20 mH, above nothing.
    let slope = |time: f64| {
        20e-3 * 2.0 * std::f64::consts::TAU * 1e3 * (std::f64::consts::TAU * 1e3 * time).cos()
    };
    assert_close(at(&table, "v(p)", 0.05e-3), slope(0.05e-3), 1.0);
    assert_close(at(&table, "v(p)", 0.2e-3), 0.0, 1e-3);
    assert_close(at(&table, "v(p)", 0.5e-3), slope(0.5e-3), 1.0);
}

#[test]
fn stores_start_with_their_value() {
    let table = run("V1 a 0 1
R1 a c 1k
A1 (c 0) cap
R2 a l 1k
A2 (l 0) ind
.model cap capacitoric(c=1u ic=0.4)
.model ind inductoric(l=1 ic=0.4m)
.tran 10u 5m 0 10u");
    for time in [0.0_f64, 0.5e-3, 2e-3, 4e-3] {
        let decay = 0.6 * (-time / 1e-3).exp();
        assert_close(at(&table, "v(c)", time), 1.0 - decay, 1e-4);
        assert_close(at(&table, "v(l)", time), decay, 1e-4);
        assert_close(at(&table, "i(a2)", time), 1e-3 * (1.0 - decay), 1e-7);
    }
}

#[test]
fn meters_look_through_probes_and_subcircuits() {
    let table = run("V1 a 0 1
R1 a b 1k
C1 b 0 1n
V2 b c 0
C2 a c 2n m=3
C3 b c 50n
X1 c part
L1 c d 4m
L2 0 d 12m
A1 c mc c
A2 d ml l
A3 a none l
R2 mc 0 1k
R3 ml 0 1k
R4 none 0 1k
.subckt part x
C1 x 0 10n
.ends
.model c cmeter(gain=1e9)
.model l lmeter(gain=1e3)
.op");
    assert_close(column(&table, "v(mc)")[0], 17.0, 1e-9);
    assert_close(column(&table, "v(ml)")[0], 3.0, 1e-9);
    assert_close(column(&table, "v(none)")[0], 1e15, 1.0);
}

/// What a meter shows is what the simulation uses. The numbers are those of ngspice 47, but for `m`,
/// which it leaves out.
#[test]
fn meters_see_everything_that_changes_a_value() {
    let elements = [
        ("C1 a 0 1n scale=2", "c", 2.0),
        ("C1 a 0 1n tc1=0.01 temp=127", "c", 2.0),
        ("C1 a 0 1n tc1=0.01 dtemp=50 m=3", "c", 4.5),
        ("C1 a 0 cm l=10u w=100u temp=77", "c", 2e-3),
        ("C1 a 0 cd", "c", 3.0),
        ("L1 a 0 1m scale=3", "l", 3.0),
        ("L1 a 0 1m tc1=0.01 temp=127", "l", 2.0),
        ("L1 a 0 1m m=2", "l", 0.5),
    ];
    let deck = |element: &str, model: &str, rest: &str| {
        run(&format!(
            "V1 in 0 1\nR1 in a 1k\n{element}\nA1 a o {model}\nR2 o 0 1k\n\
             .model cm c(cj=1m tc1=0.02)\n.model cd c(cap=3n)\n\
             .model c cmeter(gain=1e9)\n.model l lmeter(gain=1e3)\n{rest}"
        ))
    };
    for (element, model, expected) in elements {
        let table = deck(element, model, ".op");
        assert_close(column(&table, "v(o)")[0], expected, 1e-9);
    }
    for (rest, expected) in [
        (".temp 77\n.op", &[1.5][..]),
        (".options tnom=17\n.op", &[1.1]),
        (".dc temp 27 127 50", &[1.0, 1.5, 2.0]),
    ] {
        let table = deck("C1 a 0 1n tc1=0.01", "c", rest);
        let found = column(&table, "v(o)");
        assert_eq!(found.len(), expected.len());
        found.iter().zip(expected).for_each(|(found, expected)| {
            assert_close(*found, *expected, 1e-9);
        });
    }
}

/// The numbers are those of ngspice 47. The resistors at the output make no
/// noise there, as voltage sources hold it.
#[test]
fn an_amplifier_makes_noise() {
    let deck = "V1 in 0 1 ac 1
R1 in a 1k
A1 a out m
R2 out 0 1k
.model m gain(gain=5 noise_voltage=2u noise_current=1n noise_corner=1k noise_exponent=1.2)
.noise v(out) v1 dec 1 10 100k";
    let table = run(deck);
    for (row, frequency) in column(&table, "frequency").iter().enumerate() {
        let growth = 1.0 + (1e3 / frequency).powf(1.2);
        let boltzmann = 1.380_649e-23;
        let resistor = 4.0 * boltzmann * 300.15 * 1e3 * 25.0;
        let expected = (4e-12 + 1e-18 * 1e6 * 25.0) * growth + resistor;
        let found = column(&table, "onoise_spectrum")[row];
        assert_close(found / expected.sqrt(), 1.0, 1e-6);
        assert_close(column(&table, "inoise_spectrum")[row] * 5.0 / found, 1.0, 1e-9);
    }
}

#[test]
fn noise_without_a_place_is_mentioned() {
    let session = load(
        "V1 in 0 1 ac 1
A1 %vnam v1 %i out m
R2 out 0 1k
.model m gain(noise_voltage=2u noise_current=1n)
.op",
    );
    assert!(session.is_ok());
    let text = "t\nV1 in 0 1\nA1 %vnam v1 %i out m\nR2 out 0 1k\n\
                .model m gain(noise_voltage=2u noise_current=1n)\n.op\n.end\n";
    let (_, loaded) = Session::parse("deck.cir".into(), text.to_owned(), &[]);
    let found: Vec<_> = loaded.diagnostics.iter().map(|found| found.message.as_str()).collect();
    assert_eq!(
        found,
        [
            "in the model `m`: `noise_voltage` needs a voltage output and has no effect",
            "in the model `m`: `noise_current` has no effect at an input of the type `%vnam`",
        ]
    );
}

#[test]
fn wrong_models_are_explained() {
    for (ports, model, reason) in [
        ("a out", "pwl(x_array=[0 1] y_array=[0])", "need the same number of values"),
        ("a out", "pwl(x_array=[0 0] y_array=[0 1])", "must increase"),
        ("a out", "pwl(x_array=[0 1] y_array=[0 1] input_domain=0)", "greater than zero"),
        ("a out", "hyst(in_low=1 in_high=0)", "must be above `in_low`"),
        ("a out", "hyst(hyst=-1)", "must not be negative"),
        ("a out", "slew(rise_slope=0)", "greater than zero"),
        ("a out", "int(out_upper_limit=1)", "belong together"),
        ("a out", "d_dt(out_lower_limit=1 out_upper_limit=0)", "at least twice the range"),
        ("a out", "triangle(duty_cycle=1)", "must lie between 0 and 1"),
        ("a out", "sine(out_low=1)", "must differ"),
        ("a out", "delay(delay=-1)", "must not be negative"),
        ("a out", "delay(has_delay_cnt=true)", "needs a connection at the port `cntrl`"),
        ("a out a", "delay(has_delay_cnt=true)", "`delmax` is missing"),
        ("[a] out", "mult()", "at least two inputs"),
        ("[(a 0)] (out 0)", "multi_input_pwl(x=[0 1] y=[0 1])", "at least two inputs"),
        ("[(a 0) (b 0)] (out 0)", "multi_input_pwl(x=[0 1] y=[0 1] model=\"xor\")", "not `xor`"),
        ("a a out", "divide(den_domain=1)", "must not exceed `den_lower_limit`"),
        ("a (out 0)", "aswitch(cntl_on=0)", "must differ"),
        ("(out 0)", "zener()", "`v_breakdown` is missing"),
        ("(out 0)", "core(mode=3)", "not 3"),
        ("(out 0)", "core(h_array=[0 1] b_array=[0 1] area=0 length=1)", "greater than zero"),
        ("(out 0)", "inductoric()", "`l` is missing"),
        ("a out", "gain(noise_voltage=-1)", "must not be negative"),
        ("a out", "gain(nonsense=1)", "no parameter `nonsense`"),
    ] {
        let found = load(&format!(
            "V1 a 0 1\nV2 b 0 1\nR1 out 0 1k\nA1 {ports} m\n.model m {model}\n.ac lin 1 1k 1k"
        ));
        let found = found.err().unwrap_or_else(|| panic!("{model} was accepted"));
        assert!(found.len() == 1 && found[0].contains(reason), "{model}: {found:?}");
    }
}

/// A script may ask for the transient analysis later, which compiles the netlist again.
#[test]
fn a_delay_takes_the_stop_time_of_a_script() {
    let deck = "V1 a 0 sin(0 1 1k)
V2 c 0 0.1
A1 a out c m
R1 out 0 1k
.model m delay(has_delay_cnt=true)";
    let reason = "`delmax` is missing, and there is no `.tran` to take it from";
    for (analysis, is_accepted) in
        [("", true), (".op", true), (".dc v1 0 1 1", true), (".ac lin 1 1k 1k", false)]
    {
        let found = load(&format!("{deck}\n{analysis}")).err();
        assert_eq!(found.is_none(), is_accepted, "{analysis}");
        assert!(found.is_none_or(|found| found.len() == 1 && found[0].contains(reason)));
    }
    let changes = Changes {
        replace_analyses: true,
        statements: vec![".tran 5u 2m 0 5u".to_owned()],
        ..Changes::default()
    };
    let text = format!("t\n{deck}\n.op\n.end\n");
    let (session, _) = Session::parse_changed("deck.cir".into(), text, &[], &changes);
    let cancel = CancelToken::default();
    let mut points = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap();
    let table = points.remove(0).analyses.remove(0).tables.remove(0);
    // A tenth of 2 ms.
    for time in [0.1e-3_f64, 0.45e-3, 1.3e-3] {
        let expected = (std::f64::consts::TAU * 1e3 * (time - 0.2e-3).max(0.0)).sin();
        assert_close(at(&table, "v(out)", time), expected, 2e-3);
    }
}

/// A square wave clocks a flip-flop, whose output starts pulses.
#[test]
fn digital_and_analog_models_keep_time_together() {
    let table = run("V1 in 0 0
A1 in wave clock
A2 [wave] [clk] receiver
A3 nq clk null null q nq divider
A4 [q] [half] driver
A5 half null null out pulse
R1 out 0 1k
.model clock square(freq_array=[1meg 1meg] out_low=0 rise_time=1n fall_time=1n)
.model receiver adc_bridge(in_low=0.5 in_high=0.5)
.model divider d_dff
.model driver dac_bridge(t_rise=2n t_fall=2n)
.model pulse oneshot(pw_array=[100n 100n] rise_delay=10n rise_time=10n fall_delay=1n fall_time=10n)
.tran 100n 5u");
    // The wave rises after 0.5 us and then once in each. An edge takes 0.5 ns to
    // the threshold, 1 ns each through bridge, clock and output, and 1 ns to the
    // middle of the ramp of 2 ns.
    let start = 0.5e-6 + 4.5e-9 + 10e-9;
    for (time, expected) in [
        (start, 0.0),
        (start + 5e-9, 0.5),
        (start + 50e-9, 1.0),
        (start + 116e-9, 0.5),
        (start + 1e-6, 0.0),
        (start + 2e-6 + 5e-9, 0.5),
        (start + 4e-6 + 116e-9, 0.5),
    ] {
        assert_close(at(&table, "v(out)", time), expected, 1e-3);
    }
    assert_close(at(&table, "v(q)", 1e-6), 1.0, 0.0);
    assert_close(at(&table, "v(q)", 2e-6), 0.0, 0.0);
}

/// Two integrators in a ring, started by `out_ic` alone.
#[test]
fn a_ring_of_integrators_starts_without_an_operating_point() {
    for start in ["", " uic"] {
        let table = run(&format!(
            "A1 b a first
A2 a b second
R1 a 0 1k
R2 b 0 1k
.model first int(gain=-6283.185307 out_ic=1)
.model second int(gain=6283.185307 out_lower_limit=-3 out_upper_limit=3)
.tran 1u 3m 0 1u{start}"
        ));
        for time in [0.01e-3, 0.3e-3, 1.1e-3, 2.95e-3] {
            let angle = std::f64::consts::TAU * 1e3 * time;
            assert_close(at(&table, "v(a)", time), angle.cos(), 1e-3);
            assert_close(at(&table, "v(b)", time), angle.sin(), 1e-3);
        }
    }
}

/// The values of ngspice 47: i = I0 (exp(-t / tfall) - exp(-t / trise)).
#[test]
fn a_particle_strikes_the_ports_in_turn() {
    let circuit = "R1 a 0 1k\nR2 b 0 1k\nR3 mon 0 1k\n";
    let table = run(&format!(
        "{circuit}A1 null mon [a b] m\n.model m seegen(tdelay=1n tperiod=5n inull=2m)\n.tran 10p 14n"
    ));
    let shape = |time: f64| 2.0 * ((-time / 500e-12).exp() - (-time / 20e-12).exp());
    for (time, first, second) in
        [(0.9e-9, 0.0, 0.0), (1.1e-9, 1.0, 0.0), (6.1e-9, 0.0, 1.0), (11.1e-9, 0.0, 0.0)]
    {
        assert_close(at(&table, "v(a)", time).abs(), first * shape(0.1e-9), 5e-3);
        assert_close(at(&table, "v(b)", time).abs(), second * shape(0.1e-9), 5e-3);
        assert_close(at(&table, "v(mon)", time), (first + second) * shape(0.1e-9) / 1e3, 5e-6);
    }
    let error = load(&format!("{circuit}A1 null mon [a b] m\n.model m seegen()\n.op"));
    assert!(error.map(|_| ()).unwrap_err()[0].contains("`tperiod` is 0"));
}

/// The values of ngspice 47.
#[test]
fn a_polynomial_takes_the_order_of_spice2() {
    let circuit = "V1 1 0 2 ac 1\nR1 1 0 10\nV2 2 0 3 ac 0.5\nRo o 0 1k\n";
    let first =
        "A1 %vd[1 0 2 0] %vd(o 0) m\n.model m spice2poly(coef=[.1 .2 -.3 .4 .5 .6 .07 .08])";
    let second = "A1 [%vnam(v1) %vd(2 0)] %id(o 0) m\n.model m spice2poly(coef=[0 1 2 3 4] m=2)";
    for (model, rest, small) in [(first, 11.12, 7.41), (second, -7040.0, 1160.0)] {
        let table = run(&format!("{circuit}{model}\n.op"));
        assert_close(column(&table, "v(o)")[0], rest, 1e-6);
        let table = run(&format!("{circuit}{model}\n.ac lin 1 1k 1k"));
        assert_close(column(&table, "v(o)")[0], small, 1e-6);
    }
    let error =
        load(&format!("{circuit}A1 %vd[1 0] %vd(o 0) m\n.model m spice2poly(coef=[1])\n.op"));
    assert!(error.map(|_| ()).unwrap_err()[0].contains("at least two values"));
}

#[test]
fn models_that_run_programs_say_why_they_are_missing() {
    for (name, expected) in [("d_process", "another program"), ("d_cosim", "machine code")] {
        let found = load(&format!("V1 a 0 1\nR1 a 0 1\n.model m {name}(x=1)\nA1 [d] c [e] m\n.op"));
        let found = found.map(|_| ()).unwrap_err();
        assert!(found.iter().any(|message| message.contains(expected)), "{found:?}");
    }
}
