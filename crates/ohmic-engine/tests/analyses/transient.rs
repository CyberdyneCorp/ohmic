use std::f64::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use ohmic_base::{CancelToken, SimError};
use ohmic_device::{AnalysisSpec, Integration};
use ohmic_results::{Quantity, Table};

use crate::devices::Wave;
use crate::net::{Net, assert_close, column, simulate, tran, tran_uic};

/// The largest difference between a column and a function of time.
fn error(table: &Table, name: &str, exact: impl Fn(f64) -> f64) -> f64 {
    let pairs = column(table, "time").iter().zip(column(table, name));
    pairs.map(|(&time, value)| (value - exact(time)).abs()).fold(0.0, f64::max)
}

#[test]
fn an_rc_step_follows_the_exponential() {
    let (rise, tau) = (1e-9, 1e-6);
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 0.0, Wave::Lines(vec![(0.0, 0.0), (rise, 1.0)]))
        .resistor("r1", ["in", "out"], 1e3)
        .capacitor("c1", ["out", "0"], 1e-9);
    let outcome = net.run(&tran(1e-7, 5e-6));
    outcome.result.unwrap();
    let table = outcome.table.unwrap();
    // The exact response to a ramp of length `rise`.
    let ramp = |t: f64| if t > 0.0 { t - tau * (1.0 - (-t / tau).exp()) } else { 0.0 };
    let exact = |t: f64| (ramp(t) - ramp(t - rise)) / rise;
    assert!(error(&table, "v(out)", exact) < 1e-3);
    let current = |t: f64| -((t / rise).min(1.0) - exact(t)) / 1e3;
    assert!(error(&table, "i(v1)", current) < 1e-6);

    let times = column(&table, "time");
    assert_eq!(table.info.variables[0].quantity, Quantity::Time);
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!((times[0], *times.last().unwrap()), (0.0, 5e-6));
    assert!(times.contains(&rise));
    assert!(times.len() < 200, "{} points", times.len());
    assert_eq!(outcome.fractions.last(), Some(&1.0));
    assert!(outcome.fractions.windows(2).all(|pair| pair[0] < pair[1]));
}

/// Natural frequency 1 rad/us.
fn resonator(resistance: f64, options: impl Fn(&mut ohmic_device::Options)) -> Net {
    let mut net = Net::default();
    net.capacitor_at("c1", ["a", "0"], 1e-9, Some(1.0))
        .resistor("r1", ["a", "b"], resistance)
        .inductor("l1", ["b", "0"], 1e-3, Some(0.0));
    options(&mut net.options);
    net
}

#[test]
fn a_damped_resonator_rings_as_calculated() {
    let (r, l, c) = (200.0, 1e-3, 1e-9);
    let net = resonator(r, |options| options.reltol = 1e-5);
    let table = net.table(&tran_uic(1e-7, 2e-5));
    let decay = r / (2.0 * l);
    let omega = (1.0 / (l * c) - decay * decay).sqrt();
    let exact = |t: f64| (-decay * t).exp() / (omega * l) * (omega * t).sin();
    let error = error(&table, "i(l1)", exact);
    // ngspice has the same error of 2.8073e-6 with `.tran 100n 20u uic`.
    assert!(error < 3e-6, "{error:e} with {} points", table.columns[0].len());
}

/// Runs with a fixed step and returns the error at the end.
fn fixed_step_error(method: Integration, order: u32, points: f64) -> f64 {
    let stop = 1.0;
    let mut net = Net::default();
    // Every step passes the error test, so only `max_step` limits it.
    net.options.trtol = 1e3;
    net.options.method = method;
    net.options.max_order = order;
    let wave = Wave::Sine { offset: 0.0, amplitude: 1.0, omega: 3.0 };
    net.voltage("v1", ["in", "0"], 0.0, wave).resistor("r1", ["in", "out"], 1.0).capacitor(
        "c1",
        ["out", "0"],
        1.0,
    );
    let max_step = Some(stop / points);
    let table = net.table(&AnalysisSpec::Tran {
        step: stop / points,
        stop,
        start: 0.0,
        max_step,
        uic: false,
    });
    let exact = ((3.0 * stop).sin() - 3.0 * (3.0 * stop).cos() + 3.0 * (-stop).exp()) / 10.0;
    (column(&table, "v(out)").last().unwrap() - exact).abs()
}

