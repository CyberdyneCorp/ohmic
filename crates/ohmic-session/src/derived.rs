//! Outputs computed from the unknowns of a circuit, such as `@m1[gm]`.

use num_complex::Complex64;
use ohmic_circuit::{Derived, DerivedValue, DeviceQuantity};
use ohmic_device::{AnalysisSpec, DcSweep, DeviceBatch, EvalContext};
use ohmic_results::{
    LOSSES, MemorySink, Quantity, RATINGS, ResultSink, Run, Silent, TableInfo, Variable,
};

use ohmic_base::{CancelToken, SimError, SimResult};

use crate::hidden::is_hidden;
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
    /// How many unknowns a row has, ground included.
    shown: usize,
    state: Vec<f64>,
    drives: Vec<f64>,
    time: Option<f64>,
    /// Where the devices of the outputs are, in the order of their quantities.
    places: Vec<Place>,
}

/// Where a device was found: its batch, and its place there.
#[derive(Clone, Copy, Default)]
struct Place {
    batch: usize,
    device: usize,
}

impl Place {
    /// A quantity of a device, or `NAN` if there is none.
    fn query(
        &mut self,
        batches: &[Box<dyn DeviceBatch>],
        wanted: &DeviceQuantity,
        cx: &EvalContext<'_>,
    ) -> f64 {
        let DeviceQuantity { device, quantity } = wanted;
        let known = batches.get(self.batch);
        let known = known.and_then(|it| it.query_near(&mut self.device, device, quantity, cx));
        known.unwrap_or_else(|| {
            for (batch, candidate) in batches.iter().enumerate() {
                if let Some(value) = candidate.query_near(&mut self.device, device, quantity, cx) {
                    self.batch = batch;
                    return value;
                }
            }
            f64::NAN
        })
    }
}

impl RowReader {
    /// Prepares to read results of `session` that the `sweeps` of `.dc` made.
    /// Other analyses have none.
    #[must_use]
    pub fn new(session: &Session, sweeps: &[DcSweep]) -> Self {
        let topology = &session.deck().circuit.topology;
        let outputs = session.deck().derived.iter();
        let count = outputs.map(|output| output.value.quantities().len()).sum();
        Self {
            places: vec![Place::default(); count],
            x: vec![0.0; topology.unknowns.len()],
            shown: topology.shown().len(),
            state: vec![0.0; topology.states],
            drives: vec![0.0; topology.drives],
            session: session.clone(),
            sweeps: sweeps.to_vec(),
            swept: Vec::new(),
            time: None,
        }
    }

    /// Goes to a row: `point` says which one it is, by its time or the values
    /// of the sweeps, and `unknowns` are the values of the unknowns that results show, but
    /// ground. What follows them does not matter.
    pub fn go_to(
        &mut self,
        point: &[f64],
        unknowns: impl IntoIterator<Item = f64>,
        is_transient: bool,
    ) -> SimResult<()> {
        let topology = &self.session.deck().circuit.topology;
        let meters = topology.meters.clone();
        let mut unknowns = unknowns.into_iter();
        let all: Vec<f64> = topology.shown()[1..]
            .iter()
            .map_while(|info| if is_hidden(&info.name) { Some(0.0) } else { unknowns.next() })
            .collect();
        self.go_to_all(point, all, is_transient)?;
        for (inner, outer) in meters {
            self.x[inner.index()] = self.x[outer.index()];
        }
        Ok(())
    }

