//! Runs netlists with the models of the examples, also with a fault in one of them.

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_session::{AnalysisOutcome, BatchSettings, LoadContext, NetlistFiles, Session};

/// Files in memory.
#[derive(Debug)]
struct Memory(BTreeMap<PathBuf, String>);

impl NetlistFiles for Memory {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = self.0.contains_key(path);
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        Ok(self.0[identity].clone().into_bytes())
    }
}

/// The analyses of a netlist that reads these files, by name and text.
pub(crate) fn run(deck: &str, files: &[(&str, &str)]) -> Vec<AnalysisOutcome> {
    let files = files.iter().map(|(name, text)| (PathBuf::from(name), (*text).to_owned()));
    let files = Arc::new(Memory(files.collect()));
    let context = LoadContext { files, ..LoadContext::default() };
    let (session, loaded) = Session::parse_in("deck.cir".into(), deck.to_owned(), &[], context);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let cancel = CancelToken::default();
    let mut points = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap();
    points.remove(0).analyses
}

/// Puts a fault into a model.
#[allow(dead_code, reason = "not every test that uses this module has one")]
pub(crate) fn faulty(model: &str, from: &str, to: &str) -> String {
    assert_eq!(model.matches(from).count(), 1, "{from}");
    model.replace(from, to)
}

pub(crate) fn column(outcome: &AnalysisOutcome, name: &str) -> Vec<f64> {
    let table = &outcome.tables[0];
    let place = table.info.variables.iter().position(|variable| variable.name == name);
    table.columns[place.unwrap_or_else(|| panic!("no `{name}`"))].clone()
}
