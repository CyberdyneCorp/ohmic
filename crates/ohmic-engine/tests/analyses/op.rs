use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use ohmic_base::{CancelToken, SimError, SimWarning};
use ohmic_device::AnalysisSpec;
use ohmic_results::Quantity;

use crate::devices::{VT, Wave};
use crate::net::{Net, assert_close, column, simulate};

/// The solution of `(supply - v) / r = is (exp(v / VT) - 1) + gmin v`.
pub(crate) fn diode_voltage(supply: f64, resistance: f64) -> f64 {
    let excess = |v: f64| 1e-14 * ((v / VT).exp() - 1.0) + 1e-12 * v - (supply - v) / resistance;
    let (mut low, mut high) = (0.0, supply);
    for _ in 0..200 {
        let middle = 0.5 * (low + high);
        if excess(middle) > 0.0 { high = middle } else { low = middle }
    }
    low
}

/// Rest points at -1, 0 and 1 volt.
fn cubic(v: f64, _: f64) -> (f64, f64) {
    (1e-3 * (v * v * v - v), 1e-3 * (3.0 * v * v - 1.0))
}

#[test]
fn a_divider_has_the_documented_columns() {
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 10.0, Wave::Constant)
        .resistor("r1", ["in", "out"], 1e3)
        .resistor("r2", ["out", "0"], 3e3);
    let outcome = net.run(&AnalysisSpec::Op);
    outcome.result.unwrap();
    let table = outcome.table.unwrap();
    let names: Vec<_> =
        table.info.variables.iter().map(|v| (v.name.as_str(), v.quantity)).collect();
    assert_eq!(
        names,
        [("v(in)", Quantity::Voltage), ("i(v1)", Quantity::Current), ("v(out)", Quantity::Voltage)]
    );
    assert_eq!((table.info.analysis, table.info.complex, table.complete), ("op", false, true));
    assert_close(column(&table, "v(out)")[0], 7.5, 1e-14);
    assert_close(column(&table, "i(v1)")[0], -2.5e-3, 1e-13);
    assert!(outcome.fallbacks.is_empty());
    assert_eq!(outcome.fractions, [1.0]);
}

#[test]
fn a_diode_satisfies_its_equation() {
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 5.0, Wave::Constant).resistor("r1", ["in", "a"], 1e3).diode(
        ["a", "0"],
        0.0,
        true,
    );
    let outcome = net.run(&AnalysisSpec::Op);
    outcome.result.unwrap();
    assert!(outcome.fallbacks.is_empty());
    let voltage = column(&outcome.table.unwrap(), "v(a)")[0];
    assert_close(voltage, diode_voltage(5.0, 1e3), 1e-6);
}

#[test]
fn gmin_stepping_rescues_a_diode_without_limiting() {
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 5.0, Wave::Constant).resistor("r1", ["in", "a"], 1.0).diode(
        ["a", "0"],
        0.0,
        false,
    );
    let outcome = net.run(&AnalysisSpec::Op);
    outcome.result.unwrap();
    assert_eq!(outcome.fallbacks, ["gmin stepping"]);
    assert_close(column(&outcome.table.unwrap(), "v(a)")[0], diode_voltage(5.0, 1.0), 1e-6);
}

#[test]
fn a_nodeset_selects_a_solution_and_is_then_released() {
    for (guess, expected) in [(0.8, 1.0), (-0.7, -1.0), (0.1, 0.0)] {
        let mut net = Net::default();
        net.curve(["a", "0"], cubic).nodeset("a", guess);
        let table = net.table(&AnalysisSpec::Op);
        let voltage = column(&table, "v(a)")[0];
        // Half of f''/f' = 3 at 1 V, times the square of `reltol`.
        assert!((voltage - expected).abs() < 1.5e-6, "{guess} led to {voltage}");
    }
}

#[test]
fn initial_conditions_do_not_affect_op() {
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 1.0, Wave::Constant)
        .resistor("r1", ["in", "a"], 1e3)
        .resistor("r2", ["a", "0"], 1e3)
        .initial("a", 0.2);
    assert_close(column(&net.table(&AnalysisSpec::Op), "v(a)")[0], 0.5, 1e-12);
}

#[test]
fn a_node_between_capacitors_gets_its_voltage_from_charge() {
    // ngspice reports 0.5 V here, through its transient operating point.
    let mut net = Net::default();
    net.voltage("v1", ["1", "0"], 1.0, Wave::Constant).capacitor("c1", ["1", "2"], 1e-9).capacitor(
        "c2",
        ["2", "0"],
        1e-9,
    );
    let outcome = net.run(&AnalysisSpec::Op);
    outcome.result.unwrap();
    assert_eq!(outcome.fallbacks, ["gmin stepping", "source stepping", "pseudo-transient"]);
    assert_close(column(&outcome.table.unwrap(), "v(2)")[0], 0.5, 1e-9);
}

#[test]
fn a_floating_island_rests_at_zero() {
    // ngspice gives the same voltages.
    let mut net = Net::default();
    net.voltage("v1", ["1", "0"], 1.0, Wave::Constant)
        .resistor("r0", ["1", "0"], 1e3)
        .resistor("r1", ["2", "3"], 3e3)
        .resistor("r2", ["3", "2"], 7e3);
    let table = net.table(&AnalysisSpec::Op);
    assert_eq!((column(&table, "v(2)")[0], column(&table, "v(3)")[0]), (0.0, 0.0));
    assert_close(column(&table, "v(1)")[0], 1.0, 1e-12);
}

