use ohmic_base::{CancelToken, SimError};
use ohmic_device::{AnalysisSpec, DcSweep, EvalContext};

use crate::devices::Wave;
use crate::net::{Net, assert_close, column, simulate};
use crate::op::diode_voltage;

fn sweep(target: &str, start: f64, stop: f64, step: f64) -> DcSweep {
    DcSweep { target: target.to_owned(), start, stop, step }
}

fn divider() -> Net {
    let mut net = Net::default();
    let mut lower = net.make_resistor("r2", ["out", "0"], 1e3);
    lower.coefficient = 1e-2;
    net.voltage("v1", ["in", "0"], 7.0, Wave::Constant)
        .resistor("r1", ["in", "out"], 1e3)
        .add(lower);
    net
}

#[test]
fn the_first_sweep_varies_fastest() {
    let spec = AnalysisSpec::Dc(vec![sweep("v1", 0.0, 1.0, 0.5), sweep("r1", 1e3, 3e3, 1e3)]);
    let table = divider().table(&spec);
    assert_eq!(table.info.variables[0].name, "v-sweep");
    assert_eq!(column(&table, "v-sweep"), [0.0, 0.5, 1.0].repeat(3));
    assert_eq!(table.info.variables[1].name, "sweep(r1)");
    assert_eq!(table.info.point_columns(), 2);
    let outer = [1e3, 2e3, 3e3].map(|value| [value; 3]).concat();
    assert_eq!(column(&table, "sweep(r1)"), outer);
    let output = column(&table, "v(out)");
    let expected = [0.0, 0.25, 0.5, 0.0, 0.5 / 3.0, 1.0 / 3.0, 0.0, 0.125, 0.25];
    for (actual, expected) in output.iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-12, "{output:?}");
    }
}

#[test]
fn temperature_is_swept_in_celsius() {
    let table = divider().table(&AnalysisSpec::Dc(vec![sweep("temp", 27.0, 127.0, 50.0)]));
    assert_eq!(column(&table, "temp-sweep"), [27.0, 77.0, 127.0]);
    // The lower resistor is 1 k, 1.5 k and 2 k.
    for (actual, expected) in column(&table, "v(out)").iter().zip([3.5, 4.2, 14.0 / 3.0]) {
        assert_close(*actual, expected, 1e-12);
    }
}

#[test]
fn a_diode_curve_is_right_at_every_point() {
    let mut net = Net::default();
    net.voltage("v1", ["in", "0"], 0.0, Wave::Constant).resistor("r1", ["in", "a"], 1e3).diode(
        ["a", "0"],
        0.0,
        true,
    );
    let table = net.table(&AnalysisSpec::Dc(vec![sweep("v1", 5.0, 0.0, -0.05)]));
    let supply = column(&table, "v-sweep");
    assert_eq!((supply.len(), supply[100]), (101, 0.0));
    for (&supply, &voltage) in supply.iter().zip(column(&table, "v(a)")).take(100) {
        assert_close(voltage, diode_voltage(supply, 1e3), 1e-5);
    }
}

/// A current source against a cubic: two stable branches overlap for
/// currents between -0.385 mA and 0.385 mA.
fn latch() -> Net {
    let mut net = Net::default();
    net.curve(["a", "0"], |v, _| (1e-3 * (v * v * v - v), 1e-3 * (3.0 * v * v - 1.0))).current(
        "i1",
        ["0", "a"],
        0.0,
        0.0,
    );
    net
}

#[test]
fn a_sweep_stays_on_its_branch() {
    for (from, sign) in [(1e-3, 1.0), (-1e-3, -1.0)] {
        let table = latch().table(&AnalysisSpec::Dc(vec![sweep("i1", from, 0.0, -from / 50.0)]));
        assert_eq!(table.info.variables[0].name, "i-sweep");
        assert_close(*column(&table, "v(a)").last().unwrap(), sign, 1e-6);
    }
}

fn read(net: &ohmic_device::Circuit, instance: &str, name: &str) -> f64 {
    let x = vec![0.0; net.topology.unknowns.len()];
    let cx = EvalContext {
        x: &x,
        state: &[],
        time: 0.0,
        slow_time: None,
        transient: false,
        first_iteration: false,
        from_initial_conditions: false,
        at_rest: false,
        accepted: None,
        small_signal: false,
        gmin: 0.0,
        source_scale: 1.0,
        drives: &[],
    };
    net.batches.iter().find_map(|batch| batch.query(instance, name, &cx)).unwrap()
}

#[test]
fn the_circuit_is_restored_even_after_an_error() {
    let mut circuit = divider().build();
    let options = circuit.options.clone();
    let token = CancelToken::default();
    let sweeps = [
        // The last point is a resistance of zero, which the device rejects.
        (vec![sweep("r1", 2e3, 0.0, -1e3)], false),
        (vec![sweep("v1", 0.0, 1.0, 0.5), sweep("temp", 0.0, 50.0, 25.0)], true),
    ];
    for (sweeps, succeeds) in sweeps {
        let outcome = simulate(&mut circuit, &AnalysisSpec::Dc(sweeps), &token);
        assert_eq!(outcome.result.is_ok(), succeeds);
        assert_eq!(outcome.table.unwrap().complete, succeeds);
        assert_eq!((read(&circuit, "r1", "r"), read(&circuit, "v1", "dc")), (1e3, 7.0));
        assert_eq!(circuit.options, options);
        let table = simulate(&mut circuit, &AnalysisSpec::Op, &token).table.unwrap();
        assert_close(column(&table, "v(out)")[0], 3.5, 1e-12);
    }
}

#[test]
fn impossible_sweeps_are_named() {
    for (sweeps, expected) in [
        (vec![], "something to sweep"),
        (vec![sweep("r9", 0.0, 1.0, 1.0)], "r9"),
        (vec![sweep("v1", 0.0, 1.0, -1.0)], "v1"),
        (vec![sweep("v1", 0.0, 1.0, 1.0), sweep("v1", 0.0, 1.0, 1.0)], "twice"),
        (vec![sweep("temp", -300.0, 1.0, 1.0)], "absolute zero"),
    ] {
        match divider().run(&AnalysisSpec::Dc(sweeps)).result {
            Err(SimError::Request(message)) => assert!(message.contains(expected), "{message}"),
            other => panic!("{other:?}"),
        }
    }
}