#[test]
fn each_method_converges_with_its_order() {
    for (method, order) in
        [(Integration::Trapezoidal, 1), (Integration::Trapezoidal, 2), (Integration::Gear, 2)]
    {
        let (coarse, fine) =
            (fixed_step_error(method, order, 200.0), fixed_step_error(method, order, 800.0));
        let measured = (coarse / fine).log(4.0);
        assert!((measured - f64::from(order)).abs() < 0.3, "{method:?} {order}: {measured}");
    }
}

/// The largest error in the current of a well damped resonator, whose peak is
/// near 0.7 mA, and the number of points.
fn ring_error(method: Integration, order: u32, reltol: f64) -> (f64, usize) {
    let net = resonator(500.0, |options| {
        options.reltol = reltol;
        options.method = method;
        options.max_order = order;
    });
    let spec =
        AnalysisSpec::Tran { step: 1e-6, stop: 2e-5, start: 0.0, max_step: Some(1e-6), uic: true };
    let omega = (1e12f64 - 6.25e10).sqrt();
    let exact = |t: f64| (-2.5e5 * t).exp() / (omega * 1e-3) * (omega * t).sin();
    let table = net.table(&spec);
    (error(&table, "i(l1)", exact), table.columns[0].len())
}

#[test]
fn errors_match_those_of_ngspice() {
    // C1 a 0 1n ic=1 / R1 a b 500 / L1 b 0 1m ic=0 / .tran 1u 20u 0 1u uic
    // The step control follows the same rules, so the points are the same.
    for (method, reltol, reference) in [
        (Integration::Trapezoidal, 1e-3, 5.108_618e-5),
        (Integration::Gear, 1e-3, 8.005_202e-5),
        (Integration::Gear, 1e-5, 4.178_549e-6),
    ] {
        assert_close(ring_error(method, 2, reltol).0, reference, 1e-5);
    }
}

#[test]
fn a_tighter_tolerance_gives_a_smaller_error() {
    let (loose, _) = ring_error(Integration::Trapezoidal, 2, 1e-3);
    let (tight, _) = ring_error(Integration::Trapezoidal, 2, 1e-5);
    assert!(tight < loose / 10.0, "{loose:e} {tight:e}");
}

#[test]
fn higher_orders_need_fewer_points() {
    // With step control, the error falls with the number of points to the
    // power of the order.
    let (coarse, few) = ring_error(Integration::Gear, 3, 1e-5);
    let (fine, many) = ring_error(Integration::Gear, 3, 1e-7);
    let measured = (coarse / fine).ln() / (many as f64 / few as f64).ln();
    assert!((2.6..3.6).contains(&measured), "{measured}");
    for order in [4, 5, 6] {
        let (error, points) = ring_error(Integration::Gear, order, 1e-7);
        assert!(points < many && error < 5e-6, "{order}: {error:e} with {points}");
    }
}

/// Energy in the lossless resonator, relative to its start.
fn final_energy(method: Integration, order: u32) -> f64 {
    let net = resonator(1e-9, |options| {
        options.method = method;
        options.max_order = order;
    });
    let table = net.table(&tran_uic(5e-8, 50.0 * TAU * 1e-6));
    let voltage = column(&table, "v(a)").last().unwrap();
    let current = column(&table, "i(l1)").last().unwrap();
    voltage * voltage + 1e6 * current * current
}

