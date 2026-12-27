use std::time::Duration;

use ohmic_base::{Diagnostic, SourceId, Span};
use ohmic_session::SourceFile;
use termite::immediate::ImmediateRenderer;
use termite::testing::Pilot;
use termite::{InteractionInput, KeySymbol, Modifiers, PointerButton, PointerKind};

use super::*;
use crate::event::{Event, FileChange};
use crate::fixture::{ac_table, bus_table, op_table, tran_table};
use crate::wave::axis::Scale;

/// Drives an app through Termite's pilot, so that every input takes the same
/// way as from a terminal.
struct Bench {
    app: App,
    pilot: Pilot,
    renderer: ImmediateRenderer,
}

impl Bench {
    fn new(app: App, columns: u16, rows: u16) -> Self {
        let pilot = Pilot::new(columns, rows).unwrap();
        let renderer = ImmediateRenderer::new(termite::Theme::default());
        let mut bench = Self { app, pilot, renderer };
        bench.draw();
        bench
    }

    fn tables() -> Self {
        let tables = vec![tran_table(400), ac_table(61), op_table()];
        Self::new(App::from_tables("demo", tables), 100, 30)
    }

    fn draw(&mut self) -> String {
        let app = &mut self.app;
        self.renderer.present(self.pilot.session_mut(), |frame| app.draw(frame)).unwrap();
        self.pilot.screen_text().unwrap()
    }

    fn send(&mut self, input: InteractionInput) {
        let routed = self.pilot.send(input).unwrap().unwrap();
        self.app.handle(&routed.input);
        self.draw();
    }

    fn press(&mut self, key: KeySymbol) {
        self.send(InteractionInput::key(key));
    }

    fn keys(&mut self, text: &str) {
        for character in text.chars() {
            self.press(KeySymbol::Character(character));
        }
    }

    fn pointer(&mut self, column: u16, row: u16, pointer: PointerKind) {
        let modifiers = Modifiers::NONE;
        self.send(InteractionInput::Pointer { column, row, pointer, modifiers });
    }

    /// The screen position of the first occurrence of `text`.
    fn find(&mut self, text: &str) -> (u16, u16) {
        let screen = self.draw();
        for (row, line) in screen.lines().enumerate() {
            if let Some(at) = line.find(text) {
                return (line[..at].chars().count() as u16, row as u16);
            }
        }
        panic!("`{text}` is not on the screen:\n{screen}");
    }

    fn click(&mut self, text: &str) {
        let (column, row) = self.find(text);
        self.pointer(column, row, PointerKind::Down(PointerButton::Left));
        self.pointer(column, row, PointerKind::Up(PointerButton::Left));
    }

    fn shown(&self) -> Vec<Vec<usize>> {
        let dataset = self.app.dataset().unwrap();
        dataset.wave.panes.iter().map(|pane| pane.traces.clone()).collect()
    }

    fn view(&self) -> (f64, f64) {
        let dataset = self.app.dataset().unwrap();
        let axis = dataset.wave.x_axis(&dataset.data).unwrap();
        (axis.low, axis.high)
    }
}

/// The netlist that [`loaded`] reports, as `ohmic tui rc.cir` opens it.
fn opened() -> App {
    let mut app = App::from_netlist(Some("rc.cir".into()), Some(DECK.to_owned()));
    app.apply(crate::app::command::Action::Rerun);
    assert_eq!(app.take_effects(), [Effect::Run]);
    app
}

const DECK: &str = "RC\nR1 a 0 1k\n.op\n";

fn loaded(diagnostics: Vec<Diagnostic>, ready: bool) -> Event {
    let source = SourceFile { path: "rc.cir".into(), text: DECK.to_owned() };
    Event::Loaded {
        sources: vec![source],
        diagnostics,
        saves: Vec::new(),
        buses: Vec::new(),
        ready,
    }
}

/// The news of a run that produces `table`.
fn news(label: &str, table: &Table) -> Vec<Event> {
    let rows = table.columns[0].len();
    let flat = (0..rows).flat_map(|row| table.columns.iter().map(move |column| column[row]));
    vec![
        Event::Begin { label: label.to_owned(), info: table.info.clone() },
        Event::Rows(flat.collect()),
        Event::End,
    ]
}

