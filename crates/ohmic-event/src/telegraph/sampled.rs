//! Lines whose matrices come from tables over the frequency.
//!
//! For small signals such a line has exactly the values of its tables, with
//! straight lines between them. Over time it is the [closest](super::foster) line
//! whose losses are sums of relaxations, since a table alone does not say what a
//! line answers to a pulse, or whether there is a line that behaves like that.

use std::f64::consts::TAU;
use std::sync::{Arc, OnceLock};

use ohmic_base::{CancelToken, SimResult};
use ohmic_device::ModelCard;

use super::foster::{Fit, fit};
use super::growth::USUAL_CUTOFF;
use super::matrix::{Matrix, larger};
use super::modes::{Relaxations, Totals};
use super::scatter;
use crate::params::device_error;

/// Shares of a matrix below which a negative eigenvalue is rounding.
const NEGLIGIBLE: f64 = 1e-6;
/// Tables that are this share away from every line without echoes of the future
/// get a warning, and so do those whose waves differ as much.
const MISFIT: f64 = 5e-3;

/// A symmetric matrix per unit of length at some frequencies.
#[derive(Clone, Debug, PartialEq)]
pub struct LineTable {
    size: usize,
    /// In hertz, in rising order.
    frequencies: Vec<f64>,
    matrices: Vec<Matrix<f64>>,
    infinity: Option<Matrix<f64>>,
    /// Whether the last two matrices tell how the table goes on. Otherwise it
    /// keeps the last one.
    extends: bool,
}

impl LineTable {
    /// A table for `size` conductors. `cells` has the lower triangle of the matrix
    /// at each frequency, row by row, and `infinity` the one beyond the table.
    pub fn new(
        size: usize,
        frequencies: Vec<f64>,
        cells: &[f64],
        infinity: Option<&[f64]>,
        extends: bool,
    ) -> Result<Self, String> {
        let each = size * (size + 1) / 2;
        if each == 0 || frequencies.is_empty() || cells.len() != each * frequencies.len() {
            return Err(format!(
                "{} numbers do not make {} matrices with {each} each",
                cells.len(),
                frequencies.len()
            ));
        }
        if infinity.is_some_and(|cells| cells.len() != each) {
            return Err(format!("the matrix at `infinity` needs {each} numbers"));
        }
        let is_rising = frequencies.windows(2).all(|pair| pair[0] < pair[1]);
        if !is_rising || frequencies[0] < 0.0 {
            return Err("the frequencies must rise, from zero on".to_owned());
        }
        let numbers = frequencies.iter().chain(cells).chain(infinity.into_iter().flatten());
        if !numbers.copied().all(f64::is_finite) {
            return Err("every value must be a finite number".to_owned());
        }
        let matrix = |cells: &[f64]| {
            Matrix::new(size, |i, j| {
                let (row, column) = (i.max(j), i.min(j));
                cells[row * (row + 1) / 2 + column]
            })
        };
        let matrices = cells.chunks_exact(each).map(matrix).collect();
        Ok(Self { size, frequencies, matrices, infinity: infinity.map(matrix), extends })
    }

    /// The same matrix at every frequency.
    fn constant(matrix: Matrix<f64>) -> Self {
        let size = matrix.size();
        Self {
            size,
            frequencies: vec![0.0],
            matrices: vec![matrix],
            infinity: None,
            extends: false,
        }
    }

    pub(super) const fn infinity(&self) -> Option<&Matrix<f64>> {
        self.infinity.as_ref()
    }

    pub(super) fn frequencies(&self) -> &[f64] {
        &self.frequencies
    }

    /// The matrix at a frequency.
    pub(super) fn at(&self, frequency: f64) -> Matrix<f64> {
        let next = self.frequencies.partition_point(|&known| known < frequency);
        let last = self.frequencies.len() - 1;
        if next == 0 || self.frequencies.get(next) == Some(&frequency) {
            return self.matrices[next].clone();
        }
        let pair = match (next > last, &self.infinity) {
            (false, _) => next,
            (true, Some(infinity)) => return infinity.clone(),
            (true, None) if self.extends && last > 0 => last,
            (true, None) => return self.matrices[last].clone(),
        };
        let [from, to] = [self.frequencies[pair - 1], self.frequencies[pair]];
        let share = (frequency - from) / (to - from);
        self.matrices[pair - 1].scaled(1.0 - share).plus(share, &self.matrices[pair])
    }

