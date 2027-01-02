//! The class `Circuit`.

use std::io::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_session::{Dialect, LoadContext, Loaded, Session, Variation, decode};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyTuple};

use crate::errors::{refused, warn_netlist};
use crate::live::Live;
use crate::messages::{Diagnostic, netlist_error};
use crate::request::{Analyses, Statement};
use crate::results::{Analysis, Result};
use crate::run::{Options, only_point, run_points, sweep_points};
use crate::values::{self, Number, Text};
use crate::{task, values::merged};

/// The name in messages of text without a path.
const NO_PATH: &str = "<netlist>";

/// The codes of warnings that statements such as `.meas` and `.print` name an analysis that is not
/// there. Whoever asks for other analyses knows that.
const WANTS_ANALYSIS: [&str; 2] = ["W0704", "W0901"];

/// A circuit that was read from a netlist.
///
/// Circuit(text) reads the text of a netlist, and Circuit.open(path) a file. A circuit never
/// changes, so several threads can use it: with_values() and with_analyses() return new ones.
///
/// params gives values to .param statements, and dialect is ngspice, hspice, pspice or ltspice.
/// path is the name of the text in messages, and included files are looked for in its folder.
#[pyclass(frozen, module = "ohmic")]
pub(crate) struct Circuit {
    session: Arc<Session>,
    /// Everything said about the netlist so far.
    found: Arc<Vec<Diagnostic>>,
    /// What was read that the netlist does not name.
    notes: Arc<Vec<String>>,
    path: PathBuf,
}

#[pymethods]
impl Circuit {
    #[new]
    #[pyo3(signature = (text, *, params=None, dialect=None, path=None))]
    fn new(
        py: Python<'_>,
        text: String,
        params: Option<&Bound<'_, PyAny>>,
        dialect: Option<&str>,
        path: Option<PathBuf>,
    ) -> PyResult<Self> {
        if !text.trim().contains('\n') {
            return Err(PyValueError::new_err(
                "a netlist has several lines; use Circuit.open to read a file",
            ));
        }
        let path = path.unwrap_or_else(|| NO_PATH.into());
        Self::load(py, Text { path, text }, params, dialect)
    }

    /// Read the netlist in a file.
    #[staticmethod]
    #[pyo3(signature = (path, *, params=None, dialect=None))]
    fn open(
        py: Python<'_>,
        path: PathBuf,
        params: Option<&Bound<'_, PyAny>>,
        dialect: Option<&str>,
    ) -> PyResult<Self> {
        let bytes = task::run(py, &CancelToken::default(), || std::fs::read(&path))?;
        let text = decode(bytes.map_err(|error| unreadable(&path, &error))?);
        Self::load(py, Text { path, text }, params, dialect)
    }

    /// The first line of the netlist.
    #[getter]
    fn title(&self) -> &str {
        &self.session.deck().circuit.title
    }

