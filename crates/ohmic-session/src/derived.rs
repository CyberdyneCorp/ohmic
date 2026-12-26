//! Outputs computed from the unknowns of a circuit, such as `@m1[gm]`.

use ohmic_circuit::DerivedValue;
use ohmic_device::{DcSweep, EvalContext, ExpressionInputs};
use ohmic_results::{Quantity, ResultSink, TableInfo, Variable};

use ohmic_base::{SimError, SimResult};

use crate::{DeviceSetting, Session};

/// Zero degrees Celsius in kelvin.
const CELSIUS: f64 = 273.15;

/// Computes quantities of devices at the rows of an operating point, `.dc` or
/// `.tran`.
#[derive(Clone)]
pub struct RowReader {
    /// The circuit at the present row.
    session: Session,
    sweeps: Vec<DcSweep>,
    /// The values of the sweeps in the last row.
    swept: Vec<f64>,
    x: Vec<f64>,
    state: Vec<f64>,
    drives: Vec<f64>,
    time: Option<f64>,
}

impl RowReader {
    /// Prepares to read results of `session` that the `sweeps` of `.dc` made.
    /// Other analyses have none.
    #[must_use]
    pub fn new(session: &Session, sweeps: &[DcSweep]) -> Self {
        let topology = &session.deck().circuit.topology;
        Self {
            x: vec![0.0; topology.unknowns.len()],
            state: vec![0.0; topology.states],
            drives: vec![0.0; topology.drives],
            session: session.clone(),
            sweeps: sweeps.to_vec(),
            swept: Vec::new(),
            time: None,
        }
    }

    /// Goes to a row: `point` says which one it is, by its time or the values
    /// of the sweeps, and `unknowns` are the values of all unknowns but ground.
    /// What follows them does not matter.
    pub fn go_to(
        &mut self,
        point: &[f64],
        unknowns: impl IntoIterator<Item = f64>,
        is_transient: bool,
    ) -> SimResult<()> {
        for (at, sweep) in self.sweeps.iter().enumerate() {
            let value = point.get(at).copied().unwrap_or(f64::NAN);
            if self.swept.get(at) != Some(&value) {
                apply(&mut self.session, sweep, value)?;
            }
        }
        self.swept = point.to_vec();
        self.time = is_transient.then(|| point.first().copied().unwrap_or_default());
        let mut unknowns = unknowns.into_iter();
        for value in &mut self.x[1..] {
            *value = unknowns.next().ok_or_else(|| {
                SimError::Request("the results do not belong to this circuit".to_owned())
            })?;
        }
        Ok(())
    }

    /// A quantity of a device at this row, if it has such a quantity.
    #[must_use]
    pub fn quantity(&self, device: &str, quantity: &str) -> Option<f64> {
        let circuit = &self.session.deck().circuit;
        let cx =
            EvalContext::of_result(&self.x, &self.state, &self.drives, self.time, &circuit.options);
        circuit.batches.iter().find_map(|batch| batch.query(device, quantity, &cx))
    }

    /// The outputs in [`Deck::derived`](ohmic_circuit::Deck::derived) at this row.
    fn derived(&self) -> impl Iterator<Item = f64> {
        let temperature = self.session.deck().circuit.options.temperature - CELSIUS;
        self.session.deck().derived.iter().map(move |output| match &output.value {
            DerivedValue::Quantity { device, quantity } => {
                self.quantity(device, quantity).unwrap_or(f64::NAN)
            }
            DerivedValue::Expression(expression) => {
                let unknowns = expression.unknowns();
                let values: Vec<f64> = unknowns.iter().map(|at| self.x[at.index()]).collect();
                let time = self.time.unwrap_or_default();
                let inputs = ExpressionInputs { values: &values, time, temperature };
                expression.eval(&inputs, &mut vec![0.0; values.len()])
            }
        })
    }
}

/// Gives the circuit the value of a sweep. Changes made before stay.
fn apply(session: &mut Session, sweep: &DcSweep, value: f64) -> SimResult<()> {
    // As in the analysis: the value of a source, or of a resistor.
    for parameter in ["dc", "r"] {
        let (instance, parameter) = (sweep.target.clone(), parameter.to_owned());
        if session.alter(&DeviceSetting { instance, parameter, value }).is_ok() {
            return Ok(());
        }
    }
    *session = session.at_temperature(value)?;
    Ok(())
}

/// Adds the outputs that the netlist asks for to the rows of an analysis.
pub(crate) struct DerivedSink<'a> {
    inner: &'a mut dyn ResultSink,
    reader: RowReader,
    points: usize,
    is_transient: bool,
    row: Vec<f64>,
}

impl<'a> DerivedSink<'a> {
    pub(crate) fn new(inner: &'a mut dyn ResultSink, reader: RowReader) -> Self {
        Self { inner, reader, points: 0, is_transient: false, row: Vec::new() }
    }
}

impl ResultSink for DerivedSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.points = info.point_columns();
        self.is_transient = info.analysis == "tran";
        let mut info = info.clone();
        let outputs = &self.reader.session.deck().derived;
        info.variables.extend(
            outputs
                .iter()
                .map(|output| Variable { name: output.name.clone(), quantity: Quantity::Other }),
        );
        self.inner.begin(&info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let (point, unknowns) = row.split_at(self.points.min(row.len()));
        self.reader.go_to(point, unknowns.iter().copied(), self.is_transient)?;
        self.row.clear();
        self.row.extend_from_slice(row);
        self.row.extend(self.reader.derived());
        self.inner.row(&self.row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.inner.terminal_currents(at, currents)
    }

    fn end(&mut self) -> SimResult<()> {
        self.inner.end()
    }
}
