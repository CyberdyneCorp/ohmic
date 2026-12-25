//! Result tables and progress.

use num_complex::Complex64;
use ohmic_base::SimResult;
use ohmic_device::{Circuit, UnknownKind};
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
}

/// Describes a table with every unknown of the circuit after `leading` columns.
pub(crate) fn table(
    circuit: &Circuit,
    analysis: &'static str,
    complex: bool,
    leading: impl IntoIterator<Item = Variable>,
) -> TableInfo {
    let unknowns = circuit.topology.unknowns.iter().skip(1).map(|info| match info.kind {
        UnknownKind::Voltage => {
            Variable { name: format!("v({})", info.name), quantity: Quantity::Voltage }
        }
        UnknownKind::Digital => {
            Variable { name: format!("v({})", info.name), quantity: Quantity::Logic }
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
    reported: f64,
}

impl RowWriter {
    /// Sends the leading columns, such as the scale, and every unknown except ground.
    pub(crate) fn real(
        &mut self,
        run: &mut Run<'_>,
        leading: impl IntoIterator<Item = f64>,
        x: &[f64],
    ) -> SimResult<()> {
        self.row.clear();
        self.row.extend(leading);
        self.row.extend_from_slice(&x[1..]);
        run.sink.row(&self.row)
    }

    /// Sends a frequency and one complex value per equation.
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
