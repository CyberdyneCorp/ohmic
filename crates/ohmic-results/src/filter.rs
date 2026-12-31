//! Keeping only the columns a save list asks for.

use ohmic_base::{SimError, SimResult};

use crate::{ResultSink, Signal, TableInfo};

/// What a [`FilterSink`] does with a name that a table does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Missing {
    /// Fail before the analysis starts.
    Fail,
    /// Leave the column out and list the name in [`FilterSink::missing`]. One
    /// save list often serves several analyses with different columns. An
    /// analysis with none of the names still fails.
    Record,
}

/// Passes on only the signals in a save list, after the scale and the values of
/// outer sweeps.
///
/// The names follow [`Signal::resolve`], and `all` stands for every column.
/// Parts such as `vdb(out)` have a zero imaginary part in complex tables. An
/// empty list keeps everything.
pub struct FilterSink<S: ResultSink> {
    inner: S,
    saves: Vec<String>,
    policy: Missing,
    missing: Vec<String>,
    signals: Vec<Signal>,
    /// The place of each signal, if all are columns.
    columns: Option<Vec<usize>>,
    /// Whether every column stays in its place.
    keeps_all: bool,
    info: Option<TableInfo>,
    row: Vec<f64>,
}

impl<S: ResultSink> FilterSink<S> {
    /// Creates a filter in front of `inner`.
    pub fn new(inner: S, saves: Vec<String>, policy: Missing) -> Self {
        Self {
            inner,
            saves,
            policy,
            missing: Vec::new(),
            signals: Vec::new(),
            columns: None,
            keeps_all: false,
            info: None,
            row: Vec::new(),
        }
    }

    /// Replaces the save list, from the next table on.
    pub fn choose(&mut self, saves: Vec<String>) {
        self.saves = saves;
    }

    /// The sink behind the filter.
    pub fn into_inner(self) -> S {
        self.inner
    }

    /// Why each name that the current table lacks could not be saved.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// Resolves the save list, dropping repeats.
    fn select(&mut self, info: &TableInfo) -> SimResult<()> {
        self.signals.clear();
        self.missing.clear();
        let all = || (0..info.variables.len()).filter_map(|index| Signal::column(info, index));
        self.signals.extend(all().take(info.point_columns()));
        let scales = self.signals.len();
        for name in &self.saves {
            let found: Vec<Signal> = if name.trim().eq_ignore_ascii_case("all") {
                all().collect()
            } else {
                match Signal::resolve(info, name) {
                    Ok(signal) => vec![signal],
                    Err(message) if self.policy == Missing::Record => {
                        self.missing.push(message);
                        continue;
                    }
                    Err(message) => return Err(SimError::Request(message)),
                }
            };
            for signal in found {
                if !self.signals.contains(&signal) {
                    self.signals.push(signal);
                }
            }
        }
        if self.saves.is_empty() {
            self.signals = all().collect();
        } else if self.signals.len() == scales && !self.missing.is_empty() {
            let message = format!("nothing to save: {}", self.missing.join("; "));
            return Err(SimError::Request(message));
        }
        Ok(())
    }
}

/// The signals that a [`FilterSink`] with this list keeps of a table, the scale first. A name that
/// the table lacks is an error.
pub fn kept_signals(info: &TableInfo, saves: Vec<String>) -> SimResult<Vec<Signal>> {
    let mut filter = FilterSink::new(crate::MemorySink::default(), saves, Missing::Fail);
    filter.select(info)?;
    Ok(filter.signals)
}