fn finished() -> Event {
    Event::Finished { elapsed: Duration::from_millis(12), cancelled: false }
}

#[test]
fn keys_open_tabs_and_go_round() {
    let mut bench = Bench::tables();
    assert_eq!(bench.app.tab, Some(Tab::Data(0)));
    bench.keys("]");
    assert_eq!(bench.app.tab, Some(Tab::Data(1)));
    bench.keys("3");
    assert!(bench.draw().contains("Operating point"));
    bench.keys("]");
    assert_eq!(bench.app.tab, Some(Tab::Data(0)));
    bench.click("2 ac");
    assert_eq!(bench.app.tab, Some(Tab::Data(1)));
    assert_eq!(bench.app.dataset().unwrap().wave.scale, Scale::Log);
}

#[test]
fn signals_are_toggled_by_key_and_mouse() {
    let mut bench = Bench::tables();
    assert_eq!(bench.shown(), [[1, 2]]);
    bench.press(KeySymbol::Down);
    bench.press(KeySymbol::Down);
    bench.keys(" ");
    assert_eq!(bench.shown(), [vec![1, 2], vec![3]]);
    bench.click("[✓] v(in)");
    assert_eq!(bench.shown(), [vec![2], vec![3]]);
    assert_eq!(bench.app.dataset().unwrap().selected, Some(1));
}

#[test]
fn the_filter_narrows_the_list_and_takes_every_letter() {
    let mut bench = Bench::tables();
    bench.keys("/q(");
    assert!(!bench.app.wants_to_quit());
    assert!(bench.draw().contains("No match"));
    bench.press(KeySymbol::Backspace);
    bench.press(KeySymbol::Backspace);
    bench.keys("L1");
    bench.press(KeySymbol::Enter);
    assert_eq!(bench.app.dataset().unwrap().selected, Some(3));
    bench.keys(" ");
    assert_eq!(bench.shown(), [vec![1, 2], vec![3]]);
    bench.press(KeySymbol::Escape);
    assert!(bench.app.filter.is_empty());
}

#[test]
fn signals_of_a_kind_stand_together() {
    let mut table = tran_table(10);
    table.info.variables.swap(2, 3);
    table.columns.swap(2, 3);
    let mut bench = Bench::new(App::from_tables("demo", vec![table]), 100, 30);
    assert_eq!(bench.app.dataset().unwrap().matching(""), [1, 3, 2]);
    assert_eq!(bench.draw().matches("Voltages").count(), 1);
    bench.press(KeySymbol::Down);
    assert_eq!(bench.app.dataset().unwrap().selected, Some(3));
}

#[test]
fn a_paste_cannot_trigger_commands() {
    let mut bench = Bench::tables();
    bench.send(InteractionInput::Paste { text: "qqq".to_owned() });
    assert!(!bench.app.wants_to_quit());
    bench.keys("/");
    bench.send(InteractionInput::Paste { text: "out\n".to_owned() });
    assert_eq!(bench.app.filter, "out");
}

#[test]
fn the_plot_zooms_moves_and_fits() {
    let mut bench = Bench::tables();
    let full = bench.view();
    bench.keys("+");
    let near = bench.view();
    assert!(((near.1 - near.0) / (full.1 - full.0) - 0.7).abs() < 1e-9);
    bench.press(KeySymbol::Right);
    assert!(bench.view().0 > near.0);
    bench.keys("f");
    assert_eq!(bench.view(), full);
    // The wheel works wherever the plot is on the screen.
    bench.pointer(60, 10, PointerKind::Wheel { x: 0, y: -2 });
    assert!(bench.view().0 > full.0 && bench.view().1 < full.1);
}

