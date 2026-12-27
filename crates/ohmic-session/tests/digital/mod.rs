//! Runs circuits with digital devices of `PSpice` and shows their nodes.

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{BatchSettings, Session};

pub(crate) const NS: f64 = 1e-9;

pub(crate) fn load(text: &str) -> (Session, Vec<String>) {
    let text = format!("digital\n.options dialect=pspice\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let messages = loaded.diagnostics.iter().map(|found| found.message.clone()).collect();
    (session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics)), messages)
}

pub(crate) fn simulate(session: &Session) -> Table {
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.tables.remove(0)
}

pub(crate) fn run(text: &str) -> Table {
    let (session, messages) = load(text);
    assert!(messages.is_empty(), "{messages:?}");
    simulate(&session)
}

pub(crate) fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`: {:?}", table.info.variables))]
}

/// The level of a digital node at the start, and its changes as `time:level` with
/// times in units of 0.1 ns. An unknown level is `X`.
pub(crate) fn history(table: &Table, name: &str) -> String {
    let show = |level: f64| if level == 0.5 { "X".to_owned() } else { level.to_string() };
    let (time, level) = (column(table, "time"), column(table, name));
    let mut history = show(level[0]);
    for (time, pair) in time.iter().zip(level.windows(2)) {
        if pair[0] != pair[1] {
            history += &format!(" {}:{}", (time / NS * 10.0).round(), show(pair[1]));
        }
    }
    history
}