#[test]
fn the_trapezoidal_rule_keeps_energy_and_the_others_lose_it() {
    let kept = final_energy(Integration::Trapezoidal, 2);
    assert!((kept - 1.0).abs() < 1e-3, "{kept}");
    let euler = final_energy(Integration::Trapezoidal, 1);
    assert!(euler < 0.1, "{euler}");
    let gear = final_energy(Integration::Gear, 2);
    assert!(gear < kept && gear > 0.5, "{gear}");
}

#[test]
fn rounding_errors_of_charges_do_not_stop_tiny_steps() {
    // Corners 1 fs apart force steps so short that the last digit of a charge
    // is a current of a hundred times `abstol`.
    let edges = (1..20).flat_map(|k| {
        let (time, level) = (f64::from(k) * 1e-8, 1e-6 * f64::from(k % 2));
        [(time, 1e-6 - level), (time + 1e-15, level)]
    });
    let lines = std::iter::once((0.0, 0.0)).chain(edges).collect();
    let mut net = Net::default();
    net.voltage("v1", ["a", "0"], 1.2, Wave::Constant)
        .voltage("vk", ["k", "0"], 0.0, Wave::Lines(lines))
        .capacitor("c1", ["a", "g"], 1e-14)
        .capacitor("c2", ["g", "0"], 1e-14)
        .capacitor("ck", ["k", "g"], 1e-18)
        .resistor("r1", ["a", "g"], 1e9);
    net.options.reltol = 1e-7;
    net.options.vntol = 1e-9;
    net.options.abstol = 1e-15;
    net.options.chgtol = 1e-18;
    let table = net.table(&tran(1e-9, 2e-7));
    // The gate sits at 1.2 V and follows the edges by 1 / 20001 of 1 uV.
    assert!(error(&table, "v(g)", |_| 1.2) < 1e-9);
    let points = table.columns[0].len();
    assert!(points < 3000, "{points} points");
}

#[test]
fn every_corner_is_a_point_and_output_starts_on_time() {
    let corners = [1.3e-6, 1.31e-6, 2.7e-6, 2.700_1e-6, 7.7e-6];
    let mut lines: Vec<_> = corners.iter().enumerate().map(|(k, &t)| (t, (k % 2) as f64)).collect();
    lines.insert(0, (0.0, 0.0));
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 0.0, Wave::Lines(lines))
        .resistor("r1", ["in", "out"], 1e3)
        .capacitor("c1", ["out", "0"], 1e-10);
    let table = net.table(&tran(1e-7, 1e-5));
    for corner in corners {
        assert!(column(&table, "time").contains(&corner), "{corner}");
    }
    let spec =
        AnalysisSpec::Tran { step: 1e-7, stop: 1e-5, start: 2e-6, max_step: None, uic: false };
    let late = net.table(&spec);
    let times = column(&late, "time");
    assert!(times[0] >= 2e-6 && times[0] < 2.2e-6);
    assert_eq!(*times.last().unwrap(), 1e-5);
    assert!(times.contains(&2.7e-6) && !times.contains(&1.3e-6));
}

#[test]
fn initial_conditions_are_held_and_then_released() {
    let mut net = Net::default();
    net.resistor("r1", ["a", "0"], 1e3).capacitor("c1", ["a", "0"], 1e-9).initial("a", 2.0);
    for spec in [tran(1e-7, 3e-6), tran_uic(1e-7, 3e-6)] {
        let table = net.table(&spec);
        let first = column(&table, "time")[0];
        // With `uic` nothing is solved at time zero, so there is no such row.
        assert_eq!(first > 0.0, matches!(spec, AnalysisSpec::Tran { uic: true, .. }));
        assert_close(column(&table, "v(a)")[0], 2.0 * (-first / 1e-6).exp(), 1e-5);
        assert!(error(&table, "v(a)", |t| 2.0 * (-t / 1e-6).exp()) < 5e-3);
    }
}