#[test]
fn cursors_show_values_and_differences() {
    let mut bench = Bench::tables();
    bench.keys("a");
    bench.keys("b");
    let screen = bench.draw();
    assert!(screen.contains("B−A"), "{screen}");
    assert!(screen.contains("1/Δ"), "{screen}");
    let before = bench.app.dataset().unwrap().wave.cursors;
    bench.keys("..");
    let after = bench.app.dataset().unwrap().wave.cursors;
    assert_eq!(before[0], after[0]);
    assert!(after[1] > before[1]);
    bench.keys(">");
    let x = bench.app.dataset().unwrap().wave.cursors[1].unwrap();
    assert!(bench.app.dataset().unwrap().data.x().contains(&x));
    bench.keys("z");
    let view = bench.view();
    assert!((view.0 - after[0].unwrap()).abs() < 1e-12 && (view.1 - x).abs() < 1e-12);
    bench.keys("c");
    assert_eq!(bench.app.dataset().unwrap().wave.cursors, [None, None]);
    bench.keys(".");
    assert!(bench.app.notice.is_some());
}

#[test]
fn a_drag_goes_on_outside_the_plot() {
    let mut bench = Bench::tables();
    bench.keys("a");
    let dataset = bench.app.dataset().unwrap();
    let areas = crate::ui::layout::Areas::new(&bench.app).unwrap();
    let scene = crate::wave::scene::Scene::new(areas.main, &dataset.data, &dataset.wave).unwrap();
    let at = scene.column_of(dataset.wave.cursors[0].unwrap()).unwrap() as u16;
    bench.pointer(at, 10, PointerKind::Down(PointerButton::Left));
    bench.pointer(0, 0, PointerKind::Drag(PointerButton::Left));
    bench.pointer(0, 0, PointerKind::Up(PointerButton::Left));
    assert_eq!(bench.app.dataset().unwrap().wave.cursors[0], Some(bench.view().0));
    assert!(bench.app.dataset().unwrap().wave.drag.is_none());
    assert_eq!(bench.app.tab, Some(Tab::Data(0)));
}

#[test]
fn the_palette_finds_commands_and_signals() {
    let mut bench = Bench::tables();
    bench.keys(":show i(l1)");
    bench.press(KeySymbol::Enter);
    assert_eq!(bench.shown(), [vec![1, 2], vec![3]]);
    assert_eq!(bench.app.overlay, Overlay::None);
    bench.send(InteractionInput::key_with(KeySymbol::Character('p'), Modifiers::CONTROL));
    bench.keys("dark");
    bench.press(KeySymbol::Enter);
    assert_eq!(bench.app.appearance, Appearance::Light);
    bench.keys(":zzz");
    bench.press(KeySymbol::Enter);
    assert_eq!(bench.app.overlay, Overlay::None);
    bench.keys(":");
    bench.click("Zoom in");
    assert_eq!(bench.app.overlay, Overlay::None);
}

#[test]
fn help_scrolls_and_closes() {
    let mut bench = Bench::new(App::from_tables("demo", vec![tran_table(9)]), 80, 14);
    bench.keys("?");
    assert!(bench.draw().contains("Simulate the netlist"));
    bench.press(KeySymbol::End);
    assert!(bench.draw().contains("Zoom to a range"));
    bench.keys("q");
    assert_eq!(bench.app.overlay, Overlay::None);
    assert!(!bench.app.wants_to_quit());
    bench.keys("q");
    assert!(bench.app.wants_to_quit());
}

#[test]
fn values_replace_the_plot() {
    let mut bench = Bench::tables();
    bench.keys("v");
    assert!(bench.draw().contains("12.5000 µs"));
    bench.press(KeySymbol::Tab);
    bench.press(KeySymbol::End);
    let screen = bench.draw();
    assert!(screen.contains("4.98750 ms"), "{screen}");
}

