//! Keeps only those columns in memory that something asks for.

use ohmic_base::SimResult;
use ohmic_circuit::{Deck, Save};
use ohmic_results::{MemorySink, ResultSink, Signal, Table, TableInfo};

/// Collects the tables of an analysis. Given the netlist, it leaves out the columns that neither
/// `.save` nor `.meas` nor `.four` name.
pub(crate) struct KeepSink {
    memory: MemorySink,
    names: Option<Names>,
    /// The columns to keep of the present table, or nothing for all of them.
    kept: Option<Vec<usize>>,
    /// The values in each cell of the present table.
    width: usize,
    row: Vec<f64>,
}

impl KeepSink {
    pub(crate) fn new(names: Option<Names>) -> Self {
        Self { memory: MemorySink::default(), names, kept: None, width: 1, row: Vec::new() }
    }

    /// The present table with its rows so far.
    pub(crate) fn latest(&mut self) -> Option<&Table> {
        self.memory.latest()
    }

    pub(crate) fn into_tables(self) -> Vec<Table> {
        self.memory.into_tables()
    }
}

impl ResultSink for KeepSink {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.kept = self.names.as_ref().and_then(|names| names.wanted(info));
        self.width = info.values_per_cell();
        let Some(kept) = &self.kept else { return self.memory.begin(info) };
        let variables = kept.iter().map(|&column| info.variables[column].clone()).collect();
        self.memory.begin(&TableInfo { variables, ..info.clone() })
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let Some(kept) = &self.kept else { return self.memory.row(row) };
        if kept.is_empty() {
            return Ok(());
        }
        self.row.clear();
        for column in kept {
            self.row.extend(row.iter().skip(column * self.width).take(self.width));
        }
        self.memory.row(&self.row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.memory.terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        let place = match &self.kept {
            Some(kept) => kept.binary_search(&column).ok(),
            None => Some(column),
        };
        place.map_or(Ok(()), |column| self.memory.opening(at, column, is_open))
    }

    fn end(&mut self) -> SimResult<()> {
        self.memory.end()
    }
}

/// What a netlist says about its results.
pub(crate) struct Names {
    saves: Vec<Save>,
    /// The other statements that name signals.
    texts: Vec<String>,
    /// Whether everything stays unless `.save` names something.
    needs_saves: bool,
}

impl Names {
    pub(crate) fn of(deck: &Deck) -> Self {
        Self { saves: deck.saves.clone(), needs_saves: true, ..Self::of_evaluations(deck) }
    }

    /// Only what `.meas` and `.four` name.
    pub(crate) fn of_evaluations(deck: &Deck) -> Self {
        let mut names = Self::of_measures(deck);
        let harmonics = deck.fourier.iter().flat_map(|four| &four.signals);
        names.texts.extend(harmonics.map(|text| plain(text)));
        names
    }

    /// Only what `.meas` names.
    pub(crate) fn of_measures(deck: &Deck) -> Self {
        let texts: Vec<String> = deck.measures.iter().map(|(text, _)| plain(text)).collect();
        Self { saves: Vec::new(), texts, needs_saves: false }
    }

    /// The named columns in order, or nothing if all have to stay: without `.save`, with `all`,
    /// and when no name fits, as in [`select`](crate::select). The list is empty if nobody reads
    /// the table.
    fn wanted(&self, info: &TableInfo) -> Option<Vec<usize>> {
        if !self.needs_saves && self.texts.is_empty() {
            return Some(Vec::new());
        }
        let saves = self.saves.iter().filter(|save| save.applies_to(info.requested_as()));
        let saves: Vec<String> = saves.map(|save| plain(&save.signal)).collect();
        let is_known = |name: &String| Signal::resolve(info, name).is_ok();
        if self.needs_saves
            && (saves.iter().any(|name| name == "all") || !saves.iter().any(is_known))
        {
            return None;
        }
        let is_named = |column: &usize| {
            let name = plain(&info.variables[*column].name);
            saves.iter().chain(&self.texts).any(|text| text.contains(core(&name)))
        };
        let points = info.point_columns();
        Some((0..points).chain((points..info.variables.len()).filter(is_named)).collect())
    }
}

/// Lower case without spaces, as [`Signal::resolve`] compares names.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// The part of the name of a column that every way to write it has, such as `out` of `v(out)`:
/// `out`, `vdb(out)` and `v(out,a)` have it. So nothing is lost, and at worst a few too many stay.
fn core(name: &str) -> &str {
    let inside = name.split_once('(').and_then(|(_, rest)| rest.strip_suffix(')'));
    inside.unwrap_or(name).trim_end_matches("#branch")
}

#[cfg(test)]
mod tests {
    use ohmic_results::{Quantity, Variable};

    use super::*;

    fn kept(saves: &[&str], texts: &[&str]) -> Option<Vec<usize>> {
        let quantity = Quantity::Voltage;
        let names = ["time", "v(qq)", "v(x1.out)", "i(v1)", "v(b$dtoa)", "@m1[gm]"];
        let variables = names.map(|name| Variable { name: name.to_owned(), quantity }).to_vec();
        let info = TableInfo { analysis: "tran", title: String::new(), complex: false, variables };
        let save = |name: &&str| Save { analysis: None, signal: (*name).to_owned() };
        let saves = saves.iter().map(save).collect();
        let texts = texts.iter().map(|text| plain(text)).collect();
        Names { saves, texts, needs_saves: true }.wanted(&info)
    }

    #[test]
    fn every_way_to_write_a_name_keeps_its_column() {
        for (name, column) in [
            ("V( X1.OUT )", 2),
            ("x1.out", 2),
            ("v1#branch", 3),
            ("I(V1)", 3),
            ("v(b$dtoa)", 4),
            ("@m1[gm]", 5),
        ] {
            assert_eq!(kept(&[name], &[]), Some(vec![0, column]), "{name}");
        }
        assert_eq!(kept(&["v(x1.out,b$dtoa)"], &[]), Some(vec![0, 2, 4]));
        assert_eq!(kept(&["i(v1)"], &["when v(x1.out)=1"]), Some(vec![0, 2, 3]));
    }

    #[test]
    fn nothing_stays_that_nobody_reads() {
        let quantity = Quantity::Voltage;
        let variables =
            ["time", "v(n1)", "v(n2)"].map(|name| Variable { name: name.into(), quantity });
        let (title, variables) = (String::new(), variables.to_vec());
        let info = TableInfo { analysis: "tran", title, complex: false, variables };
        let wanted = |texts: &[&str]| {
            let texts = texts.iter().map(|text| plain(text)).collect();
            Names { saves: Vec::new(), texts, needs_saves: false }.wanted(&info)
        };
        assert_eq!(wanted(&[]), Some(vec![]));
        assert_eq!(wanted(&["tran top max v(n2)"]), Some(vec![0, 2]));
    }

    #[test]
    fn everything_stays_without_a_name_that_fits() {
        for saves in [&[][..], &["all", "i(v1)"], &["v(nope)"]] {
            assert_eq!(kept(saves, &["v(qq)"]), None, "{saves:?}");
        }
    }
}
