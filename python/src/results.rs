//! The classes `Result`, `Analysis` and `Fourier`.

use std::sync::Arc;

use numpy::PyArray1;
use ohmic_base::BusSpec;
use ohmic_session::{
    AnalysisOutcome, FourierOutcome, Harmonic, Measurement, PointOutcome, Variation,
};
use pyo3::exceptions::{PyIndexError, PyKeyError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyIterator, PyTuple};

use crate::run::reason;
use crate::table::{Table, frozen};

pub(crate) use crate::table::Origin;

/// The results of one circuit: its analyses, by name or by number.
///
/// result['tran'] is the transient analysis, and result[0] the first analysis.
#[pyclass(frozen, sequence, module = "ohmic")]
pub(crate) struct Result {
    values: Vec<(String, f64)>,
    analyses: Vec<Py<Analysis>>,
    /// The title of an .alter block, or None.
    #[pyo3(get)]
    name: Option<String>,
    /// Why there are no analyses, or None.
    #[pyo3(get)]
    error: Option<String>,
}

#[derive(FromPyObject)]
enum Key {
    Place(isize),
    Name(String),
}

#[pymethods]
impl Result {
    /// The values that differ from the circuit, such as {'r': 1000.0}.
    #[getter]
    fn values<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let values = PyDict::new(py);
        self.values.iter().try_for_each(|(name, value)| values.set_item(name, value))?;
        Ok(values)
    }

    fn __getitem__(&self, py: Python<'_>, key: Key) -> PyResult<Py<Analysis>> {
        let name = match key {
            Key::Place(place) => {
                let count = self.analyses.len();
                let place = if place < 0 { place + count.cast_signed() } else { place };
                let found = usize::try_from(place).ok().and_then(|at| self.analyses.get(at));
                let missing =
                    || PyIndexError::new_err(format!("no analysis {place}; there are {count}"));
                return found.map(|analysis| analysis.clone_ref(py)).ok_or_else(missing);
            }
            Key::Name(name) => name.to_lowercase(),
        };
        let mut found = self.analyses.iter().filter(|analysis| analysis.get().name == name);
        match (found.next(), found.next()) {
            (Some(analysis), None) => Ok(analysis.clone_ref(py)),
            (Some(_), Some(_)) => Err(PyKeyError::new_err(format!(
                "there are several `{name}` analyses; choose one by its number"
            ))),
            (None, _) => Err(PyKeyError::new_err(format!(
                "there is no `{name}` analysis; there are: {}",
                self.names().join(", ")
            ))),
        }
    }

    /// Whether there is an analysis with this name, or this very analysis.
    fn __contains__(&self, key: &Bound<'_, PyAny>) -> bool {
        let name = key.extract::<String>().map(|name| name.to_lowercase());
        self.analyses.iter().any(|analysis| match &name {
            Ok(name) => analysis.get().name == name,
            Err(_) => analysis.is(key),
        })
    }

    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyIterator>> {
        PyTuple::new(py, &self.analyses)?.try_iter()
    }

    fn __len__(&self) -> usize {
        self.analyses.len()
    }

    fn __repr__(&self) -> String {
        let values = self.values.iter().map(|(name, value)| format!(" {name}={value:?}"));
        format!("<Result{}: {}>", values.collect::<String>(), self.names().join(", "))
    }
}

impl Result {
    pub(crate) fn new(
        py: Python<'_>,
        outcome: PointOutcome,
        origin: Option<Arc<Origin>>,
        vectors: &Arc<[BusSpec]>,
    ) -> PyResult<Self> {
        let error = reason(&outcome);
        let analyses = outcome.analyses.into_iter();
        let analyses = analyses
            .map(|analysis| Py::new(py, Analysis::new(py, analysis, origin.as_ref(), vectors)?));
        Ok(Self {
            values: values_of(&outcome.variation),
            name: outcome.variation.name,
            analyses: analyses.collect::<PyResult<_>>()?,
            error,
        })
    }