#[test]
fn a_run_streams_into_its_tab_and_can_be_repeated() {
    let mut bench = Bench::new(opened(), 100, 30);
    assert_eq!(bench.app.open_tab(), Some(Tab::Netlist));
    bench.app.receive(loaded(Vec::new(), true));
    for event in news("tran", &tran_table(50)) {
        bench.app.receive(event);
        bench.app.receive(Event::Progress(0.45));
        bench.draw();
    }
    assert_eq!(bench.app.tab, Some(Tab::Data(0)));
    assert!(bench.draw().contains("▶ tran ███████░░░░░░░░░  45 %"));
    for event in news("ac", &tran_table(20)) {
        bench.app.receive(event);
    }
    bench.app.receive(finished());
    // The second table must not steal the screen.
    assert_eq!(bench.app.tab, Some(Tab::Data(0)));
    assert!(bench.draw().contains("✓ done in 12 ms"));

    bench.keys("2+");
    let view = bench.view();
    bench.keys("r");
    assert_eq!(bench.app.take_effects(), [Effect::Run]);
    bench.app.receive(loaded(Vec::new(), true));
    assert!(bench.draw().contains("ac (old)"));
    for (label, points) in [("tran", 60), ("ac", 20)] {
        for event in news(label, &tran_table(points)) {
            bench.app.receive(event);
            bench.draw();
        }
    }
    bench.app.receive(finished());
    assert_eq!(bench.app.datasets.len(), 2);
    assert_eq!(bench.app.tab, Some(Tab::Data(1)));
    assert_eq!(bench.view(), view);
}