    /// The same with the values of the nodes that results hide.
    fn go_to_all(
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
        for value in &mut self.x[1..self.shown] {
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

    /// Adds the outputs in [`Deck::derived`](ohmic_circuit::Deck::derived) at this row to `row`.
    fn add_derived(&mut self, row: &mut Vec<f64>) {
        let deck = self.session.deck();
        let circuit = &deck.circuit;
        let cx =
            EvalContext::of_result(&self.x, &self.state, &self.drives, self.time, &circuit.options);
        let (time, temperature) =
            (self.time.unwrap_or_default(), circuit.options.temperature - CELSIUS);
        let mut places = self.places.iter_mut();
        for output in &deck.derived {
            let wanted = output.value.quantities().iter().zip(&mut places);
            let quantities: Vec<f64> =
                wanted.map(|(wanted, place)| place.query(&circuit.batches, wanted, &cx)).collect();
            row.push(output.value.eval(&self.x, &quantities, time, temperature));
        }
    }

    /// The quantities of devices that an output reads, at this row.
    fn quantities_of(&self, value: &DerivedValue) -> Vec<f64> {
        let of = |device: &str, quantity: &str| self.quantity(device, quantity).unwrap_or(f64::NAN);
        value.quantities().iter().map(|wanted| of(&wanted.device, &wanted.quantity)).collect()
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
    /// Whether the table is not that of the unknowns but of `.losses` or `.ratings`.
    is_summary: bool,
    row: Vec<f64>,
}

impl<'a> DerivedSink<'a> {
    pub(crate) fn new(inner: &'a mut dyn ResultSink, reader: RowReader) -> Self {
        Self { inner, reader, points: 0, is_transient: false, is_summary: false, row: Vec::new() }
    }
}

impl ResultSink for DerivedSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.is_summary = matches!(info.analysis, LOSSES | RATINGS);
        if self.is_summary {
            return self.inner.begin(info);
        }
        self.points = info.point_columns();
        self.is_transient = info.analysis == "tran";
        let mut info = info.clone();
        let outputs = &self.reader.session.deck().derived;
        info.variables.extend(outputs.iter().map(column));
        self.inner.begin(&info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        if self.is_summary {
            return self.inner.row(row);
        }
        let (point, unknowns) = row.split_at(self.points.min(row.len()));
        self.reader.go_to_all(point, unknowns.iter().copied(), self.is_transient)?;
        self.row.clear();
        self.row.extend_from_slice(row);
        self.reader.add_derived(&mut self.row);
        self.inner.row(&self.row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.inner.terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        self.inner.opening(at, column, is_open)
    }

    fn end(&mut self) -> SimResult<()> {
        self.inner.end()
    }
}

fn column(output: &Derived) -> Variable {
    Variable { name: output.name.clone(), quantity: Quantity::Other }
}

/// An output of a small-signal analysis.
struct Output {
    derived: Derived,
    /// The quantities that it reads.
    quantities: Vec<f64>,
    /// How a power changes with each unknown.
    slopes: Vec<f64>,
}

impl Output {
    fn at(&self, x: &[Complex64], temperature: f64) -> Complex64 {
        let Derived { value, is_power, .. } = &self.derived;
        if !is_power {
            return value.eval_small_signal(x, &self.quantities, temperature);
        }
        let unknowns = value.unknowns().iter().map(|(at, _)| x[at.index()]);
        unknowns.zip(&self.slopes).map(|(x, slope)| x * slope).sum()
    }
}

/// Adds outputs to the rows of `.ac`, `.disto` and `.noise`. Quantities of
/// devices are those at the operating point, as in ngspice.
pub(crate) struct SmallSignalSink<'a> {
    inner: &'a mut dyn ResultSink,
    outputs: Vec<Output>,
    /// In degrees Celsius.
    temperature: f64,
    is_complex: bool,
    x: Vec<Complex64>,
    row: Vec<f64>,
}

impl<'a> SmallSignalSink<'a> {
    /// `None` if `analysis` has none of the outputs of `session`.
    pub(crate) fn new(
        inner: &'a mut dyn ResultSink,
        session: &Session,
        analysis: &AnalysisSpec,
        cancel: &CancelToken,
    ) -> SimResult<Option<Self>> {
        let fits = |output: &&Derived| match analysis {
            AnalysisSpec::Noise { .. } => output.value.unknowns().is_empty(),
            AnalysisSpec::Distortion { .. } if output.is_power => false,
            _ => output.value.obstacle().is_none(),
        };
        let deck = session.deck();
        let outputs: Vec<&Derived> = deck.derived.iter().filter(fits).collect();
        if outputs.is_empty() {
            return Ok(None);
        }
        let mut reader = RowReader::new(session, &[]);
        let needs_point =
            |output: &&Derived| output.is_power || !output.value.quantities().is_empty();
        if outputs.iter().any(needs_point) {
            reader.go_to_all(&[], operating_point(session, cancel)?, false)?;
        }
        let temperature = deck.circuit.options.temperature - CELSIUS;
        let prepare = |derived: &Derived| {
            let quantities = reader.quantities_of(&derived.value);
            let slopes = derived.value.slopes(&reader.x, &quantities, temperature);
            Output { derived: derived.clone(), quantities, slopes }
        };
        Ok(Some(Self {
            inner,
            outputs: outputs.into_iter().map(prepare).collect(),
            temperature,
            is_complex: false,
            x: vec![Complex64::ZERO; deck.circuit.topology.unknowns.len()],
            row: Vec::new(),
        }))
    }
}

/// The unknowns but ground. The analysis itself reports the warnings of the search.
fn operating_point(session: &Session, cancel: &CancelToken) -> SimResult<Vec<f64>> {
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel };
    ohmic_engine::run(&session.deck().circuit, &AnalysisSpec::Op, &mut run)?;
    let tables = sink.into_tables();
    Ok(tables.iter().flat_map(|table| &table.columns).filter_map(|c| c.first().copied()).collect())
}

impl ResultSink for SmallSignalSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.is_complex = info.complex;
        let mut info = info.clone();
        info.variables.extend(self.outputs.iter().map(|output| column(&output.derived)));
        self.inner.begin(&info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        self.row.clear();
        self.row.extend_from_slice(row);
        if self.is_complex {
            // The frequency stands in the place of ground.
            let pairs = row.as_chunks().0.iter().map(|&[re, im]| Complex64::new(re, im));
            self.x.iter_mut().zip(pairs).for_each(|(x, value)| *x = value);
        }
        for output in &self.outputs {
            let value = output.at(&self.x, self.temperature);
            self.row.push(value.re);
            if self.is_complex {
                self.row.push(value.im);
            }
        }
        self.inner.row(&self.row)
    }

    fn end(&mut self) -> SimResult<()> {
        self.inner.end()
    }
}