#[test]
fn uic_charges_a_junction_to_the_given_voltage() {
    // The stored charge drives r1 until it is gone. While the junction is on,
    // dq/dt = -q / tt - v / r with an almost constant v, so that the voltage
    // stays near its start and the charge follows an exponential.
    let (start, resistance, transit) = (0.7, 1e6, 1e-6);
    let mut net = Net::default();
    net.resistor("r1", ["a", "0"], resistance).diode(["a", "0"], transit, true).initial("a", start);
    let table = net.table(&tran_uic(1e-8, 1e-6));
    assert!(column(&table, "time")[0] > 0.0);
    assert_close(column(&table, "v(a)")[0], start, 1e-5);
    let charge = |v: f64| transit * 1e-14 * ((v / 0.025).exp() - 1.0);
    let end = *column(&table, "v(a)").last().unwrap();
    let expected = charge(start) * (-1.0f64).exp();
    // The resistor takes 0.7 uA for 1 us of a charge of 14.5 nC.
    assert_close(charge(end), expected, 1e-3);
}

#[test]
fn cancellation_keeps_the_rows_so_far() {
    let token = CancelToken::default();
    let mut net = Net::default();
    let mut device = net.make_curve(["a", "0"], |v, _| (1e-3 * v, 1e-3));
    device.fuse = Some((token.clone(), Arc::new(AtomicU32::new(40))));
    net.add(device);
    let outcome = simulate(&mut net.build(), &tran(1e-9, 1e-3), &token);
    assert!(matches!(outcome.result, Err(SimError::Cancelled)));
    let table = outcome.table.unwrap();
    assert!(!table.complete);
    assert!((5..=40).contains(&table.columns[0].len()));
}

#[test]
fn a_nonlinear_charge_is_not_lost() {
    // A constant current charges a diode whose capacitance changes by many
    // orders of magnitude. The charge delivered must be the charge stored,
    // plus what leaks through the junction.
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 0.0, Wave::Lines(vec![(0.0, 0.0), (1e-9, 5.0)]))
        .resistor("r1", ["in", "a"], 1e3)
        .diode(["a", "0"], 1e-7, true);
    let table = net.table(&tran(1e-8, 3e-7));
    let (times, supply) = (column(&table, "time"), column(&table, "i(v1)"));
    let stored = |v: f64| 1e-7 * 1e-14 * ((v / 0.025).exp() - 1.0);
    let leak = |v: f64| 1e-14 * ((v / 0.025).exp() - 1.0) + 1e-12 * v;
    let voltage = column(&table, "v(a)");
    let mut delivered = 0.0;
    for k in 1..times.len() {
        let net_current = |j: usize| -supply[j] - leak(voltage[j]);
        delivered += 0.5 * (net_current(k) + net_current(k - 1)) * (times[k] - times[k - 1]);
    }
    assert_close(delivered, stored(*voltage.last().unwrap()), 2e-3);
}

#[test]
fn a_step_that_cannot_be_taken_names_time_and_node() {
    let mut net = Net::default();
    // No voltage solves the equation after 1 us.
    net.curve(["bad", "0"], |v, time| {
        if time <= 1e-6 { (1e-3 * v, 1e-3) } else { (1e-3 * (1.0 + v * v), 2e-3 * v + 1e-9) }
    });
    let outcome = net.run(&tran(1e-7, 3e-6));
    match outcome.result {
        Err(SimError::TimestepTooSmall { time, worst }) => {
            assert_close(time, 1e-6, 1e-6);
            assert_eq!(worst, "bad");
        }
        other => panic!("{other:?}"),
    }
    // What was computed before the failure stays readable.
    let table = outcome.table.unwrap();
    assert!(!table.complete && column(&table, "time").len() > 5);
}

#[test]
fn bad_time_ranges_are_rejected() {
    let net = resonator(1.0, |_| {});
    for (step, stop, start, max_step) in [
        (0.0, 1.0, 0.0, None),
        (1.0, -1.0, 0.0, None),
        (1.0, 1.0, 1.0, None),
        (1.0, 1.0, 0.0, Some(0.0)),
        (1.0, f64::INFINITY, 0.0, None),
    ] {
        let spec = AnalysisSpec::Tran { step, stop, start, max_step, uic: true };
        assert!(matches!(net.run(&spec).result, Err(SimError::Request(_))));
    }
}

