//! The transfer function at DC: `.tf`.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult, Unknown};
use ohmic_device::{Circuit, Probe, Topology, UnknownKind};
use ohmic_results::{Observer, Quantity, Run, TableInfo};

use crate::ac::Linearised;
use crate::noise::input_pattern;
use crate::output;

/// Stands for an infinite resistance, as in ngspice.
const OPEN: f64 = 1e20;

/// Runs `.tf`.
pub(crate) fn run(
    circuit: &Circuit,
    output: Probe,
    source: &str,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let topology = &circuit.topology;
    let weights = weights(topology, output)?;
    let input = input_pattern(circuit, source)?;
    // A current source between a node and itself leaves no trace.
    let of_voltage = input.iter().any(|&(row, _)| is_current(topology, row));

    let mut linearised = Linearised::at_dc(circuit, run.observer, run.cancel)?;
    let mut solver = linearised.factor(0.0)?;
    let mut respond = |pattern: &[(usize, f64)]| {
        let mut response = vec![Complex64::ZERO; topology.unknowns.len()];
        for &(row, value) in pattern {
            response[row] += value;
        }
        solver.solve(&mut response[1..]);
        response[0] = Complex64::ZERO;
        response
    };
    let from_input = respond(&input);
    let from_output = respond(&weights);

    let gain = observe(&weights, &from_input);
    // The pattern of a current source carries its multiplier, once in the
    // excitation and once here in the observation.
    let strength = input.first().map_or(1.0, |(_, value)| value.abs());
    let input_resistance =
        resistance(of_voltage, observe(&input, &from_input) / (strength * strength));
    let of_current = matches!(output, Probe::Current(_));
    let output_resistance = resistance(of_current, observe(&weights, &from_output));

    let column = |name: String| output::scale(&name, Quantity::Other);
    let name = |unknown: Unknown| topology.unknowns[unknown.index()].name.as_str();
    let at_output = match output {
        Probe::Voltage([plus, Unknown::GROUND]) => {
            format!("output_impedance_at_v({})", name(plus))
        }
        Probe::Voltage([plus, minus]) => {
            format!("output_impedance_at_v({},{})", name(plus), name(minus))
        }
        Probe::Current(branch) => format!("{}#output_impedance", name(branch)),
    };
    run.sink.begin(&TableInfo {
        analysis: "tf",
        title: circuit.title.clone(),
        complex: false,
        variables: vec![
            column("transfer_function".to_owned()),
            column(format!("{source}#input_impedance")),
            column(at_output),
        ],
    })?;
    run.sink.row(&[gain, input_resistance, output_resistance])?;
    run.sink.end()
}

/// How much of one ampere into each of these `nodes` flows from one of the `ends` to the other over
/// so many `ohms`, at the operating point and for DC. All of it does if nothing else holds the node,
/// whatever amplifiers make of its voltage.
pub fn shares_between(
    circuit: &Circuit,
    nodes: &[Unknown],
    ends: [Unknown; 2],
    ohms: f64,
    observer: &mut dyn Observer,
    cancel: &CancelToken,
) -> SimResult<Vec<f64>> {
    let mut linearised = Linearised::at_dc(circuit, observer, cancel)?;
    let mut solver = linearised.factor(0.0)?;
    let of_node = |node: &Unknown| {
        if node.is_ground() {
            return 0.0;
        }
        let mut response = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
        response[node.index()] = Complex64::ONE;
        solver.solve(&mut response[1..]);
        let [from, to] = ends.map(|end| response[end.index()].re);
        (from - to) / ohms
    };
    Ok(nodes.iter().map(of_node).collect())
}

/// The unknowns that make up an output, with their weights. As a right-hand
/// side it is one ampere into the output, or one volt in its branch.
pub(crate) fn weights(topology: &Topology, output: Probe) -> SimResult<Vec<(usize, f64)>> {
    let list = match output {
        Probe::Voltage([plus, minus]) if plus == minus => {
            let message = "the output is measured between a node and itself";
            return Err(SimError::Request(message.to_owned()));
        }
        Probe::Voltage([plus, minus]) => vec![(plus, 1.0), (minus, -1.0)],
        Probe::Current(branch) => vec![(branch, 1.0)],
    };
    if list.iter().any(|(unknown, _)| unknown.index() >= topology.unknowns.len()) {
        return Err(SimError::Request("the output is not in the circuit".to_owned()));
    }
    let list = list.into_iter().filter(|(unknown, _)| !unknown.is_ground());
    Ok(list.map(|(unknown, weight)| (unknown.index(), weight)).collect())
}

fn is_current(topology: &Topology, row: usize) -> bool {
    topology.unknowns[row].kind == UnknownKind::Current
}

fn observe(weights: &[(usize, f64)], response: &[Complex64]) -> f64 {
    weights.iter().map(|&(row, weight)| weight * response[row].re).sum()
}

/// The resistance from the response to a unit signal at the same place: a
/// voltage for a unit current, or the current out of the circuit for a unit
/// voltage.
fn resistance(is_branch: bool, response: f64) -> f64 {
    match (is_branch, response) {
        (false, volts) => volts,
        (true, amperes) if amperes.abs() < 1.0 / OPEN => OPEN,
        (true, amperes) => -1.0 / amperes,
    }
}
