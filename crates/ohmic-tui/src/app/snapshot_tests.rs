//! Whole frames, compared cell by cell and colour by colour with stored ones.
//! Set `TERMITE_UPDATE_SNAPSHOTS=1` to accept a change.

use ohmic_base::{Diagnostic, SourceId, Span};
use ohmic_session::{Save, SourceFile};
use termite::immediate::ImmediateTerminal;
use termite::{InteractionInput, KeySymbol, Size, assert_snapshot};

use super::*;
use crate::event::Event;
use crate::fixture::{ac_table, bus_table, op_table, tran_table};

/// Types `keys` into `app` at a size and compares the frame.
fn check(mut app: App, (columns, rows): (u16, u16), keys: &str, name: &str) {
    let mut terminal =
        ImmediateTerminal::headless(Size::new(columns, rows), termite::Theme::default()).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    for key in keys.chars() {
        app.handle(&InteractionInput::key(KeySymbol::Character(key)));
    }
    terminal.draw(|frame| app.draw(frame)).unwrap();
    assert_snapshot!(terminal, name);
}

fn tables() -> App {
    App::from_tables("demo", vec![tran_table(400), ac_table(61), op_table()])
}

#[test]
fn transient_with_cursors_in_both_looks() {
    check(tables(), (100, 30), "jj ab", "tran-100x30-dark");
    check(tables().with_appearance(Appearance::Light), (100, 30), "jj ab", "tran-100x30-light");
}

#[test]
fn small_and_large_screens() {
    check(tables(), (160, 45), "jj ab", "tran-160x45");
    check(tables(), (60, 16), "a", "tran-60x16");
    check(tables(), (40, 12), "", "list-40x12");
    check(tables(), (40, 12), ":hide the sig", "palette-40x12");
    check(tables(), (19, 4), "", "too-small");
}

#[test]
fn a_bode_plot() {
    check(tables(), (100, 30), "2a", "ac-100x30");
}

#[test]
fn numbers() {
    check(tables(), (60, 12), "3", "op-60x12");
    check(tables(), (80, 14), "v", "values-80x14");
}

#[test]
fn overlays() {
    check(tables(), (100, 30), "?", "help-100x30");
    check(tables().with_appearance(Appearance::Light), (100, 30), ":cur", "palette-100x30");
}

#[test]
fn a_netlist_with_messages() {
    let text = "RC low-pass\n* the filter\nR1 in out 1k\nC1 out 0 10n ; load\nX1 out 0 lost\n\
                .tran 1u 5m\n.end\n";
    let mut app = App::from_netlist(Some("/work/rc.cir".into()), Some(text.to_owned()));
    let at = |word: &str| {
        let start = text.find(word).unwrap() as u32;
        Span::new(SourceId(0), start, start + word.len() as u32)
    };
    app.receive(Event::Loaded {
        sources: vec![SourceFile { path: "/work/rc.cir".into(), text: text.to_owned() }],
        diagnostics: vec![
            Diagnostic::error("E0104", "unknown subcircuit `lost`", at("lost"))
                .with_help("define it with .subckt or add an .include"),
            Diagnostic::warning("W0002", "node `in` has only one connection", at("in")),
        ],
        saves: Vec::new(),
        buses: Vec::new(),
        ready: false,
    });
    app.receive(Event::Finished { elapsed: Duration::from_millis(1), cancelled: false });
    check(app, (80, 18), "", "netlist-80x18");
}

#[test]
fn a_run_in_progress() {
    let mut app = App::from_netlist(Some("/work/rc.cir".into()), Some("RC\n".to_owned()));
    app.apply(command::Action::Rerun);
    let table = tran_table(100);
    app.receive(Event::Loaded {
        sources: vec![SourceFile { path: "/work/rc.cir".into(), text: "RC\n".to_owned() }],
        diagnostics: Vec::new(),
        saves: vec![Save { analysis: None, signal: "v(out)".to_owned() }],
        buses: Vec::new(),
        ready: true,
    });
    app.receive(Event::Begin { label: "tran".to_owned(), info: table.info.clone() });
    let rows = (0..40).flat_map(|row| table.columns.iter().map(move |column| column[row]));
    app.receive(Event::Rows(rows.collect()));
    app.receive(Event::Progress(0.4));
    check(app.clone(), (80, 20), "", "running-80x20");
    app.receive(Event::Measured {
        label: "tran".to_owned(),
        results: vec![("rise".to_owned(), Ok(1.5e-6)), ("fall".to_owned(), Err("never".into()))],
    });
    app.receive(Event::Finished { elapsed: Duration::from_millis(1), cancelled: false });
    check(app, (130, 30), "", "split-130x30");
}

#[test]
fn buses_with_their_bits() {
    let mut app = App::from_tables("demo", vec![bus_table()]);
    let dataset = &mut app.datasets[0];
    dataset.group("q[1:0]").unwrap();
    dataset.wave.unfold(&dataset.data, 4).unwrap();
    check(app.clone(), (100, 24), "ab", "buses-100x24");
    check(app.clone(), (80, 14), "gq[7:0]", "group-80x14");
    app.focus = Focus::Plot;
    check(app.with_appearance(Appearance::Light), (50, 16), "pddda", "buses-50x16");
}