    /// The first frequency at which the matrix has a negative eigenvalue. Between
    /// two matrices without one there is none.
    fn negative(&self) -> Option<f64> {
        let known = self.frequencies.iter().copied().zip(&self.matrices);
        let mut all = known.chain(self.infinity.iter().map(|matrix| (f64::INFINITY, matrix)));
        let found = all.find(|(_, matrix)| !matrix.is_loss(NEGLIGIBLE)).map(|(place, _)| place);
        let rest =
            self.matrices.len().checked_sub(2).filter(|_| self.extends && self.infinity.is_none());
        found.or_else(|| {
            let slope = self.matrices[rest? + 1].plus(-1.0, &self.matrices[rest?]);
            (!slope.is_loss(NEGLIGIBLE)).then_some(f64::INFINITY)
        })
    }
}

/// The matrices of a line per unit of length. Lines that share them also share the
/// search for the closest causal line.
#[derive(Debug)]
pub struct LineTables {
    pub(super) card: Arc<ModelCard>,
    /// Resistance, inductance, conductance and capacitance.
    tables: Arc<[LineTable; 4]>,
    fits: OnceLock<[Fit; 2]>,
}

impl LineTables {
    /// The tables that the model `card` names, in ohms, henries, siemens and farads.
    /// Without a table there is no resistance or no conductance.
    pub fn new(
        card: Arc<ModelCard>,
        [resistance, conductance]: [Option<LineTable>; 2],
        [inductance, capacitance]: [LineTable; 2],
    ) -> Result<Self, String> {
        let nothing = LineTable::constant(Matrix::new(inductance.size, |_, _| 0.0));
        let [resistance, conductance] =
            [resistance, conductance].map(|table| table.unwrap_or_else(|| nothing.clone()));
        let tables = [resistance, inductance, conductance, capacitance];
        if tables.iter().any(|table| table.size != nothing.size) {
            return Err("its tables are for different numbers of conductors".to_owned());
        }
        Ok(Self { card, tables: Arc::new(tables), fits: OnceLock::new() })
    }

    /// The impedance and the admittance over time. The error says which table is
    /// impossible.
    fn fits(&self, name: &str, cancel: &CancelToken) -> SimResult<&[Fit; 2]> {
        if let Some(fits) = self.fits.get() {
            return Ok(fits);
        }
        let [resistance, inductance, conductance, capacitance] = &*self.tables;
        let find = |loss, storage, what| {
            fit(loss, storage, cancel)?.ok_or_else(|| {
                let message = format!(
                    "the {what} at the last frequency of its table must be positive definite"
                );
                device_error(name, message)
            })
        };
        let series = find(resistance, inductance, "inductance")?;
        let shunt = find(conductance, capacitance, "capacitance")?;
        Ok(self.fits.get_or_init(|| [series, shunt]))
    }
}

/// The tables, with the length of a line.
#[derive(Clone, Debug)]
pub(super) struct Sampled {
    /// Resistance, inductance, conductance and capacitance.
    tables: Arc<[LineTable; 4]>,
    length: f64,
}

/// What a line from tables is over time, and notes for the user.
pub(super) struct Model {
    pub(super) sampled: Sampled,
    pub(super) totals: Totals,
    pub(super) notes: Vec<String>,
}

impl Sampled {
    /// The line at `factor` times its length.
    pub(super) fn stretch(&mut self, factor: f64) {
        self.length *= factor;
    }

    /// The line at one frequency.
    pub(super) fn totals(&self, frequency: f64) -> Totals {
        let [resistance, inductance, conductance, capacitance] =
            self.tables.each_ref().map(|table| table.at(frequency).scaled(self.length));
        let nothing = resistance.scaled(0.0);
        Totals {
            resistance,
            inductance,
            conductance,
            capacitance,
            skin: nothing.clone(),
            leak: nothing,
            cutoff: USUAL_CUTOFF,
            relaxations: Relaxations::default(),
        }
    }