#[test]
fn the_work_is_counted() {
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 0.0, Wave::Lines(vec![(0.0, 0.0), (1e-6, 0.0), (1.1e-6, 5.0)]))
        .resistor("r1", ["in", "out"], 1e3)
        .capacitor("c1", ["out", "0"], 1e-9);
    let outcome = net.run(&tran(1e-7, 1e-5));
    let (work, table) = (outcome.work.unwrap(), outcome.table.unwrap());
    // The first row is the operating point.
    assert_eq!(work.accepted_steps, table.columns[0].len() as u64 - 1);
    assert_eq!(work.failed_steps, 0);
    assert!(work.start_iterations > 0);
    // Every equation is linear, so one iteration solves a step.
    assert_eq!(work.iterations, work.accepted_steps + work.rejected_steps);
    // The matrix depends only on the step, which often stays the same.
    assert!((1..work.iterations).contains(&work.factorizations), "{work:?}");
}

#[test]
fn the_short_way_for_linear_circuits_gives_the_same_result() {
    let mut net = resonator(20.0, |_| {});
    let linear = net.run(&tran_uic(1e-7, 2e-5));
    // A diode without a connection to the rest makes the engine iterate.
    net.resistor("r9", ["elsewhere", "0"], 1e3).diode(["elsewhere", "0"], 0.0, false);
    let checked = net.run(&tran_uic(1e-7, 2e-5));
    let (few, many) = (linear.work.unwrap(), checked.work.unwrap());
    assert_eq!(few.accepted_steps, many.accepted_steps);
    assert!(few.iterations < many.iterations, "{few:?} {many:?}");
    let (linear, checked) = (linear.table.unwrap(), checked.table.unwrap());
    for (variable, expected) in linear.info.variables.iter().zip(&linear.columns) {
        let largest = expected.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
        for (a, b) in expected.iter().zip(column(&checked, &variable.name)) {
            assert!((a - b).abs() <= 1e-9 * largest, "{}: {a:e} and {b:e}", variable.name);
        }
    }
}

#[test]
fn a_large_conductance_does_not_hide_a_small_one() {
    // The leak is far below the last digit of the wire beside it.
    let leak = 1e9;
    let mut net = Net::default();
    net.options.reltol = 1e-6;
    net.capacitor_at("c1", ["a", "0"], 1e-9, Some(1.0))
        .resistor("wire", ["a", "b"], 1e-6)
        .resistor("leak", ["b", "0"], leak);
    let table = net.table(&tran_uic(1e-2, 1.0));
    assert!(error(&table, "v(a)", |t| (-t / (leak * 1e-9)).exp()) < 1e-4);
}

#[test]
fn many_branches_share_a_node_with_a_weak_path_to_ground() {
    let part = |k: usize, step: f64| (k as f64 * step).fract();
    let resistance = |k: usize| 10_f64.powf(1.0 + 4.0 * part(k, 0.618_034));
    let mut net = Net::default();
    net.current("i1", ["rail", "n5"], 1e-3, 0.0).resistor("bleed", ["rail", "0"], 1e11);
    for k in 0..300 {
        let ends = [&format!("n{k}"), "rail"];
        net.resistor(&format!("r{k}"), ends, resistance(k)).capacitor(
            &format!("c{k}"),
            ends,
            10_f64.powf(-14.0 + 5.0 * part(k, 0.414_214)),
        );
    }
    let table = net.table(&tran(1e-9, 2e-8));
    let points = column(&table, "time").len();
    assert!(points < 200, "{points} points");
    for (branch, rail) in column(&table, "v(n5)").iter().zip(column(&table, "v(rail)")) {
        assert_close(branch - rail, 1e-3 * resistance(5), 1e-6);
    }
}