#[test]
fn an_edit_with_an_error_shows_it_and_keeps_the_old_results() {
    let mut bench = Bench::new(opened(), 100, 30);
    bench.app.receive(loaded(Vec::new(), true));
    news("tran", &tran_table(50)).into_iter().for_each(|event| bench.app.receive(event));
    bench.app.receive(finished());
    let change = FileChange { netlist: None, includes: true };
    bench.app.receive(Event::FileChanged(change));
    assert!(bench.draw().contains("The file changed."));
    assert!(bench.app.take_effects().is_empty());
    bench.keys("w");
    assert_eq!(bench.app.take_effects(), [Effect::Run]);
    let error = Diagnostic::error("E0001", "unknown element", Span::new(SourceId(0), 3, 5))
        .with_help("did you mean R1?");
    bench.app.receive(loaded(vec![error], false));
    bench.app.receive(finished());
    let screen = bench.draw();
    assert_eq!(bench.app.open_tab(), Some(Tab::Netlist));
    for text in
        ["✗ 1 error", "2:1  [E0001] unknown element", "help: did you mean R1?", "tran (old)"]
    {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    // Once fixed, the results come back to the front by themselves.
    bench.app.receive(loaded(Vec::new(), true));
    news("tran", &tran_table(50)).into_iter().for_each(|event| bench.app.receive(event));
    assert_eq!(bench.app.open_tab(), Some(Tab::Data(0)));
}

#[test]
fn a_warning_about_results_shows_beside_them_and_in_the_list() {
    let mut bench = Bench::new(opened(), 100, 30);
    bench.app.receive(loaded(Vec::new(), true));
    bench.app.receive(Event::Warning("tran: nothing connects `x`".to_owned()));
    news("tran", &tran_table(50)).into_iter().for_each(|event| bench.app.receive(event));
    bench.app.receive(finished());
    // The results stay in front.
    assert_eq!(bench.app.open_tab(), Some(Tab::Data(0)));
    let screen = bench.draw();
    assert!(screen.contains("✓ done in") && screen.contains("· 1 warning"), "{screen}");
    bench.keys("n");
    assert!(bench.draw().contains("tran: nothing connects `x`"));
}

#[test]
fn a_failed_analysis_is_partial_and_explained() {
    let mut bench = Bench::new(opened(), 100, 30);
    bench.app.receive(loaded(Vec::new(), true));
    news("tran", &tran_table(50)).into_iter().take(2).for_each(|e| bench.app.receive(e));
    bench.app.receive(Event::Trouble("tran: time step too small".to_owned()));
    bench.app.receive(Event::Measured {
        label: "tran".to_owned(),
        results: vec![("rise".to_owned(), Ok(1.5e-6)), ("fall".to_owned(), Err("never".into()))],
    });
    bench.app.receive(finished());
    let screen = bench.draw();
    assert!(screen.contains("tran (partial)") && screen.contains("✗ 1 error"), "{screen}");
    bench.keys("n");
    assert!(bench.draw().contains("tran: time step too small"));
    bench.click("measures");
    let screen = bench.draw();
    assert!(screen.contains("1.500000e-6") && screen.contains("✗ never"), "{screen}");
}

#[test]
fn a_malformed_table_is_reported() {
    let mut table = tran_table(10);
    table.columns[2].pop();
    let mut bench = Bench::new(App::from_tables("demo", vec![table]), 100, 30);
    bench.keys("n");
    assert!(bench.draw().contains("`v(out)` has a different number of values"));
}

#[test]
fn saved_results_cannot_be_run() {
    let mut bench = Bench::tables();
    for key in ["r", "w", "x"] {
        bench.keys(key);
        assert!(bench.app.notice.is_some(), "{key}");
        assert!(bench.app.take_effects().is_empty(), "{key}");
    }
}

/// Every key and click at every size: nothing may panic, whatever is open.
#[test]
fn random_input_never_panics() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) % below
    };
    let named = [
        KeySymbol::Up,
        KeySymbol::Down,
        KeySymbol::Left,
        KeySymbol::Right,
        KeySymbol::PageUp,
        KeySymbol::PageDown,
        KeySymbol::Home,
        KeySymbol::End,
        KeySymbol::Tab,
        KeySymbol::Enter,
        KeySymbol::Escape,
        KeySymbol::Backspace,
        KeySymbol::Delete,
        KeySymbol::Function(2),
        KeySymbol::Function(5),
        KeySymbol::Function(8),
    ];
    for (columns, rows) in [(100, 30), (59, 15), (24, 6), (20, 5), (12, 3), (1, 1), (200, 60)] {
        let mut nan = tran_table(30);
        nan.columns[2][3..9].fill(f64::NAN);
        nan.columns[0][20] = f64::INFINITY;
        let tables = vec![tran_table(300), nan, ac_table(40), op_table(), tran_table(1)];
        for netlist in [false, true] {
            let tables = tables.clone();
            let app = if netlist { opened() } else { App::from_tables("demo", tables.clone()) };
            let mut bench = Bench::new(app, columns, rows);
            let error = Diagnostic::error("E0001", "unknown element", Span::new(SourceId(0), 3, 5));
            for event in [loaded(vec![error], true), Event::Trouble("trouble".to_owned())] {
                bench.app.receive(event);
            }
            if netlist {
                for (index, table) in tables.iter().enumerate() {
                    news(&format!("t{index}"), table)
                        .into_iter()
                        .for_each(|e| bench.app.receive(e));
                }
                bench.app.receive(Event::Output(vec!["r1 = 1".to_owned(); 9]));
                bench.app.receive(finished());
            }
            for _ in 0..250 {
                match random(11) {
                    10 => {
                        let key = KeySymbol::Character(char::from(b'a' + random(26) as u8));
                        bench.send(InteractionInput::key_with(key, Modifiers::CONTROL));
                    }
                    0..=2 => bench.press(named[random(named.len() as u64) as usize].clone()),
                    3..=6 => {
                        let key = char::from(b' ' + random(95) as u8);
                        bench.press(KeySymbol::Character(key));
                    }
                    _ => {
                        let button =
                            [PointerButton::Left, PointerButton::Right][random(2) as usize];
                        let kind = match random(5) {
                            0 => PointerKind::Down(button),
                            1 => PointerKind::Up(button),
                            2 => PointerKind::Move,
                            3 => PointerKind::Wheel { x: 0, y: random(5) as i8 - 2 },
                            _ => PointerKind::Drag(button),
                        };
                        let at = (random(columns.into()) as u16, random(rows.into()) as u16);
                        bench.pointer(at.0, at.1, kind);
                    }
                }
            }
        }
    }
}

#[path = "editing_tests.rs"]
mod editing;