impl<S: ResultSink> ResultSink for FilterSink<S> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.select(info)?;
        self.columns = self.signals.iter().map(Signal::as_column).collect();
        let everything = 0..info.variables.len();
        self.keeps_all =
            self.columns.as_ref().is_some_and(|own| own.iter().copied().eq(everything));
        self.info = Some(info.clone());
        let variables = self.signals.iter().map(|signal| signal.variable.clone()).collect();
        self.inner.begin(&TableInfo { variables, ..info.clone() })
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let Some(info) = &self.info else {
            return Err(SimError::Request("a row arrived before its table".into()));
        };
        info.check_row(row)?;
        if self.keeps_all {
            return self.inner.row(row);
        }
        self.row.clear();
        match &self.columns {
            // The usual case, without the differences and parts that a signal can be.
            Some(columns) if !info.complex => {
                self.row.extend(columns.iter().map(|&column| row[column]));
            }
            _ => {
                for signal in &self.signals {
                    self.row.extend_from_slice(&signal.at(row)[..info.values_per_cell()]);
                }
            }
        }
        self.inner.row(&self.row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.inner.terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        let kept = self.signals.iter().enumerate();
        for (index, _) in kept.filter(|(_, signal)| signal.as_column() == Some(column)) {
            self.inner.opening(at, index, is_open)?;
        }
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        self.info = None;
        self.inner.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemorySink, Quantity, Table, Variable};

    fn run(
        analysis: &'static str,
        complex: bool,
        row: &[f64],
        saves: &[&str],
        policy: Missing,
    ) -> SimResult<(Table, Vec<String>)> {
        let mut variables = vec![
            Variable { name: "v(a)".into(), quantity: Quantity::Voltage },
            Variable { name: "v(b)".into(), quantity: Quantity::Voltage },
        ];
        if analysis != "op" {
            variables.insert(0, Variable { name: "time".into(), quantity: Quantity::Time });
        }
        let info = TableInfo { analysis, title: "t".into(), complex, variables };
        let mut memory = MemorySink::default();
        let saves = saves.iter().map(|&name| name.into()).collect();
        let mut filter = FilterSink::new(&mut memory, saves, policy);
        filter.begin(&info)?;
        filter.row(row)?;
        filter.end()?;
        let missing = filter.missing().to_vec();
        Ok((memory.into_tables().remove(0), missing))
    }

    fn names(table: &Table) -> Vec<&str> {
        table.info.variables.iter().map(|variable| variable.name.as_str()).collect()
    }

    #[test]
    fn the_scale_stays_first_and_repeats_are_dropped() {
        let row = [0.5, 1.0, 3.0];
        let saves = ["V(B,A)", "v(b)", "B", "time"];
        let (table, _) = run("tran", false, &row, &saves, Missing::Fail).unwrap();
        assert_eq!(names(&table), ["time", "v(b,a)", "v(b)"]);
        assert_eq!(table.columns, [[0.5], [2.0], [3.0]]);
        assert!(table.complete);
    }

    #[test]
    fn all_and_an_empty_list_keep_everything() {
        for saves in [&["all"][..], &[]] {
            let (table, _) = run("tran", false, &[0.5, 1.0, 3.0], saves, Missing::Fail).unwrap();
            assert_eq!(names(&table), ["time", "v(a)", "v(b)"]);
        }
        let saves = ["v(b)", "all", "v(b,a)"];
        let (table, _) = run("op", false, &[1.0, 3.0], &saves, Missing::Fail).unwrap();
        assert_eq!(names(&table), ["v(b)", "v(a)", "v(b,a)"]);
    }

    #[test]
    fn the_values_of_outer_sweeps_stay() {
        let variable = |name: &str| Variable { name: name.into(), quantity: Quantity::Voltage };
        let variables = ["v-sweep", "sweep(v2)", "v(a)", "v(b)"].map(variable).to_vec();
        let info = TableInfo { analysis: "dc", title: String::new(), complex: false, variables };
        let mut memory = MemorySink::default();
        let mut filter = FilterSink::new(&mut memory, vec!["v(b)".into()], Missing::Fail);
        filter.begin(&info).unwrap();
        filter.row(&[1.0, 2.0, 3.0, 4.0]).unwrap();
        let tables = memory.into_tables();
        assert_eq!(names(&tables[0]), ["v-sweep", "sweep(v2)", "v(b)"]);
        assert_eq!(tables[0].columns, [[1.0], [2.0], [4.0]]);
    }

    #[test]
    fn parts_stay_complex_pairs() {
        let row = [10.0, 0.0, 3.0, 4.0, 0.0, 1.0];
        let (table, _) = run("ac", true, &row, &["vm(a)", "v(a,b)"], Missing::Fail).unwrap();
        assert_eq!(table.columns, [[10.0, 0.0], [5.0, 0.0], [3.0, 3.0]]);
    }

    #[test]
    fn missing_names_fail_or_are_recorded() {
        let row = [0.5, 1.0, 3.0];
        let error = run("tran", false, &row, &["v(a)", "v(zz)"], Missing::Fail).unwrap_err();
        assert!(error.to_string().contains("v(zz)"));
        let (table, missing) =
            run("tran", false, &row, &["v(a)", "v(zz)"], Missing::Record).unwrap();
        assert_eq!(names(&table), ["time", "v(a)"]);
        assert_eq!(missing.len(), 1);
        assert!(run("tran", false, &row, &["v(zz)"], Missing::Record).is_err());
    }
}
