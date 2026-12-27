//! The class `Table`: signals of one analysis as arrays.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use numpy::{Complex64, PyArray1, PyArrayMethods, PyReadonlyArray1};
use ohmic_base::{BusSpec, CancelToken, SimError, SimResult};
use ohmic_device::{AnalysisSpec, DcSweep};
use ohmic_results::{Bus, Openings, Part, Signal, TableInfo, VcdOptions, VcdWriter};
use ohmic_session::{RowReader, Session, Variation};
use pyo3::exceptions::{PyKeyError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyIterator;

use crate::errors::refused;
use crate::{task, values};

/// How many names a message lists.
const MOST_NAMED: usize = 12;

/// The circuit that results come from, for values of devices that are asked for later.
pub(crate) struct Origin {
    session: Arc<Session>,
    variation: Variation,
    /// The circuit at this point, once it was needed.
    at_point: OnceLock<Arc<Session>>,
}

impl Origin {
    pub(crate) const fn new(session: Arc<Session>, variation: Variation) -> Self {
        Self { session, variation, at_point: OnceLock::new() }
    }

    fn session(&self) -> SimResult<Arc<Session>> {
        if let Some(session) = self.at_point.get() {
            return Ok(Arc::clone(session));
        }
        let session = if self.variation.is_nominal() {
            Arc::clone(&self.session)
        } else {
            Arc::new(self.session.at(&self.variation).0?)
        };
        Ok(Arc::clone(self.at_point.get_or_init(|| session)))
    }
}

/// The values of every variable, in the order of the names.
enum Columns {
    Real(Vec<Py<PyArray1<f64>>>),
    Complex(Vec<Py<PyArray1<Complex64>>>),
}

/// The signals of an analysis by name, as read-only arrays.
///
/// table['v(out)'] is an array with one value for each value of scale, or a single number (an array
/// without dimensions) if there is no scale. Results of small signals are complex. The case of names
/// does not matter, and they are those of .print: 'v(a,b)' is a difference, and 'vdb(out)',
/// 'vm(out)' and 'vp(out)' are decibels, magnitude and phase in radians. '@m1[gm]' is a value
/// of a device, in results of op, dc and tran.
#[pyclass(frozen, module = "ohmic")]
pub(crate) struct Table {
    info: TableInfo,
    columns: Columns,
    scale: Option<Py<PyArray1<f64>>>,
    rows: usize,
    /// Whether the analysis reached its end.
    #[pyo3(get)]
    complete: bool,
    origin: Option<Arc<Origin>>,
    sweeps: Vec<DcSweep>,
    /// The vectors at the pins of Verilog modules.
    vectors: Arc<[BusSpec]>,
    openings: Openings,
}

#[pymethods]
impl Table {
    /// What the table holds, such as 'tran'. Some analyses have several, as noise has
    /// 'noise' and 'integrated noise'.
    #[getter]
    pub(crate) fn name(&self) -> &'static str {
        self.info.analysis
    }

    /// The time, frequency or swept value that the signals depend on, or None for single values.
    #[getter]
    pub(crate) fn scale(&self, py: Python<'_>) -> Option<Py<PyArray1<f64>>> {
        self.scale.as_ref().map(|scale| scale.clone_ref(py))
    }

    /// Return the names of the signals. The scale comes first.
    fn keys(&self) -> Vec<&str> {
        self.info.variables.iter().map(|variable| variable.name.as_str()).collect()
    }

    /// Return the unit of a signal, such as 'V', or an empty text if it has none.
    fn unit(&self, py: Python<'_>, signal: &str) -> PyResult<&'static str> {
        match self.resolve(signal) {
            Ok(signal) => Ok(signal.variable.quantity.unit()),
            Err(_) if self.has_device_value(py, signal)? => Ok(""),
            Err(message) => Err(PyKeyError::new_err(message)),
        }
    }

    /// The vectors at the pins of Verilog modules, such as 'n1.q', each with the names of its bits.
    /// The highest bit comes first.
    #[getter]
    fn buses(&self) -> BTreeMap<String, Vec<&str>> {
        let name = |column: &usize| self.info.variables[*column].name.as_str();
        let buses = Bus::known(&self.vectors, &self.info).into_iter();
        buses.map(|bus| (bus.name, bus.columns.iter().map(name).collect())).collect()
    }

    /// Write the digital signals of a transient analysis to a value change dump (VCD), which programs
    /// such as GTKWave show.
    ///
    /// Every change is at its own time, and the vectors of Verilog modules are vectors. signals names
    /// analog ones to add, or 'all'. buses shows bits as one signal: 'd[7:0]', or 'sum=c,s1,s0' with
    /// the highest bit first. Analog nodes count as 1 above the middle of their common range, or above
    /// the voltage after '@', as in 'd[7:0]@1.2'.
    #[pyo3(signature = (path, *, signals = Vec::new(), buses = Vec::new()))]
    fn write_vcd(
        &self,
        py: Python<'_>,
        path: PathBuf,
        signals: Vec<String>,
        buses: Vec<String>,
    ) -> PyResult<()> {
        let buses: Vec<&str> = buses.iter().map(String::as_str).collect();
        let options = VcdOptions::choose(&self.info, &self.vectors, &buses, &signals);
        let options = options.map_err(PyValueError::new_err)?;
        let columns = match &self.columns {
            Columns::Real(columns) => {
                let columns = readable(py, columns)?;
                slices(&columns)?.into_iter().map(<[f64]>::to_vec).collect()
            }
            // The writer refuses these.
            Columns::Complex(_) => Vec::new(),
        };
        let table = ohmic_results::Table {
            info: self.info.clone(),
            columns,
            complete: self.complete,
            openings: self.openings.clone(),
        };
        let cancel = CancelToken::default();
        let write = || {
            // Nothing is overwritten by a request that makes no sense.
            let mut writer = VcdWriter::new(&table, &options)?;
            let mut file = File::create(&path)?;
            while let Some(piece) = writer.next_piece(&table) {
                cancel.check()?;
                file.write_all(piece.as_bytes())?;
            }
            Ok(())
        };
        task::run(py, &cancel, write)?.map_err(|error| match error {
            SimError::Io(error) => error.into(),
            other => refused(&other),
        })
    }

    fn __getitem__(&self, py: Python<'_>, signal: &str) -> PyResult<Py<PyAny>> {
        match self.resolve(signal) {
            Ok(signal) => self.values(py, &signal),
            Err(message) => match self.device_values(py, signal, self.rows)? {
                Some(values) => self.shaped(py, frozen(py, values)?),
                None => Err(PyKeyError::new_err(message)),
            },
        }
    }

    pub(crate) fn __contains__(&self, py: Python<'_>, signal: &str) -> PyResult<bool> {
        Ok(self.has(signal) || self.has_device_value(py, signal)?)
    }

    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyIterator>> {
        self.keys().into_pyobject(py)?.try_iter()
    }

    fn __len__(&self) -> usize {
        self.info.variables.len()
    }

    fn __repr__(&self) -> String {
        let end = if self.complete { "" } else { ", incomplete" };
        let count = self.info.variables.len();
        format!("<Table {}: {count} signals, {} rows{end}>", self.info.analysis, self.rows)
    }
}

impl Table {
    pub(crate) fn new(
        py: Python<'_>,
        table: ohmic_results::Table,
        spec: &AnalysisSpec,
        origin: Option<Arc<Origin>>,
        vectors: Arc<[BusSpec]>,
    ) -> PyResult<Self> {
        let rows = table.rows();
        let ohmic_results::Table { info, columns, complete, openings } = table;
        let columns = if info.complex {
            let pairs = |column: Vec<f64>| {
                column.as_chunks().0.iter().map(|&[re, im]| Complex64::new(re, im)).collect()
            };
            let columns = columns.into_iter().map(|column| frozen(py, pairs(column)));
            Columns::Complex(columns.collect::<PyResult<_>>()?)
        } else {
            Columns::Real(columns.into_iter().map(|c| frozen(py, c)).collect::<PyResult<_>>()?)
        };
        let scale = match &columns {
            _ if !info.has_scale() => None,
            Columns::Real(columns) => columns.first().map(|first| first.clone_ref(py)),
            // Frequencies are stored as complex numbers without an imaginary part.
            Columns::Complex(columns) => match columns.first() {
                Some(first) => {
                    let first = first.bind(py).try_readonly()?;
                    Some(frozen(py, first.as_array().iter().map(|value| value.re).collect())?)
                }
                None => None,
            },
        };
        let sweeps = match spec {
            AnalysisSpec::Dc(sweeps) => sweeps.clone(),
            _ => Vec::new(),
        };
        let has_devices = matches!(info.analysis, "op" | "dc" | "tran");
        let origin = origin.filter(|_| has_devices);
        Ok(Self { info, columns, scale, rows, complete, origin, sweeps, vectors, openings })
    }

    /// Whether the results have a column or a combination of columns with this name.
    pub(crate) fn has(&self, signal: &str) -> bool {
        Signal::resolve(&self.info, signal).is_ok()
    }

    /// Finds a signal. The error lists what there is.
    fn resolve(&self, name: &str) -> std::result::Result<Signal, String> {
        Signal::resolve(&self.info, name).map_err(|message| {
            let names = self.keys();
            let shown = names.iter().take(MOST_NAMED).copied().collect::<Vec<_>>().join(", ");
            let more = if names.len() > MOST_NAMED { ", ..." } else { "" };
            format!("{message}; it has {shown}{more}")
        })
    }

    /// The values of a signal. A column is shared and not copied.
    fn values(&self, py: Python<'_>, signal: &Signal) -> PyResult<Py<PyAny>> {
        let column = signal.as_column();
        if let (Some(0), Some(scale)) = (column, &self.scale) {
            return Ok(scale.clone_ref(py).into_any());
        }
        match &self.columns {
            Columns::Real(columns) => {
                if let Some(column) = column.and_then(|at| columns.get(at)) {
                    return self.shaped(py, column.clone_ref(py));
                }
                let columns = readable(py, columns)?;
                let columns = slices(&columns)?;
                let cell = |row: usize| signal.combine(|at| [columns[at][row], 0.0])[0];
                self.shaped(py, frozen(py, (0..self.rows).map(cell).collect())?)
            }
            Columns::Complex(columns) => {
                if let Some(column) = column.and_then(|at| columns.get(at)) {
                    return self.shaped(py, column.clone_ref(py));
                }
                let columns = readable(py, columns)?;
                let columns = slices(&columns)?;
                let cell =
                    |row: usize| signal.combine(|at| [columns[at][row].re, columns[at][row].im]);
                let cells = (0..self.rows).map(cell);
                if signal.part == Part::Native {
                    let values = cells.map(|[re, im]| Complex64::new(re, im)).collect();
                    self.shaped(py, frozen(py, values)?)
                } else {
                    self.shaped(py, frozen(py, cells.map(|[value, _]| value).collect())?)
                }
            }
        }
    }

    /// Takes the dimension away from single values.
    fn shaped<T>(&self, py: Python<'_>, array: Py<PyArray1<T>>) -> PyResult<Py<PyAny>> {
        if self.scale.is_some() || self.rows != 1 {
            return Ok(array.into_any());
        }
        array.call_method1(py, "reshape", (Vec::<usize>::new(),))
    }

    /// Whether [`device_values`](Self::device_values) finds something. One row tells.
    fn has_device_value(&self, py: Python<'_>, name: &str) -> PyResult<bool> {
        Ok(self.rows > 0 && self.device_values(py, name, 1)?.is_some())
    }

    /// The values of `@m1[gm]` in the first `rows`, or nothing if `name` is no such text or there
    /// are none.
    fn device_values(&self, py: Python<'_>, name: &str, rows: usize) -> PyResult<Option<Vec<f64>>> {
        let name = name.trim().to_lowercase();
        let (Some(origin), Some((device, quantity)), Columns::Real(columns)) = (
            &self.origin,
            values::quantity(&name).filter(|_| name.starts_with('@')),
            &self.columns,
        ) else {
            return Ok(None);
        };
        let columns: Vec<Vec<f64>> = {
            let columns = readable(py, columns)?;
            slices(&columns)?.into_iter().map(|column| column[..rows].to_vec()).collect()
        };
        let cancel = CancelToken::default();
        let (points, unknowns) = columns.split_at(self.info.point_columns());
        let read = || {
            let session = origin.session()?;
            let mut reader = RowReader::new(&session, &self.sweeps);
            let mut found = Vec::with_capacity(rows);
            for row in 0..rows {
                cancel.check()?;
                let point: Vec<f64> = points.iter().map(|column| column[row]).collect();
                let unknowns = unknowns.iter().map(|column| column[row]);
                reader.go_to(&point, unknowns, self.info.analysis == "tran")?;
                let Some(value) = reader.quantity(&device, &quantity) else { return Ok(None) };
                found.push(value);
            }
            Ok(Some(found))
        };
        let found: SimResult<Option<Vec<f64>>> = task::run(py, &cancel, read)?;
        found.map_err(|error: SimError| refused(&error))
    }
}

/// An array that owns `values` and cannot be written, as others share it.
pub(crate) fn frozen<T: numpy::Element>(
    py: Python<'_>,
    values: Vec<T>,
) -> PyResult<Py<PyArray1<T>>> {
    let array = PyArray1::from_vec(py, values);
    array.getattr("flags")?.setattr("writeable", false)?;
    Ok(array.unbind())
}

fn readable<'py, T: numpy::Element>(
    py: Python<'py>,
    columns: &[Py<PyArray1<T>>],
) -> PyResult<Vec<PyReadonlyArray1<'py, T>>> {
    columns.iter().map(|column| Ok(column.bind(py).try_readonly()?)).collect()
}

fn slices<'a, T: numpy::Element>(columns: &'a [PyReadonlyArray1<'_, T>]) -> PyResult<Vec<&'a [T]>> {
    columns.iter().map(|column| Ok(column.as_slice()?)).collect()
}