#[test]
fn signals_become_a_bus_that_shows_its_bits() {
    let mut bench = Bench::new(App::from_tables("demo", vec![bus_table()]), 100, 24);
    bench.keys("gq[2:0]");
    bench.press(KeySymbol::Enter);
    assert!(bench.draw().contains("there are no nodes `q2` to `q0`"));
    bench.press(KeySymbol::Escape);
    bench.keys("gs=q1,q0");
    bench.press(KeySymbol::Enter);
    assert_eq!(bench.shown(), [vec![1], vec![4]]);
    assert!(bench.draw().contains("\u{2550} 2 \u{2550}"));
    // The name is taken now.
    bench.keys("gs=q0,q1");
    bench.press(KeySymbol::Enter);
    assert!(bench.draw().contains("exists already"));
    bench.press(KeySymbol::Escape);
    bench.keys("upd");
    assert!(bench.draw().contains("unsigned"));
    bench.keys("ddab");
    let screen = bench.draw();
    let readout = |name: &str| {
        // The legend above has the name too.
        let line = screen.lines().rfind(|line| line.contains(&format!("\u{2501} {name} ")));
        let line = line.unwrap_or_else(|| panic!("no `{name}` in\n{screen}"));
        let words: Vec<String> = line.split_whitespace().rev().take(3).map(str::to_owned).collect();
        words.into_iter().rev().collect::<Vec<_>>()
    };
    assert_eq!(readout("s"), ["01", "10", "1"]);
    assert_eq!(readout("s[1]"), ["0", "1", "1"]);
    bench.keys("v");
    assert!(bench.draw().contains("zz"), "the samples have the values of the bus");
    bench.keys("u");
    assert!(!bench.app.dataset().unwrap().wave.is_open(4));
}

#[test]
fn only_a_bus_has_bits_and_only_time_has_buses() {
    let mut bench = Bench::tables();
    bench.keys("u");
    assert!(bench.draw().contains("Select a bus"));
    bench.keys("2ga=v(out),v(in)");
    bench.press(KeySymbol::Enter);
    assert!(bench.draw().contains("Buses need a transient analysis"));
}

#[test]
fn buses_of_the_circuit_come_up_and_own_ones_stay() {
    let mut app = opened();
    let bus = BusSpec {
        name: "n1.q".to_owned(),
        range: (1, 0),
        nodes: vec!["q1".to_owned(), "q0".to_owned()],
    };
    let run = |app: &mut App| {
        let Event::Loaded { sources, diagnostics, saves, ready, .. } = loaded(Vec::new(), true)
        else {
            unreachable!()
        };
        let buses = vec![bus.clone()];
        app.receive(Event::Loaded { sources, diagnostics, saves, buses, ready });
        let mut news = news("tran", &bus_table());
        news.insert(2, Event::Opening { at: 9.0, column: 2, is_open: true });
        news.into_iter().for_each(|event| app.receive(event));
        app.receive(finished());
    };
    run(&mut app);
    let mut bench = Bench::new(app, 160, 30);
    bench.keys("h");
    assert_eq!(bench.shown(), [vec![1], vec![4]]);
    let dataset = bench.app.datasets.first_mut().unwrap();
    dataset.group("own=q0,q1").unwrap();
    dataset.wave.unfold(&dataset.data, 5).unwrap();
    run(&mut bench.app);
    let dataset = bench.app.dataset().unwrap();
    assert_eq!(dataset.data.name(5), "own");
    assert!(dataset.wave.shows(4) && dataset.wave.shows(5) && dataset.wave.is_open(5));
    assert_eq!(dataset.selected, Some(5));
}

#[test]
fn rows_of_buses_scroll_when_they_do_not_fit() {
    let mut bench = Bench::new(App::from_tables("demo", vec![bus_table()]), 100, 9);
    let text = vec!["q0"; 40].join(",");
    bench.app.datasets[0].group(&format!("w={text}")).unwrap();
    bench.keys("ou");
    assert!(bench.draw().contains("(+37 rows)"));
    bench.app.focus = Focus::Plot;
    assert!(bench.draw().contains("[39]"));
    for _ in 0..3 {
        bench.press(KeySymbol::Down);
    }
    let screen = bench.draw();
    assert!(!screen.contains("[39]") && screen.contains("[37]"), "{screen}");
}
