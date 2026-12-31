//! Signals of a table by name, as arrays that stay where they are.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ohmic_base::{CancelToken, SimResult};
use ohmic_results::{Part, Signal, Table};
use ohmic_session::{RowReader, Session, Variation};

use crate::failure::{Failure, Outcome};
use crate::request::quantity;
use crate::results::TablePart;
use crate::work;

/// How many names a message lists.
const MOST_NAMED: usize = 12;

/// Numbers that belong to results. For complex ones, `rows` counts the pairs.
pub(crate) struct Numbers {
    pub(crate) first: *const f64,
    pub(crate) rows: usize,
}

impl Numbers {
    pub(crate) fn new(values: &[f64], rows: usize) -> Self {
        // An empty array has no first element, and an address that means nothing would mislead.
        let first = if values.is_empty() { std::ptr::null() } else { values.as_ptr() };
        Self { first, rows }
    }
}

/// The point, the analysis and the table.
type Place = (usize, usize, usize);

/// What numbers were asked for. One name can stand for complex numbers, or for none that are real.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Form {
    Scale,
    Real,
    Complex,
}

/// A place, and the name of the signal there in lower case.
type Key = (Place, Form, String);

/// Signals that are not columns of a table. They are computed once and stay.
#[derive(Default)]
pub(crate) struct Computed(Mutex<HashMap<Key, Arc<[f64]>>>);

impl Computed {
    fn find(&self, key: &Key, rows: usize) -> Option<Numbers> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.get(key).map(|values| Numbers::new(values, rows))
    }

    /// Keeps values. If another thread was faster, its values are the ones that stay.
    fn keep(&self, key: Key, values: Vec<f64>, rows: usize) -> Numbers {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Numbers::new(known.entry(key).or_insert_with(|| values.into()), rows)
    }
}

/// The circuit that results come from.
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

/// The real parts of a complex column.
fn real_parts(pairs: &[f64]) -> Vec<f64> {
    pairs.iter().step_by(2).copied().collect()
}

/// Whether a column of a complex table has real numbers, because a run kept a part of a signal, such as
/// `vdb(out)` or `mag(v(out))`.
fn is_part(column: &str) -> bool {
    let Some((function, _)) = column.split_once('(') else { return false };
    let function = function.trim().to_lowercase();
    let suffix = function.strip_prefix(['v', 'i']);
    matches!(&*function, "mag" | "db" | "ph" | "re" | "real" | "imag")
        || suffix.is_some_and(|suffix| matches!(suffix, "m" | "db" | "p" | "r" | "i"))
}

/// What a name stands for in a table.
enum Found {
    Signal(Signal),
    /// Such as `@m1[gm]`.
    Device(Arc<[f64]>),
}

impl TablePart {
    fn key(&self, form: Form, name: &str) -> Key {
        let place = (self.owner.point, self.owner.analysis, self.table);
        (place, form, name.trim().to_lowercase())
    }

    /// The time, frequency or swept value: always real numbers.
    pub(crate) fn scale(&self) -> Outcome<Numbers> {
        let table = self.get();
        let rows = table.rows();
        match table.columns.first() {
            Some(first) if table.info.has_scale() => {
                if table.info.complex {
                    Ok(self.computed(Form::Scale, "", rows, || real_parts(first)))
                } else {
                    Ok(Numbers::new(first, rows))
                }
            }
            _ => Err(Failure::not_found(format!(
                "the {} results are single values and have no scale",
                table.info.analysis
            ))),
        }
    }

    /// The values of a signal with real numbers.
    pub(crate) fn real(&self, name: &str) -> Outcome<Numbers> {
        let table = self.get();
        let rows = table.rows();
        if let Some(known) = self.owner.results.computed.find(&self.key(Form::Real, name), rows) {
            return Ok(known);
        }
        let signal = match self.find(name)? {
            Found::Signal(signal) => signal,
            Found::Device(values) => {
                return Ok(self.computed(Form::Real, name, rows, || values.to_vec()));
            }
        };
        if table.info.complex && signal.part == Part::Native {
            // Frequencies have no imaginary part.
            if signal.as_column() == Some(0) && table.info.has_scale() {
                return self.scale();
            }
            if let Some(column) = signal.as_column().filter(|_| is_part(&signal.variable.name)) {
                let values = &table.columns[column];
                return Ok(self.computed(Form::Real, name, rows, || real_parts(values)));
            }
            return Err(Failure::argument(format!(
                "`{name}` is complex: use ohmic_table_complex, or a part such as vm(), vdb() or vp()"
            )));
        }
        match signal.as_column() {
            Some(column) => Ok(Numbers::new(&table.columns[column], rows)),
            None => Ok(self.computed(Form::Real, name, rows, || signal.values(table))),
        }
    }

