//! Result tables and progress.

use num_complex::Complex64;
use ohmic_base::SimResult;
use ohmic_device::{Circuit, PROBE, UnknownKind};
use ohmic_results::{Progress, Quantity, Run, TableInfo, Variable};

/// Smallest advance worth telling the observer about.
const PROGRESS_STEP: f64 = 1e-3;

/// The scale column of a table.
pub(crate) fn scale(name: &str, quantity: Quantity) -> Variable {
    Variable { name: name.to_owned(), quantity }
}

/// Whether an element has a branch current of its own. Among the independent
/// sources only a voltage source has one.
pub(crate) fn has_branch(circuit: &Circuit, instance: &str) -> bool {
    let mut unknowns = circuit.topology.unknowns.iter();
    unknowns.any(|info| info.kind == UnknownKind::Current && info.name == instance)
        && !is_measured(circuit, instance)
}

/// Whether the current with the name of an element is that of a source beside it.
fn is_measured(circuit: &Circuit, instance: &str) -> bool {
    let is_behind = |name: &str| name.strip_suffix(PROBE) == Some(instance);
    circuit.topology.unknowns.iter().any(|info| is_behind(&info.name))
}

/// Describes a table with the unknowns that the circuit shows after `leading` columns.
pub(crate) fn table(
    circuit: &Circuit,
    analysis: &'static str,
    complex: bool,
    leading: impl IntoIterator<Item = Variable>,
) -> TableInfo {
    let unknowns = circuit.topology.shown().iter().skip(1).map(|info| match info.kind {
        UnknownKind::Voltage => {
            Variable { name: format!("v({})", info.name), quantity: Quantity::Voltage }
        }
        UnknownKind::Digital => {
            Variable { name: format!("v({})", info.name), quantity: Quantity::Logic }
        }
        UnknownKind::Number => {
            Variable { name: format!("v({})", info.name), quantity: Quantity::Number }
        }
        UnknownKind::Current => {
            Variable { name: format!("i({})", info.name), quantity: Quantity::Current }
        }
    });
    TableInfo {
        analysis,
        title: circuit.title.clone(),
        complex,
        variables: leading.into_iter().chain(unknowns).collect(),
    }
}

/// Sends rows, reusing one buffer.
#[derive(Debug, Default)]
pub(crate) struct RowWriter {
    row: Vec<f64>,
    /// Leaves out the unknowns from this one on.
    shown: usize,
    reported: f64,
}

impl RowWriter {
    /// For a table that [`table`] describes.
    pub(crate) fn of_unknowns(circuit: &Circuit) -> Self {
        Self { shown: circuit.topology.shown().len(), ..Self::default() }
    }

    /// Whether the table has a column for the unknown with this number.
    pub(crate) const fn shows(&self, unknown: usize) -> bool {
        unknown < self.shown
    }

    /// Sends the leading columns, such as the scale, and the unknowns but ground.
    pub(crate) fn real(
        &mut self,
        run: &mut Run<'_>,
        leading: impl IntoIterator<Item = f64>,
        x: &[f64],
    ) -> SimResult<()> {
        self.row.clear();
        self.row.extend(leading);
        self.row.extend_from_slice(&x[1..self.shown]);
        run.sink.row(&self.row)
    }

    /// Sends a frequency and the unknowns, whose first one is ground.
    pub(crate) fn response(
        &mut self,
        run: &mut Run<'_>,
        frequency: f64,
        values: &[Complex64],
    ) -> SimResult<()> {
        self.complex(run, frequency, &values[1..self.shown])
    }

    /// Sends a frequency and complex values.
    pub(crate) fn complex(
        &mut self,
        run: &mut Run<'_>,
        scale: f64,
        values: &[Complex64],
    ) -> SimResult<()> {
        self.row.clear();
        self.row.extend([scale, 0.0]);
        self.row.extend(values.iter().flat_map(|value| [value.re, value.im]));
        run.sink.row(&self.row)
    }

    /// Reports the finished share, leaving out steps too small to see.
    pub(crate) fn progress(&mut self, run: &mut Run<'_>, fraction: f64) {
        if fraction >= self.reported + PROGRESS_STEP || (fraction >= 1.0 && self.reported < 1.0) {
            self.reported = fraction;
            run.observer.progress(&Progress::Fraction(fraction));
        }
    }
}