    /// The largest frequency of any table.
    fn end(&self) -> f64 {
        self.tables.iter().filter_map(|table| table.frequencies.last()).copied().fold(0.0, f64::max)
    }

    fn notes_of_tables(&self) -> Vec<String> {
        const NAMES: [&str; 4] = ["resistance", "inductance", "conductance", "capacitance"];
        let mut notes = Vec::new();
        for (table, name) in self.tables.iter().zip(NAMES) {
            if let Some(place) = table.negative() {
                notes.push(format!(
                    "the {name} is not that of a passive line {}: its matrix has a negative \
                     eigenvalue. `.ac` and `.noise` use it all the same, and `.tran` takes the \
                     closest passive line",
                    describe(place)
                ));
            }
            if table.frequencies[0] > 0.0 {
                notes.push(format!(
                    "the table of the {name} begins at {} Hz. Its first value counts from zero on, \
                     also for `.op`",
                    table.frequencies[0]
                ));
            }
        }
        notes
    }

    /// The largest difference of the waves on this line and on that of `fitted`, as
    /// [`scatter::errors`] measures it, up to the end of the tables.
    fn difference(&self, fitted: &Totals, cancel: &CancelToken) -> SimResult<(f64, f64)> {
        let end = TAU * self.end();
        let mut worst = (0.0, 0.0);
        for omega in scatter::frequencies(fitted).into_iter().filter(|&omega| omega <= end) {
            cancel.check()?;
            let error = scatter::difference(&self.totals(omega / TAU), fitted, omega);
            if larger(error, worst.0) != worst.0 {
                worst = (error, omega / TAU);
            }
        }
        Ok(worst)
    }
}

fn describe(frequency: f64) -> String {
    if frequency.is_finite() {
        format!("at {frequency:.4e} Hz")
    } else {
        "beyond its last frequency".to_owned()
    }
}

/// Builds the line of `tables`.
pub(super) fn model(
    name: &str,
    tables: &LineTables,
    length: f64,
    cancel: &CancelToken,
) -> SimResult<Model> {
    if !(length > 0.0 && length.is_finite()) {
        let message = format!("`l` is {length}, but it must be greater than zero");
        return Err(device_error(name, message));
    }
    let sampled = Sampled { tables: Arc::clone(&tables.tables), length };
    let mut notes = sampled.notes_of_tables();
    let fits = tables.fits(name, cancel)?;
    let [series, shunt] = fits;
    let [resistance, _, conductance, _] = &*sampled.tables;
    let nothing = resistance.at(0.0).scaled(0.0);
    let totals = Totals {
        resistance: resistance.at(0.0),
        inductance: series.storage.clone(),
        conductance: conductance.at(0.0),
        capacitance: shunt.storage.clone(),
        skin: nothing.clone(),
        leak: nothing,
        cutoff: USUAL_CUTOFF,
        relaxations: [series.relaxations.clone(), shunt.relaxations.clone()],
    };
    let totals = totals.scaled(length);
    notes.extend(note_of_fit(fits, sampled.difference(&totals, cancel)?));
    Ok(Model { sampled, totals, notes })
}

/// Tells how far the line over time is from its tables, if that can be seen.
fn note_of_fit(fits: &[Fit; 2], (waves, place): (f64, f64)) -> Option<String> {
    let parts = ["impedance of `r` and `l`", "admittance of `g` and `c`"];
    let causes =
        fits.iter().zip(parts).filter(|(fit, _)| fit.misfit.0 > MISFIT).map(|(fit, what)| {
            let (error, place) = fit.misfit;
            format!("the {what} differs by {:.1} % {}", 100.0 * error, describe(place))
        });
    let causes: Vec<_> = causes.collect();
    let of_waves =
        format!("waves differ by up to {:.2} % of a step {}", 100.0 * waves, describe(place));
    if !causes.is_empty() {
        return Some(format!(
            "no causal line has these tables. `.ac`, `.noise`, `.sp` and `.hb` use them as they \
             are, and `.tran` takes the closest causal line: {}; {of_waves}",
            causes.join(", ")
        ));
    }
    (waves.is_nan() || waves > MISFIT).then(|| {
        format!(
            "`.tran` takes the closest causal line in place of the tables: {of_waves}. More \
             frequencies in the tables help"
        )
    })
}