    /// The values of a signal with complex numbers: the real and the imaginary part in turn.
    pub(crate) fn complex(&self, name: &str) -> Outcome<Numbers> {
        let table = self.get();
        let rows = table.rows();
        let is_real = || Failure::argument(format!("`{name}` is real: use ohmic_table_real"));
        let Found::Signal(signal) = self.find(name)? else { return Err(is_real()) };
        let is_kept_part = signal.as_column().is_some() && is_part(&signal.variable.name);
        if !table.info.complex || signal.part != Part::Native || is_kept_part {
            return Err(is_real());
        }
        Ok(match signal.as_column() {
            Some(column) => Numbers::new(&table.columns[column], rows),
            None => self.computed(Form::Complex, name, rows, || {
                (0..rows).flat_map(|row| signal.in_table(table, row)).collect()
            }),
        })
    }

    /// The unit of a signal, which is empty if it has none.
    pub(crate) fn unit(&self, name: &str) -> Outcome<&'static str> {
        Ok(match self.find(name)? {
            Found::Signal(signal) => signal.variable.quantity.unit(),
            Found::Device(_) => "",
        })
    }

    fn computed(
        &self,
        form: Form,
        name: &str,
        rows: usize,
        make: impl FnOnce() -> Vec<f64>,
    ) -> Numbers {
        let (known, key) = (&self.owner.results.computed, self.key(form, name));
        known.find(&key, rows).unwrap_or_else(|| known.keep(key, make(), rows))
    }

    fn find(&self, name: &str) -> Outcome<Found> {
        let table = self.get();
        let message = match Signal::resolve(&table.info, name) {
            Ok(signal) => return Ok(Found::Signal(signal)),
            Err(message) => message,
        };
        if let Some(values) = self.device_values(name)? {
            return Ok(Found::Device(values.into()));
        }
        let names: Vec<_> = table.info.variables.iter().map(|one| one.name.as_str()).collect();
        let shown = names[..names.len().min(MOST_NAMED)].join(", ");
        let more = if names.len() > MOST_NAMED { ", ..." } else { "" };
        Err(Failure::not_found(format!("{message}; it has {shown}{more}")))
    }

    /// The values of `@m1[gm]` in every row, or nothing if there are none.
    fn device_values(&self, name: &str) -> Outcome<Option<Vec<f64>>> {
        let name = name.trim().to_lowercase();
        let table = self.get();
        let has_devices = matches!(table.info.analysis, "op" | "dc" | "tran");
        let origin = &self.owner.results.points[self.owner.point].origin;
        let wanted = quantity(&name).filter(|_| name.starts_with('@') && has_devices);
        let (Some(origin), Some((device, quantity))) = (origin, wanted) else { return Ok(None) };
        let read = || Ok(self.read_device(table, origin, (&device, &quantity))?);
        work::run(&CancelToken::default(), || false, read)
    }

    fn read_device(
        &self,
        table: &Table,
        origin: &Origin,
        (device, quantity): (&str, &str),
    ) -> SimResult<Option<Vec<f64>>> {
        let session = origin.session()?;
        let mut reader = RowReader::new(&session, &self.owner.get().sweeps);
        let (points, unknowns) = table.columns.split_at(table.info.point_columns());
        let mut found = Vec::with_capacity(table.rows());
        for row in 0..table.rows() {
            let point: Vec<f64> = points.iter().map(|column| column[row]).collect();
            let unknowns = unknowns.iter().map(|column| column[row]);
            reader.go_to(&point, unknowns, table.info.analysis == "tran")?;
            let Some(value) = reader.quantity(device, quantity) else { return Ok(None) };
            found.push(value);
        }
        Ok((!found.is_empty()).then_some(found))
    }
}
