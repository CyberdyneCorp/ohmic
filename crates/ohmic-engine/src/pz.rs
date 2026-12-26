//! Poles and zeros of a transfer function: `.pz`.
//!
//! With `A(s) = G + s C`, a current into the input `b` and a voltage `c` at the
//! output, the transfer is `c·A^-1 b`. Its poles are the roots of `det A` and
//! its zeros those of `A` bordered by `b` and `c`. A voltage source at the
//! input adds its own current and equation, so then `A` bordered by `b` twice
//! has the poles. The zeros stay the same.

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult, SimWarning, Unknown};
use ohmic_device::{Circuit, Drive, UnknownKind};
use ohmic_results::{Quantity, Run, TableInfo};

use crate::ac::Linearised;
use crate::blocks::{self, Entry};
use crate::output;

/// Most unknowns of a circuit. The work grows with the third power.
const MOST_UNKNOWNS: usize = 1500;

/// The transfer function that is examined.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Transfer {
    pub(crate) input: [Unknown; 2],
    pub(crate) output: [Unknown; 2],
    pub(crate) drive: Drive,
}

/// Runs `.pz`.
pub(crate) fn run(
    circuit: &Circuit,
    transfer: Transfer,
    poles: bool,
    zeros: bool,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let reject = |message: String| Err(SimError::Request(message));
    check(circuit, transfer)?;
    crate::toolkit::forbid_frequency(circuit, "`.pz`")?;
    let mut linearised = Linearised::new(circuit, run.observer, run.cancel)?;
    if let Some(device) = linearised.dispersive() {
        return reject(format!(
            "`.pz` cannot handle a delay or a transmission line, which has no finite number of \
             poles and zeros: `{device}`"
        ));
    }
    if linearised.needs_digits_at_rest() {
        run.observer.warning(&SimWarning::ImprecisePoles);
    }
    let equations = Equations::new(circuit, &linearised);
    let mut found: Vec<(String, Complex64)> = Vec::new();
    if poles {
        let (size, entries) = match transfer.drive {
            Drive::Current => equations.plain(),
            Drive::Voltage => equations.bordered(transfer.input, transfer.input),
        };
        let Ok(roots) = blocks::roots(size, &entries, run.cancel)? else {
            return reject(no_poles(transfer.drive).to_owned());
        };
        found.extend((1..).zip(roots).map(|(index, root)| (format!("pole({index})"), root)));
    }
    if zeros {
        let (size, entries) = equations.bordered(transfer.input, transfer.output);
        let Ok(roots) = blocks::roots(size, &entries, run.cancel)? else {
            let message = "the output of `.pz` does not depend on the input at any frequency";
            return reject(message.to_owned());
        };
        found.extend((1..).zip(roots).map(|(index, root)| (format!("zero({index})"), root)));
    }
    if found.is_empty() {
        let what = match (poles, zeros) {
            (true, false) => "poles",
            (false, true) => "zeros",
            _ => "poles or zeros",
        };
        return reject(format!("this transfer function has no {what}"));
    }
    run.sink.begin(&TableInfo {
        analysis: "pz",
        title: circuit.title.clone(),
        complex: true,
        variables: found.iter().map(|(name, _)| output::scale(name, Quantity::Other)).collect(),
    })?;
    let row: Vec<f64> = found.iter().flat_map(|(_, root)| [root.re, root.im]).collect();
    run.sink.row(&row)?;
    run.sink.end()
}

fn no_poles(drive: Drive) -> &'static str {
    match drive {
        Drive::Current => {
            "the circuit of `.pz` has no unique response at any frequency; \
             with `cur`, look for nodes that nothing connects to the rest"
        }
        Drive::Voltage => {
            "the circuit of `.pz` has no unique response at any frequency; \
             with `vol`, look for a voltage source without an `ac` value across the input"
        }
    }
}

fn check(circuit: &Circuit, Transfer { input, output, drive }: Transfer) -> SimResult<()> {
    let unknowns = &circuit.topology.unknowns;
    let reject = |message: String| Err(SimError::Request(message));
    let is_node = |node: &Unknown| {
        unknowns.get(node.index()).is_some_and(|info| info.kind == UnknownKind::Voltage)
    };
    if !input.iter().chain(&output).all(|node| node.is_ground() || is_node(node)) {
        return reject("a node of `.pz` is not in the circuit".to_owned());
    }
    if input[0] == input[1] || output[0] == output[1] {
        return reject("input and output of `.pz` each need two different nodes".to_owned());
    }
    let same = output == input || output == [input[1], input[0]];
    if same && drive == Drive::Voltage {
        return reject("with `vol` the output of `.pz` cannot be the input itself".to_owned());
    }
    if unknowns.len() > MOST_UNKNOWNS + 1 {
        return reject(format!(
            "`.pz` handles circuits of up to {MOST_UNKNOWNS} nodes and branches; this one has {}",
            unknowns.len() - 1
        ));
    }
    Ok(())
}

/// The small-signal equations as a list of entries.
struct Equations {
    /// The place of each unknown, or `None` where it is held at zero.
    places: Vec<Option<usize>>,
    size: usize,
    entries: Vec<Entry>,
}

impl Equations {
    /// Voltage sources with an `ac` value stand for the signal at the input,
    /// so they are taken out of the circuit. The others hold their voltage.
    fn new(circuit: &Circuit, linearised: &Linearised<'_>) -> Self {
        let topology = &circuit.topology;
        let mut removed = vec![false; topology.unknowns.len()];
        for branch in circuit.batches.iter().flat_map(|batch| batch.signal_branches()) {
            removed[branch.index()] = true;
        }
        let mut size = 0;
        let places: Vec<Option<usize>> = removed
            .iter()
            .enumerate()
            .map(|(index, &removed)| {
                if index == 0 || removed {
                    return None;
                }
                size += 1;
                Some(size - 1)
            })
            .collect();
        let evaluation = linearised.evaluation();
        let entries = topology.entries.iter().enumerate().filter_map(|(slot, (row, column))| {
            let (row, column) = (places[row.index()]?, places[column.index()]?);
            Some((row, column, evaluation.g[slot], evaluation.c[slot]))
        });
        let entries = entries.collect();
        Self { places, size, entries }
    }

    fn plain(&self) -> (usize, Vec<Entry>) {
        (self.size, self.entries.clone())
    }

    /// Adds the input as a column and the output as a row.
    fn bordered(&self, input: [Unknown; 2], output: [Unknown; 2]) -> (usize, Vec<Entry>) {
        let mut entries = self.entries.clone();
        let place = |node: Unknown| self.places[node.index()];
        for (node, sign) in input.into_iter().zip([1.0, -1.0]) {
            entries.extend(place(node).map(|row| (row, self.size, sign, 0.0)));
        }
        for (node, sign) in output.into_iter().zip([1.0, -1.0]) {
            entries.extend(place(node).map(|column| (self.size, column, sign, 0.0)));
        }
        (self.size + 1, entries)
    }
}