    /// The program whose language the netlist is read in.
    #[getter]
    fn dialect(&self) -> &'static str {
        self.session.deck().dialect.name()
    }

    /// The names of the analyses that the netlist asks for, such as 'tran'.
    #[getter]
    fn analyses<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.session.analysis_names())
    }

    /// The values of all .param statements. 'temper' is the temperature in degrees Celsius.
    #[getter]
    fn parameters<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let mut values: Vec<_> = self.session.deck().parameters.iter().collect();
        values.sort_by_key(|(name, _)| *name);
        let parameters = PyDict::new(py);
        values.into_iter().try_for_each(|(name, value)| parameters.set_item(name, value))?;
        Ok(parameters)
    }

    /// The warnings about the netlist.
    #[getter]
    fn diagnostics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.found.iter().cloned())
    }

    /// The Verilog-A sources that were read in place of the compiled models of pre_osdi.
    #[getter]
    fn notes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.notes.iter())
    }

    /// Return this circuit with other values.
    ///
    /// A name such as 'r' is a .param, and everything computed from it follows. 'r2[r]' or
    /// 'x1.m1[w]' is a value of one device, which is faster, as the netlist is not compiled again.
    #[pyo3(signature = (values=None, /, **named))]
    fn with_values(
        &self,
        py: Python<'_>,
        values: Option<&Bound<'_, PyAny>>,
        named: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        self.changed(py, &merged(values, named, py)?, None)
    }

    /// Return this circuit with other analyses.
    ///
    /// analyses is text such as '.tran 1u 1m', with one statement on each line, or a list of texts.
    fn with_analyses(&self, py: Python<'_>, analyses: &Bound<'_, PyAny>) -> PyResult<Self> {
        match Analyses::new(Some(analyses))? {
            Analyses::Written(statements) => self.written(py, &statements),
            Analyses::Named(names) if names.iter().all(|name| name == "op") => {
                self.written(py, &[".op".to_owned()])
            }
            Analyses::Named(names) => Err(PyValueError::new_err(format!(
                "`{}` needs its arguments here, as in `tran 1u 1m`",
                names.join("`, `")
            ))),
        }
    }

    /// Run analyses and return their results.
    ///
    /// Without analyses, all of the netlist run. A name such as 'tran' chooses those of the netlist
    /// with this name, and text such as '.tran 1u 1m' takes their place, one on each line.
    /// 'op' works for every netlist. For a netlist with .step, use sweep().
    ///
    /// signals names the signals to keep; without it, all are kept. progress is called with the
    /// part that is done, from 0 to 1, a few times each second. An exception from it stops the
    /// run. If an analysis fails there is a SimulationError, or with check=False the result has
    /// its message in error.
    #[pyo3(signature = (analyses=None, *, signals=None, progress=None, check=true))]
    fn run(
        &self,
        py: Python<'_>,
        analyses: Option<&Bound<'_, PyAny>>,
        signals: Option<&Bound<'_, PyAny>>,
        progress: Option<Py<PyAny>>,
        check: bool,
    ) -> PyResult<Py<Result>> {
        let options = Options::new(signals, progress, check, 0)?;
        self.run_once(py, Analyses::new(analyses)?, &options)
    }

    /// Run analyses for many values, on several cores, and return a list of results.
    ///
    /// values is a mapping such as {'r': [1e3, 2e3], 'c': [1e-9, 2e-9]}, for all combinations with
    /// the first name varying fastest, or a list of mappings such as [{'r': 1e3, 'c': 1e-9}],
    /// one for each result. Names are those of with_values(). The .step statements of the netlist
    /// multiply the points, except for a parameter in values. Without values they are the sweep.
    ///
    /// jobs is the number of threads, and 0 means one for each core. The rest is as for run().
    #[pyo3(signature = (values=None, analyses=None, *, signals=None, jobs=0, progress=None, check=true))]
    #[expect(clippy::too_many_arguments, reason = "most of them have names in Python")]
    fn sweep(
        &self,
        py: Python<'_>,
        values: Option<&Bound<'_, PyAny>>,
        analyses: Option<&Bound<'_, PyAny>>,
        signals: Option<&Bound<'_, PyAny>>,
        jobs: usize,
        progress: Option<Py<PyAny>>,
        check: bool,
    ) -> PyResult<Vec<Py<Result>>> {
        let options = Options::new(signals, progress, check, jobs)?;
        let (session, names) = self.chosen(py, Analyses::new(analyses)?)?;
        let points = sweep_points(&session, values)?;
        run_points(py, &session, &self.found, points, &names, &options)
    }

    /// Compute the operating point.
    fn op(&self, py: Python<'_>) -> PyResult<Py<Analysis>> {
        self.single(py, Analyses::Named(vec!["op".to_owned()]))
    }

    /// Sweep the voltage or current of a source, or a resistor.
    fn dc(
        &self,
        py: Python<'_>,
        source: &str,
        start: Number,
        stop: Number,
        step: Number,
    ) -> PyResult<Py<Analysis>> {
        let statement = Statement::new("dc").name(source)?;
        self.single(py, statement.number(&start).number(&stop).number(&step).finish())
    }

    /// Compute the response to small signals over frequency.
    ///
    /// spacing is 'dec' or 'oct' with the points of each decade or octave, or 'lin' with all points.
    fn ac(
        &self,
        py: Python<'_>,
        spacing: &str,
        points: usize,
        start: Number,
        stop: Number,
    ) -> PyResult<Py<Analysis>> {
        let statement = Statement::new("ac").frequencies(spacing, points, &start, &stop)?;
        self.single(py, statement.finish())
    }

    /// Compute waveforms over time.
    ///
    /// The arguments have the order of .tran. step is the interval of interest: the simulator chooses
    /// its own steps, at most max_step. With uic=True it starts from the given initial conditions
    /// in place of the operating point. The dialect of HSPICE has neither start nor max_step.
    #[pyo3(signature = (step, stop, start=None, max_step=None, *, uic=false))]
    fn tran(
        &self,
        py: Python<'_>,
        step: Number,
        stop: Number,
        start: Option<Number>,
        max_step: Option<Number>,
        uic: bool,
    ) -> PyResult<Py<Analysis>> {
        let statement = self.transient([Some(step), Some(stop), start, max_step], uic)?;
        self.single(py, statement)
    }

    /// Begin a transient analysis that runs beside your program, in slices.
    ///
    /// It waits at time zero, at the operating point or with uic=True the given initial conditions.
    /// The arguments are those of tran(). Without max_step the longest step is step or a fiftieth of
    /// stop, whichever is less. If nobody knows the end, choose a stop that surely suffices, such as an hour.
    #[pyo3(signature = (step, stop, max_step=None, *, uic=false))]
    fn live(
        &self,
        py: Python<'_>,
        step: Number,
        stop: Number,
        max_step: Option<Number>,
        uic: bool,
    ) -> PyResult<Live> {
        let statement = self.transient([Some(step), Some(stop), None, max_step], uic)?;
        let (session, names) = self.chosen(py, statement)?;
        only_point(&session, &names)?;
        Live::begin(py, Session::clone(&session))
    }

    /// Compute the noise of an output such as 'v(out)' over frequency.
    ///
    /// source is the input that inoise_spectrum refers to. The rest is as for ac().
    #[expect(clippy::too_many_arguments, reason = "the statement in SPICE has as many")]
    fn noise(
        &self,
        py: Python<'_>,
        output: &str,
        source: &str,
        spacing: &str,
        points: usize,
        start: Number,
        stop: Number,
    ) -> PyResult<Py<Analysis>> {
        let statement = Statement::new("noise").name(output)?.name(source)?;
        self.single(py, statement.frequencies(spacing, points, &start, &stop)?.finish())
    }

    fn __repr__(&self) -> String {
        format!("<Circuit {:?} from {}>", self.title(), self.path.display())
    }
}