    fn names(&self) -> Vec<&'static str> {
        self.analyses.iter().map(|analysis| analysis.get().name).collect()
    }

    /// The first analysis.
    pub(crate) fn first(&self, py: Python<'_>) -> PyResult<Py<Analysis>> {
        let first = self.analyses.first().map(|analysis| analysis.clone_ref(py));
        first.ok_or_else(|| PyValueError::new_err("nothing ran"))
    }
}

/// The changed values by the names that `with_values` takes.
fn values_of(variation: &Variation) -> Vec<(String, f64)> {
    let devices = variation.devices.iter();
    let devices = devices.map(|set| (format!("{}[{}]", set.instance, set.parameter), set.value));
    variation.parameters.iter().cloned().chain(devices).collect()
}

/// The results of one analysis: signals by name, measurements and more.
///
/// analysis['v(out)'] finds a signal as a Table does. Most analyses have one table, and a signal that is
/// in several has to be taken from one of tables.
#[pyclass(frozen, module = "ohmic")]
pub(crate) struct Analysis {
    /// The name of the statement, such as 'tran'.
    #[pyo3(get)]
    name: &'static str,
    tables: Vec<Py<Table>>,
    measurements: Vec<Measurement>,
    fourier: Vec<Py<Fourier>>,
    messages: Vec<String>,
    /// Tests in the circuit that have failed.
    failures: Vec<String>,
    /// Why the analysis stopped early, or None.
    #[pyo3(get)]
    error: Option<String>,
}

