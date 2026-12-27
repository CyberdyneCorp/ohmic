//! Synthetic tables for the tests.

use ohmic_results::{Openings, Quantity, Table, TableInfo, Variable};

fn variable(name: &str, quantity: Quantity) -> Variable {
    Variable { name: name.to_owned(), quantity }
}

/// Two digital nodes that are unknown until 3 s, count to 1 and 2, and are open from 9 s to 12 s,
/// with a voltage beside them.
pub(crate) fn bus_table() -> Table {
    let mut openings = Openings::default();
    openings.set(2, 9.0, true);
    openings.set(3, 9.0, true);
    Table {
        info: TableInfo {
            analysis: "tran",
            title: "Buses".to_owned(),
            complex: false,
            variables: vec![
                variable("time", Quantity::Time),
                variable("v(out)", Quantity::Voltage),
                variable("v(q1)", Quantity::Logic),
                variable("v(q0)", Quantity::Logic),
            ],
        },
        columns: vec![
            vec![0.0, 3.0, 6.0, 9.0, 12.0],
            vec![0.0, 1.0, 2.0, 3.0, 4.0],
            vec![0.5, 0.0, 1.0, 1.0, 1.0],
            vec![0.5, 1.0, 0.0, 0.0, 0.0],
        ],
        complete: true,
        openings,
    }
}

/// A real table with one signal.
pub(crate) fn table(analysis: &'static str, name: &str, x: &[f64], y: &[f64]) -> Table {
    let scale = match analysis {
        "tran" => variable("time", Quantity::Time),
        _ => variable("v-sweep", Quantity::Voltage),
    };
    Table {
        info: TableInfo {
            analysis,
            title: "test circuit".to_owned(),
            complex: false,
            variables: vec![scale, variable(name, Quantity::Voltage)],
        },
        columns: vec![x.to_vec(), y.to_vec()],
        complete: true,
        openings: Openings::default(),
    }
}

/// A damped 1 kHz ringing with two voltages and a current, over 5 ms.
pub(crate) fn tran_table(points: usize) -> Table {
    let time: Vec<f64> = (0..points).map(|i| 5e-3 * i as f64 / points as f64).collect();
    let ring = |t: f64| (-t / 1e-3).exp() * (std::f64::consts::TAU * 1e3 * t).cos();
    let out: Vec<f64> = time.iter().map(|t| 1.0 - ring(*t)).collect();
    let step: Vec<f64> = time.iter().map(|t| if *t > 0.0 { 1.0 } else { 0.0 }).collect();
    let current: Vec<f64> = time.iter().map(|t| 2e-3 * ring(*t)).collect();
    Table {
        info: TableInfo {
            analysis: "tran",
            title: "RLC step response".to_owned(),
            complex: false,
            variables: vec![
                variable("time", Quantity::Time),
                variable("v(in)", Quantity::Voltage),
                variable("v(out)", Quantity::Voltage),
                variable("i(l1)", Quantity::Current),
            ],
        },
        columns: vec![time, step, out, current],
        complete: true,
        openings: Openings::default(),
    }
}

/// A first-order low-pass filter with its corner at 1 kHz, from 1 Hz to 1 MHz.
pub(crate) fn ac_table(points: usize) -> Table {
    let mut columns = vec![Vec::new(), Vec::new()];
    for i in 0..points {
        let frequency = 10f64.powf(6.0 * i as f64 / (points.max(2) - 1) as f64);
        let ratio = frequency / 1e3;
        let scale = 1.0 / (1.0 + ratio * ratio);
        columns[0].extend([frequency, 0.0]);
        columns[1].extend([scale, -ratio * scale]);
    }
    Table {
        info: TableInfo {
            analysis: "ac",
            title: "RC low-pass".to_owned(),
            complex: true,
            variables: vec![
                variable("frequency", Quantity::Frequency),
                variable("v(out)", Quantity::Voltage),
            ],
        },
        columns,
        complete: true,
        openings: Openings::default(),
    }
}

/// An operating point.
pub(crate) fn op_table() -> Table {
    let values = [("v(in)", 5.0), ("v(out)", 2.5), ("i(v1)", -2.5e-3)];
    Table {
        info: TableInfo {
            analysis: "op",
            title: "divider".to_owned(),
            complex: false,
            variables: values
                .iter()
                .map(|(name, _)| {
                    let current = name.starts_with('i');
                    variable(name, if current { Quantity::Current } else { Quantity::Voltage })
                })
                .collect(),
        },
        columns: values.iter().map(|(_, value)| vec![*value]).collect(),
        complete: true,
        openings: Openings::default(),
    }
}