impl Circuit {
    fn load(
        py: Python<'_>,
        Text { path, text }: Text,
        params: Option<&Bound<'_, PyAny>>,
        dialect: Option<&str>,
    ) -> PyResult<Self> {
        let given = values::parameters(params)?;
        let dialect = dialect.map(dialect_of).transpose()?;
        let cancel = CancelToken::default();
        let context = LoadContext {
            dialect,
            cancel: cancel.clone(),
            shows_statistics: false,
            variable: values::of_environment,
            ..LoadContext::default()
        };
        let name = path.clone();
        let (session, loaded) =
            task::run(py, &cancel, || Session::parse_in(name, text, &given, context))?;
        Self::accept(py, session, loaded, &[], &[], path)
    }

    /// The circuit, unless there are errors. Warnings are shown, but not those that are `known`
    /// or have one of the codes in `quiet`.
    fn accept(
        py: Python<'_>,
        session: Option<Session>,
        loaded: Loaded,
        known: &[Diagnostic],
        quiet: &[&str],
        path: PathBuf,
    ) -> PyResult<Self> {
        let mut found = loaded.diagnostics;
        found.extend(session.iter().flat_map(Session::check_measures));
        let found = Diagnostic::all(&found, &loaded.sources);
        let session = match session {
            Some(session) if !found.iter().any(Diagnostic::is_error) => session,
            _ => return Err(netlist_error(found)),
        };
        let new = found.iter().filter(|found| !known.contains(found) && !found.has_code(quiet));
        new.into_iter().try_for_each(|found| found.warn(py))?;
        let notes = Arc::new(loaded.notes);
        Ok(Self { session: Arc::new(session), found: Arc::new(found), notes, path })
    }