fn singular_unknown(net: &Net) -> String {
    let outcome = net.run(&AnalysisSpec::Op);
    assert!(outcome.table.is_none());
    match outcome.result {
        Err(SimError::Singular { unknown }) => unknown,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_current_without_a_path_names_the_node() {
    let mut net = Net::default();
    net.resistor("r1", ["other", "0"], 1.0).current("i1", ["0", "stuck"], 1e-6, 0.0).capacitor(
        "c1",
        ["stuck", "0"],
        1e-9,
    );
    assert_eq!(singular_unknown(&net), "stuck");
}

#[test]
fn a_loop_of_voltage_sources_names_a_source() {
    let mut net = Net::default();
    net.voltage("v1", ["1", "0"], 1.0, Wave::Constant)
        .voltage("v2", ["1", "0"], 2.0, Wave::Constant)
        .resistor("r1", ["1", "0"], 1e3);
    let unknown = singular_unknown(&net);
    assert!(["v1", "v2"].contains(&unknown.as_str()), "{unknown}");
}

fn worst_unknown(net: &Net) -> String {
    let outcome = net.run(&AnalysisSpec::Op);
    assert_eq!(outcome.fallbacks.len(), 3);
    match outcome.result {
        Err(SimError::NoConvergence { worst, .. }) => worst,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_unsolvable_equation_names_the_worst_node() {
    let mut net = Net::default();
    // The current never reaches zero.
    net.resistor("r1", ["fine", "0"], 1e3)
        .curve(["bad", "0"], |v, _| (1e-3 * (1.0 + v * v), 2e-3 * v + 1e-9));
    assert_eq!(worst_unknown(&net), "bad");
}

#[test]
fn a_device_that_keeps_limiting_prevents_convergence() {
    let mut net = Net::default();
    let mut device = net.make_curve(["a", "0"], |v, _| (1e-3 * v, 1e-3));
    device.always_limits = true;
    net.add(device);
    assert_eq!(worst_unknown(&net), "a");
}

#[test]
fn a_small_update_is_not_enough_when_currents_do_not_balance() {
    // Without limiting, iteration climbs down the exponential in steps of VT.
    // At 5 V that is within this `reltol`, while the current is off by 80
    // orders of magnitude.
    let mut net = Net::default();
    net.options.reltol = 1e-2;
    net.voltage("v1", ["in", "0"], 5.0, Wave::Constant).resistor("r1", ["in", "a"], 1.0).diode(
        ["a", "0"],
        0.0,
        false,
    );
    let voltage = column(&net.table(&AnalysisSpec::Op), "v(a)")[0];
    assert!((voltage - diode_voltage(5.0, 1.0)).abs() < 2e-3, "{voltage}");
}

#[test]
fn a_value_that_is_not_finite_names_the_node() {
    let mut net = Net::default();
    net.curve(["a", "0"], |_, _| (f64::NAN, 1.0));
    match net.run(&AnalysisSpec::Op).result {
        Err(SimError::NonFinite { unknown }) => assert_eq!(unknown, "a"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn cancellation_stops_within_one_iteration() {
    let token = CancelToken::default();
    let left = Arc::new(AtomicU32::new(3));
    let mut net = Net::default();
    let mut device = net.make_curve(["a", "0"], |v, _| (1e-3 * (1.0 + v * v), 2e-3 * v + 1e-9));
    device.fuse = Some((token.clone(), left.clone()));
    net.add(device);
    let outcome = simulate(&mut net.build(), &AnalysisSpec::Op, &token);
    assert!(matches!(outcome.result, Err(SimError::Cancelled)));
    assert_eq!(left.load(Ordering::Relaxed), 0);
}

#[test]
fn an_empty_circuit_and_a_bad_nodeset_are_rejected() {
    assert!(matches!(Net::default().run(&AnalysisSpec::Op).result, Err(SimError::Request(_))));
    let mut net = Net::default();
    net.resistor("r1", ["a", "0"], 1.0).nodeset("0", 1.0);
    assert!(matches!(net.run(&AnalysisSpec::Op).result, Err(SimError::Request(_))));
}

#[test]
fn a_floating_part_is_reported_with_its_voltages() {
    let mut net = Net::default();
    net.voltage("v1", ["1", "0"], 1.0, Wave::Constant)
        .resistor("r0", ["1", "0"], 1e3)
        .current("i1", ["2", "3"], 1e-3, 0.0)
        .resistor("r1", ["2", "3"], 1e3);
    let outcome = net.run(&AnalysisSpec::Op);
    outcome.result.unwrap();
    assert_eq!(outcome.warnings, [SimWarning::floating(vec!["2".to_owned()])]);
    let table = outcome.table.unwrap();
    // The difference is right, whatever the voltages are.
    let across = column(&table, "v(3)")[0] - column(&table, "v(2)")[0];
    assert_close(across, 1.0, 1e-6);
}

#[test]
fn charge_that_decides_a_voltage_is_no_reason_to_warn() {
    let mut net = Net::default();
    net.voltage("v1", ["1", "0"], 1.0, Wave::Constant).capacitor("c1", ["1", "2"], 1e-9).capacitor(
        "c2",
        ["2", "0"],
        1e-9,
    );
    let outcome = net.run(&AnalysisSpec::Op);
    outcome.result.unwrap();
    assert_eq!((outcome.fallbacks.len(), outcome.warnings), (3, vec![]));
}