#[pymethods]
impl Analysis {
    /// The tables by name, such as 'noise' and 'integrated noise'.
    #[getter]
    fn tables<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let tables = PyDict::new(py);
        self.tables.iter().try_for_each(|table| tables.set_item(table.get().name(), table))?;
        Ok(tables)
    }

    /// The results of .meas by name. One without a value is nan, and a warning says why.
    #[getter]
    fn measurements<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let measured = PyDict::new(py);
        for Measurement { name, value } in &self.measurements {
            measured.set_item(name, value.as_ref().copied().unwrap_or(f64::NAN))?;
        }
        Ok(measured)
    }

    /// The results of .four, in the order of the netlist.
    #[getter]
    fn fourier<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, &self.fourier)
    }

    /// What the models of devices write, such as with $strobe in Verilog-A.
    #[getter]
    fn messages<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, &self.messages)
    }

    /// The tests in the circuit that have failed: assertions, $error and $fatal of modules in
    /// SystemVerilog. The results are there all the same.
    #[getter]
    fn failures<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, &self.failures)
    }

    /// The time, frequency or swept value that the signals depend on, or None for single values.
    #[getter]
    fn scale(&self, py: Python<'_>) -> PyResult<Option<Py<PyArray1<f64>>>> {
        let mut scales = self.tables.iter().filter_map(|table| table.get().scale(py));
        match (scales.next(), scales.next()) {
            (Some(_), Some(_)) => Err(PyValueError::new_err(format!(
                "`{}` has several tables with a scale: {}; use tables",
                self.name,
                self.names(|_| true).join(", ")
            ))),
            (scale, _) => Ok(scale),
        }
    }

    /// Return the names of the signals of all tables.
    fn keys(&self, py: Python<'_>) -> PyResult<Vec<String>> {
        let mut names = Vec::new();
        for table in &self.tables {
            for name in table.call_method0(py, "keys")?.extract::<Vec<String>>(py)? {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        Ok(names)
    }

    /// Return the unit of a signal, such as 'V', or an empty text if it has none.
    fn unit(&self, py: Python<'_>, signal: &str) -> PyResult<Py<PyAny>> {
        self.table_with(signal)?.call_method1(py, "unit", (signal,))
    }

    fn __getitem__(&self, py: Python<'_>, signal: &str) -> PyResult<Py<PyAny>> {
        self.table_with(signal)?.bind(py).get_item(signal).map(Bound::unbind)
    }

    fn __contains__(&self, py: Python<'_>, signal: &str) -> PyResult<bool> {
        for table in &self.tables {
            if table.get().__contains__(py, signal)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyIterator>> {
        self.keys(py)?.into_pyobject(py)?.try_iter()
    }

    fn __len__(&self, py: Python<'_>) -> PyResult<usize> {
        self.keys(py).map(|names| names.len())
    }

    fn __repr__(&self) -> String {
        let end = if self.error.is_some() { ", failed" } else { "" };
        format!("<Analysis {}: {}{end}>", self.name, self.names(|_| true).join(", "))
    }
}

impl Analysis {
    fn new(
        py: Python<'_>,
        outcome: AnalysisOutcome,
        origin: Option<&Arc<Origin>>,
        vectors: &Arc<[BusSpec]>,
    ) -> PyResult<Self> {
        let AnalysisOutcome { spec, tables, measurements, fourier, texts, warnings, error, .. } =
            outcome;
        let table = |table| {
            let (origin, vectors) = (origin.map(Arc::clone), Arc::clone(vectors));
            Py::new(py, Table::new(py, table, &spec, origin, vectors)?)
        };
        let fourier = fourier.into_iter().filter_map(|found| Fourier::new(py, found).transpose());
        Ok(Self {
            name: spec.name(),
            tables: tables.into_iter().map(table).collect::<PyResult<_>>()?,
            measurements,
            fourier: fourier.collect::<PyResult<_>>()?,
            messages: texts,
            failures: warnings
                .iter()
                .filter(|warning| warning.is_failure())
                .map(ToString::to_string)
                .collect(),
            error: error.map(|error| error.to_string()),
        })
    }

    /// The names of some tables.
    fn names(&self, choose: impl Fn(&Table) -> bool) -> Vec<&'static str> {
        let tables = self.tables.iter().map(Py::get).filter(|table| choose(table));
        tables.map(Table::name).collect()
    }

    /// The one table with a signal. If none has it, the first explains that.
    fn table_with(&self, signal: &str) -> PyResult<&Py<Table>> {
        let mut found = self.tables.iter().filter(|table| table.get().has(signal));
        match (found.next(), found.next()) {
            (Some(table), None) => Ok(table),
            (Some(_), Some(_)) => Err(PyKeyError::new_err(format!(
                "`{signal}` is in several tables; choose one, as in tables['{}']",
                self.names(|table| table.has(signal)).join("'] or tables['")
            ))),
            (None, _) => self
                .tables
                .first()
                .ok_or_else(|| PyKeyError::new_err(format!("`{}` gave no results", self.name))),
        }
    }
}

/// The harmonics of a signal from a .four statement.
#[pyclass(frozen, module = "ohmic")]
pub(crate) struct Fourier {
    /// The signal, such as 'v(out)'.
    #[pyo3(get)]
    signal: String,
    /// The frequency of the fundamental in hertz.
    #[pyo3(get)]
    frequency: f64,
    /// The mean value.
    #[pyo3(get)]
    dc: f64,
    /// The frequencies of the harmonics in hertz, from the fundamental up.
    #[pyo3(get)]
    frequencies: Py<PyArray1<f64>>,
    /// The amplitudes, in the unit of the signal.
    #[pyo3(get)]
    magnitudes: Py<PyArray1<f64>>,
    /// The phases in degrees.
    #[pyo3(get)]
    phases: Py<PyArray1<f64>>,
    /// The total harmonic distortion in percent, or None without a fundamental.
    #[pyo3(get)]
    thd: Option<f64>,
}

#[pymethods]
impl Fourier {
    fn __repr__(&self) -> String {
        format!("<Fourier {} at {:?} Hz>", self.signal, self.frequency)
    }
}

impl Fourier {
    /// Nothing if there are no harmonics, for which there is a warning.
    fn new(py: Python<'_>, outcome: FourierOutcome) -> PyResult<Option<Py<Self>>> {
        let FourierOutcome { signal, frequency, result: Ok(found) } = outcome else {
            return Ok(None);
        };
        let column =
            |part: fn(&Harmonic) -> f64| frozen(py, found.harmonics.iter().map(part).collect());
        let fourier = Self {
            signal,
            frequency,
            dc: found.dc,
            frequencies: column(|harmonic| harmonic.frequency)?,
            magnitudes: column(|harmonic| harmonic.magnitude)?,
            phases: column(|harmonic| harmonic.phase)?,
            thd: found.total_harmonic_distortion(),
        };
        Py::new(py, fourier).map(Some)
    }
}