    /// This circuit with other values and analyses.
    fn changed(
        &self,
        py: Python<'_>,
        values: &Variation,
        statements: Option<&[String]>,
    ) -> PyResult<Self> {
        // `op` is an analysis of every netlist, so this looks at the names of parameters alone.
        let checked = self.session.check_request(std::slice::from_ref(values), &["op".to_owned()]);
        checked.map_err(|error| refused(&error))?;
        let cancel = CancelToken::default();
        let session = &self.session;
        let alter = |mut session: Session| {
            values.devices.iter().try_for_each(|setting| session.alter(setting))?;
            Ok(session)
        };
        if values.parameters.is_empty() && statements.is_none() {
            let session = task::run(py, &cancel, || alter(Session::clone(session)))?;
            let session = Arc::new(session.map_err(|error| refused(&error))?);
            let (found, notes) = (Arc::clone(&self.found), Arc::clone(&self.notes));
            return Ok(Self { session, found, notes, path: self.path.clone() });
        }
        let (session, loaded) = task::run(py, &cancel, || {
            let (session, loaded) = session.reload(&values.parameters, statements, &cancel);
            (session.and_then(alter), loaded)
        })?;
        let has_error =
            |found: &ohmic_base::Diagnostic| found.severity == ohmic_base::Severity::Error;
        let session = match session {
            Err(error) if !loaded.diagnostics.iter().any(has_error) => return Err(refused(&error)),
            session => session.ok(),
        };
        let quiet = if statements.is_some() { &WANTS_ANALYSIS[..] } else { &[] };
        Self::accept(py, session, loaded, &self.found, quiet, self.path.clone())
    }

    /// The statement `.tran` with its step, stop, start and longest step.
    fn transient(&self, numbers: [Option<Number>; 4], uic: bool) -> PyResult<Analyses> {
        let [step, stop, start, max_step] = numbers;
        let mut statement = Statement::new("tran");
        for number in step.iter().chain(&stop) {
            statement = statement.number(number);
        }
        if start.is_some() || max_step.is_some() {
            if self.session.deck().dialect == Dialect::Hspice {
                return Err(PyValueError::new_err(
                    "`.tran` has no start and no max_step in the dialect of HSPICE",
                ));
            }
            statement = statement.number(&start.unwrap_or(Number(0.0)));
        }
        if let Some(max_step) = &max_step {
            statement = statement.number(max_step);
        }
        if uic {
            statement = statement.name("uic")?;
        }
        Ok(statement.finish())
    }

    /// This circuit with these analyses in place of those of the netlist.
    fn written(&self, py: Python<'_>, statements: &[String]) -> PyResult<Self> {
        if !self.session.deck().alterations.is_empty() {
            warn_netlist(
                py,
                "the `.alter` blocks have no effect on analyses that are not in the netlist",
            )?;
        }
        self.changed(py, &Variation::default(), Some(statements))
    }

    /// What to run: a session and the names of its analyses, where none means all.
    fn chosen(&self, py: Python<'_>, analyses: Analyses) -> PyResult<(Arc<Session>, Vec<String>)> {
        match analyses {
            Analyses::Named(names) => Ok((Arc::clone(&self.session), names)),
            Analyses::Written(statements) => {
                Ok((self.written(py, &statements)?.session, Vec::new()))
            }
        }
    }

    fn run_once(
        &self,
        py: Python<'_>,
        analyses: Analyses,
        options: &Options,
    ) -> PyResult<Py<Result>> {
        let (session, names) = self.chosen(py, analyses)?;
        let points = vec![only_point(&session, &names)?];
        let mut results = run_points(py, &session, &self.found, points, &names, options)?;
        results.pop().ok_or_else(|| PyValueError::new_err("nothing ran"))
    }

    fn single(&self, py: Python<'_>, analyses: Analyses) -> PyResult<Py<Analysis>> {
        self.run_once(py, analyses, &Options::default())?.get().first(py)
    }
}

pub(crate) fn dialect_of(name: &str) -> PyResult<Dialect> {
    // The messages of this trait are texts.
    name.parse().map_err(PyValueError::new_err::<String>)
}

pub(crate) fn unreadable(path: &Path, error: &Error) -> PyErr {
    Error::new(error.kind(), format!("cannot read `{}`: {error}", path.display())).into()
}
