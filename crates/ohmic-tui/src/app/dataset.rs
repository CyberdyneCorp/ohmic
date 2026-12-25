//! One tab with results.

use ohmic_results::Table;

use crate::wave::data::WaveData;
use crate::wave::state::WaveState;

/// A result table with its view.
#[derive(Clone, Debug)]
pub(crate) struct Dataset {
    /// The name on the tab.
    pub(crate) label: String,
    /// The samples.
    pub(crate) data: WaveData,
    /// The plot settings.
    pub(crate) wave: WaveState,
    /// Whether samples are listed instead of plotted.
    pub(crate) listed: bool,
    /// The first row of the list.
    pub(crate) top: usize,
    /// The variable selected in the signal list.
    pub(crate) selected: Option<usize>,
}

impl Dataset {
    /// A new tab. `wanted` names the signals to show first.
    pub(crate) fn new(label: String, data: WaveData, wanted: &[String]) -> Self {
        let mut wave = WaveState::new(&data, wanted);
        let selected = data.signals().find(|variable| wave.shows(*variable));
        let selected = selected.or_else(|| data.signals().next());
        wave.highlight = selected;
        Self { label, listed: data.is_point(), data, wave, top: 0, selected }
    }

    /// A tab for a finished table.
    pub(crate) fn from_table(label: String, table: Table) -> Self {
        Self::new(label, WaveData::from_table(table), &[])
    }

    /// Takes over the view of an earlier table with the same label.
    pub(crate) fn inherit(&mut self, old: &Self) {
        self.wave = old.wave.adapted(&old.data, &self.data);
        self.listed = old.listed;
        let name = old.selected.map(|variable| old.data.name(variable));
        let same = self.data.signals().find(|variable| Some(self.data.name(*variable)) == name);
        self.select(same.or(self.selected));
    }

    /// Selects a variable, which also draws it on top.
    pub(crate) fn select(&mut self, variable: Option<usize>) {
        self.selected = variable;
        self.wave.highlight = variable;
    }

    /// The variables whose name contains `filter`, ignoring case, in the order
    /// of the signal list: those that measure the same thing stand together.
    pub(crate) fn matching(&self, filter: &str) -> Vec<usize> {
        let filter = filter.to_lowercase();
        let mut kinds = Vec::new();
        for variable in self.data.signals() {
            let quantity = self.data.quantity(variable);
            if !kinds.contains(&quantity) {
                kinds.push(quantity);
            }
        }
        let group =
            |variable: usize| kinds.iter().position(|kind| *kind == self.data.quantity(variable));
        let mut found: Vec<usize> = self
            .data
            .signals()
            .filter(|variable| self.data.name(*variable).to_lowercase().contains(&filter))
            .collect();
        found.sort_by_key(|variable| group(*variable));
        found
    }
}
