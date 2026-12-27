//! Writing a netlist, from the first key to leaving.

use super::*;
use crate::app::buffer::TEMPLATE;
use crate::app::{SaveRequest, Written};

const CONTROL: Modifiers = Modifiers::CONTROL;

impl Bench {
    fn control(&mut self, letter: char) {
        self.send(InteractionInput::key_with(KeySymbol::Character(letter), CONTROL));
    }

    fn function(&mut self, number: u8) {
        self.press(KeySymbol::Function(number));
    }

    fn text(&self) -> &str {
        self.app.buffer.as_ref().unwrap().text()
    }

    fn is_modified(&self) -> bool {
        self.app.buffer.as_ref().unwrap().is_modified()
    }

    fn receive(&mut self, events: impl IntoIterator<Item = Event>) {
        events.into_iter().for_each(|event| self.app.receive(event));
        self.draw();
    }

    /// Takes the only request, which must be to save.
    fn save_request(&mut self) -> SaveRequest {
        match self.app.take_effects().as_slice() {
            [Effect::Save(request)] => request.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn disk(&mut self, text: Option<&str>) {
        let netlist = Some(text.map(ToOwned::to_owned));
        self.receive([Event::FileChanged(FileChange { netlist, includes: false })]);
    }
}

fn new(columns: u16, rows: u16) -> Bench {
    Bench::new(App::from_netlist(None, None), columns, rows)
}

fn deck(columns: u16) -> Bench {
    let app = App::from_netlist(Some("rc.cir".into()), Some(DECK.to_owned()));
    Bench::new(app, columns, 30)
}

fn read(text: &str, diagnostics: Vec<Diagnostic>, ready: bool) -> Event {
    let source = SourceFile { path: "rc.cir".into(), text: text.to_owned() };
    Event::Loaded {
        sources: vec![source],
        diagnostics,
        saves: Vec::new(),
        buses: Vec::new(),
        ready,
    }
}

#[test]
fn a_new_netlist_starts_from_a_circuit_that_is_not_an_edit() {
    let mut bench = new(80, 24);
    assert_eq!(bench.text(), TEMPLATE);
    assert!(bench.draw().contains("RC low-pass filter"));
    bench.control('q');
    assert_eq!(bench.app.take_effects(), [Effect::Quit]);
    let app = App::from_netlist(Some("new.cir".into()), None);
    let mut bench = Bench::new(app, 80, 24);
    assert!(bench.draw().contains("new.cir") && !bench.is_modified());
}

#[test]
fn letters_are_text_and_not_commands() {
    let mut bench = new(80, 24);
    bench.control('a');
    bench.keys("q r?:/x 1");
    assert_eq!(bench.text(), "q r?:/x 1");
    assert_eq!(bench.app.overlay, Overlay::None);
    assert!(bench.app.take_effects().is_empty());
    bench.send(InteractionInput::Paste { text: "\r\nq\r\n".to_owned() });
    assert_eq!(bench.text(), "q r?:/x 1\nq\n");
    bench.control('z');
    assert_eq!(bench.text(), "q r?:/x 1");
}

#[test]
fn the_text_is_simulated_without_being_saved() {
    let mut bench = deck(80);
    bench.keys("My ");
    for run in [|bench: &mut Bench| bench.function(5), |bench: &mut Bench| bench.control('r')] {
        run(&mut bench);
        assert_eq!(bench.app.take_effects(), [Effect::Run]);
    }
    assert!(bench.is_modified());
    assert!(bench.draw().contains("not saved"));
}

#[test]
fn plots_come_to_the_front_by_themselves_and_values_until_then() {
    // On a narrow screen the results replace the netlist.
    let mut bench = deck(80);
    bench.function(5);
    bench.receive([loaded(Vec::new(), true)]);
    assert!(bench.app.editing);
    bench.receive(news("op", &op_table()));
    assert!(!bench.app.editing);
    assert!(bench.draw().contains("Operating point"));
    bench.receive(news("tran", &tran_table(50)));
    assert_eq!(bench.app.open_tab(), Some(Tab::Data(1)));
    bench.receive(news("tran 2", &tran_table(50)));
    bench.receive([finished()]);
    assert_eq!(bench.app.open_tab(), Some(Tab::Data(1)));
    // Another run from the netlist brings them back again.
    bench.keys("e");
    assert_eq!(bench.app.open_tab(), Some(Tab::Netlist));
    bench.function(5);
    bench.receive([loaded(Vec::new(), true)]);
    bench.receive(news("op", &op_table()));
    bench.receive([finished()]);
    assert_eq!(bench.app.open_tab(), Some(Tab::Data(0)));
    assert!(bench.draw().contains("2.50000 V"));
}

#[test]
fn a_wide_screen_shows_the_netlist_beside_the_results() {
    let mut bench = deck(130);
    bench.function(5);
    bench.receive([loaded(Vec::new(), true)]);
    bench.receive(news("tran", &tran_table(50)));
    let results = vec![("rise".to_owned(), Ok(1.5e-6))];
    bench.receive([Event::Measured { label: "tran".to_owned(), results }, finished()]);
    let screen = bench.draw();
    for text in ["R1 a 0 1k", "[✓] v(in)", "1 tran", "Measurements", "1.500000e-6"] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    // The keyboard stays with the text until asked to move.
    bench.keys("q");
    assert!(bench.text().starts_with('q'));
    bench.press(KeySymbol::Escape);
    bench.keys(" ");
    assert_eq!(bench.shown(), [[2]]);
    bench.keys("e");
    assert!(bench.app.is_typing());
    // The wheel moves the plot without taking the keyboard; a click does.
    bench.pointer(100, 10, PointerKind::Wheel { x: 0, y: -2 });
    assert!(bench.app.is_typing() && bench.view().1 < 4.9e-3);
    bench.pointer(100, 10, PointerKind::Down(PointerButton::Left));
    bench.pointer(100, 10, PointerKind::Up(PointerButton::Left));
    assert!(!bench.app.editing);
    bench.keys("h");
    assert!(!bench.draw().contains("R1 a 0 1k"));
    bench.keys("h");
    assert!(bench.draw().contains("R1 a 0 1k"));
}

#[test]
fn an_error_is_shown_on_its_line_and_follows_the_text() {
    let mut bench = deck(80);
    bench.function(5);
    let error = Diagnostic::error("E0001", "unknown element", Span::new(SourceId(0), 3, 5));
    bench.receive([read(DECK, vec![error], false), finished()]);
    assert!(bench.app.is_typing());
    assert_eq!(bench.app.buffer.as_ref().unwrap().cursor(), 3);
    assert!(bench.draw().contains("✗ 2 R1 a 0 1k"));
    // A new line above moves the mark down with its line.
    bench.press(KeySymbol::Up);
    bench.press(KeySymbol::End);
    bench.press(KeySymbol::Enter);
    let screen = bench.draw();
    assert!(screen.contains("✗ 3 R1") && screen.contains("3:1  [E0001]"), "{screen}");
    bench.function(8);
    assert_eq!(bench.app.buffer.as_ref().unwrap().cursor(), 4);
    // Once the place itself is edited the mark is gone.
    bench.press(KeySymbol::Delete);
    let screen = bench.draw();
    assert!(screen.contains("  3 1 a 0 1k") && screen.contains("2, edited  [E0001]"), "{screen}");
}

#[test]
fn an_error_does_not_pull_the_caret_from_someone_typing() {
    let mut bench = deck(80);
    bench.function(5);
    bench.keys("x");
    let error = Diagnostic::error("E0001", "unknown element", Span::new(SourceId(0), 3, 5));
    bench.receive([read(DECK, vec![error], false), finished()]);
    assert_eq!(bench.app.buffer.as_ref().unwrap().cursor(), 1);
}

#[test]
fn saving_asks_for_a_name_only_once() {
    let mut bench = new(80, 24);
    bench.keys("My ");
    bench.control('s');
    assert!(bench.draw().contains("Save the netlist as"));
    bench.press(KeySymbol::Enter);
    assert!(bench.app.take_effects().is_empty());
    bench.keys("my.cirr");
    bench.press(KeySymbol::Backspace);
    bench.press(KeySymbol::Enter);
    let request = bench.save_request();
    assert_eq!((request.path.to_str(), request.known.as_ref()), (Some("my.cir"), None));
    assert!(request.text.starts_with("My RC low-pass filter\n") && !request.replace);
    bench.app.written(request.clone(), Written::Saved);
    assert!(!bench.is_modified());
    assert!(bench.draw().contains("Saved my.cir"));
    bench.keys("!");
    bench.control('s');
    let next = bench.save_request();
    assert_eq!((next.path, next.known), (request.path, Some(request.text)));
    // Save as starts from the name it has.
    bench.function(2);
    assert_eq!(bench.app.overlay, Overlay::SaveAs("my.cir".to_owned()));
}

#[test]
fn a_file_is_replaced_only_when_the_user_says_so() {
    let mut bench = deck(80);
    bench.function(2);
    for _ in 0..6 {
        bench.press(KeySymbol::Backspace);
    }
    bench.send(InteractionInput::Paste { text: "other.cir\n".to_owned() });
    bench.press(KeySymbol::Enter);
    let request = bench.save_request();
    bench.app.written(request.clone(), Written::Occupied);
    assert!(bench.draw().contains("This file exists already."));
    // Keys that come to hand by accident do nothing.
    bench.keys("y ");
    bench.press(KeySymbol::Enter);
    assert!(bench.app.take_effects().is_empty());
    bench.press(KeySymbol::Escape);
    assert_eq!(bench.app.overlay, Overlay::None);
    bench.app.written(request, Written::Occupied);
    bench.keys("r");
    assert!(bench.save_request().replace);
}

#[test]
fn a_failed_save_keeps_the_edits() {
    let mut bench = deck(80);
    bench.keys("x");
    bench.control('q');
    bench.keys("s");
    let request = bench.save_request();
    bench.app.written(request, Written::Failed("disk full".to_owned()));
    assert!(bench.app.take_effects().is_empty() && bench.is_modified());
    assert!(bench.draw().contains("Not saved: rc.cir: disk full"));
}

#[test]
fn leaving_with_edits_asks_first() {
    let mut bench = deck(80);
    bench.keys("x");
    bench.control('q');
    assert!(bench.draw().contains("The edits are not saved."));
    bench.control('q');
    bench.control('c');
    bench.press(KeySymbol::Enter);
    bench.press(KeySymbol::Escape);
    assert!(bench.app.take_effects().is_empty() && bench.app.is_typing());
    bench.control('q');
    bench.keys("s");
    let request = bench.save_request();
    bench.app.written(request, Written::Saved);
    assert_eq!(bench.app.take_effects(), [Effect::Quit]);
    // From the results with one letter, and without saving.
    let mut bench = deck(130);
    bench.keys("x");
    bench.press(KeySymbol::Escape);
    bench.keys("q");
    assert!(bench.app.take_effects().is_empty());
    bench.keys("d");
    assert_eq!(bench.app.take_effects(), [Effect::Quit]);
}

#[test]
fn leaving_a_netlist_without_a_name_asks_for_one() {
    let mut bench = new(80, 24);
    bench.keys("x");
    bench.control('q');
    bench.keys("s");
    bench.keys("a.cir");
    bench.press(KeySymbol::Enter);
    let request = bench.save_request();
    bench.app.written(request, Written::Saved);
    assert_eq!(bench.app.take_effects(), [Effect::Quit]);
    // Changing one's mind about the name also cancels leaving.
    let mut bench = new(80, 24);
    bench.keys("x");
    bench.control('q');
    bench.keys("s");
    bench.press(KeySymbol::Escape);
    bench.control('s');
    bench.keys("a.cir");
    bench.press(KeySymbol::Enter);
    let request = bench.save_request();
    bench.app.written(request, Written::Saved);
    assert!(bench.app.take_effects().is_empty());
}

#[test]
fn a_file_that_changes_on_disk_is_shown_unless_there_are_edits() {
    let mut bench = deck(80);
    bench.disk(Some("RC\nR1 a 0 2k\n.op\n"));
    assert!(bench.text().contains("2k") && !bench.is_modified());
    assert!(bench.draw().contains("The file changed."));
    bench.press(KeySymbol::End);
    bench.keys("!");
    bench.disk(Some("RC\nR1 a 0 3k\n.op\n"));
    assert_eq!(bench.text(), "RC!\nR1 a 0 2k\n.op\n");
    assert!(bench.draw().contains("Changed on disk too"));
    // The save carries what was last seen, so that the change is noticed.
    bench.control('s');
    assert_eq!(bench.save_request().known.as_deref(), Some("RC\nR1 a 0 2k\n.op\n"));
    bench.control('l');
    assert_eq!(bench.text(), "RC\nR1 a 0 3k\n.op\n");
    assert!(!bench.is_modified());
    bench.control('z');
    assert_eq!(bench.text(), "RC!\nR1 a 0 2k\n.op\n");
    assert!(bench.is_modified());
}

#[test]
fn running_on_every_change_does_not_run_over_edits() {
    let mut bench = deck(130);
    bench.press(KeySymbol::Escape);
    bench.keys("w");
    bench.disk(Some("RC\nR1 a 0 2k\n.op\n"));
    assert_eq!(bench.app.take_effects(), [Effect::Run]);
    bench.keys("e");
    bench.keys("x");
    bench.disk(Some("RC\nR1 a 0 3k\n.op\n"));
    assert!(bench.app.take_effects().is_empty());
    // Saving here changes the file too.
    bench.control('l');
    bench.control('s');
    let request = bench.save_request();
    bench.app.written(request, Written::Saved);
    assert_eq!(bench.app.take_effects(), [Effect::Run]);
}

#[test]
fn a_file_that_is_deleted_can_be_saved_again() {
    let mut bench = deck(80);
    bench.disk(None);
    assert!(bench.draw().contains("The file is gone."));
    assert_eq!(bench.text(), DECK);
    bench.control('q');
    assert_eq!(bench.app.overlay, Overlay::Leave);
}

#[test]
fn the_pointer_places_the_caret_and_selects() {
    let mut bench = deck(130);
    let (column, row) = bench.find("a 0 1k");
    bench.pointer(column, row, PointerKind::Down(PointerButton::Left));
    bench.pointer(column + 3, row, PointerKind::Drag(PointerButton::Left));
    bench.pointer(column + 3, row, PointerKind::Up(PointerButton::Left));
    assert_eq!(bench.app.buffer.as_ref().unwrap().selection(), 6..9);
    bench.control('c');
    assert_eq!(bench.app.take_effects(), [Effect::Copy("a 0".to_owned())]);
    bench.control('x');
    assert_eq!(bench.text(), "RC\nR1  1k\n.op\n");
    bench.pointer(column, row, PointerKind::Move);
    bench.control('v');
    assert_eq!(bench.text(), DECK);
    // Without a selection Ctrl+C neither copies nor quits.
    bench.app.take_effects();
    bench.control('c');
    assert!(bench.app.take_effects().is_empty() && bench.app.notice.is_some());
}

#[test]
fn the_caret_stays_visible_in_long_texts_and_lines() {
    let text = format!("title\n{}{}", "R1 a 0 1k\n".repeat(100), "x".repeat(200));
    let mut bench = Bench::new(App::from_netlist(None, Some(text)), 60, 12);
    bench.send(InteractionInput::key_with(KeySymbol::End, CONTROL));
    let screen = bench.draw();
    assert!(screen.contains("102 xxx") && screen.contains("102:201"), "{screen}");
    assert!(bench.app.source.left > 100);
    let top = bench.app.source.top;
    bench.press(KeySymbol::PageUp);
    bench.press(KeySymbol::PageUp);
    bench.draw();
    assert!(bench.app.source.top < top);
    bench.send(InteractionInput::key_with(KeySymbol::Home, CONTROL));
    assert_eq!((bench.app.source.top, bench.app.source.left), (0, 0));
    bench.pointer(10, 5, PointerKind::Wheel { x: 0, y: 3 });
    assert_eq!((bench.app.source.top, bench.app.buffer.as_ref().unwrap().cursor()), (9, 0));
}

#[test]
fn an_included_file_is_shown_but_not_edited() {
    let mut bench = deck(80);
    let sources = [("rc.cir", DECK), ("parts.inc", "* parts\nX1 a 0\n")];
    let sources = sources.map(|(path, text)| SourceFile { path: path.into(), text: text.into() });
    let error = Diagnostic::error("E0001", "unknown part", Span::new(SourceId(1), 8, 10));
    let saves = Vec::new();
    bench.function(5);
    bench.receive([
        Event::Loaded {
            sources: sources.into(),
            diagnostics: vec![error],
            saves,
            buses: Vec::new(),
            ready: false,
        },
        finished(),
    ]);
    let screen = bench.draw();
    assert!(screen.contains("✗ 2 X1 a 0") && screen.contains("parts.inc:2:1"), "{screen}");
    bench.app.take_effects();
    bench.press(KeySymbol::Delete);
    bench.press(KeySymbol::Escape);
    assert_eq!(bench.text(), DECK);
    assert!(bench.app.is_typing() && bench.draw().contains("R1 a 0 1k"));
}

#[test]
fn a_script_shows_what_it_prints_and_plots() {
    let mut bench = deck(80);
    bench.function(5);
    let printed = || Event::Output(vec!["gain = 3".to_owned()]);
    bench.receive([loaded(Vec::new(), true), Event::Script, printed(), finished()]);
    assert_eq!(bench.app.open_tab(), Some(Tab::Script));
    assert!(bench.draw().contains("gain = 3"));
    bench.keys("r");
    bench.receive([loaded(Vec::new(), true), Event::Script, printed()]);
    bench.receive(news("tran", &tran_table(9)));
    bench.receive([finished()]);
    assert_eq!(bench.app.open_tab(), Some(Tab::Data(0)));
    assert!(bench.draw().contains("2 script"));
}

#[test]
fn results_that_are_no_longer_asked_for_go_away() {
    let mut bench = deck(130);
    bench.function(5);
    bench.receive([loaded(Vec::new(), true)]);
    bench.receive(news("tran", &tran_table(9)));
    bench.receive([finished()]);
    bench.function(5);
    bench.receive([loaded(Vec::new(), true), Event::Script]);
    bench.receive([Event::Output(vec!["done".to_owned()]), finished()]);
    assert!(bench.app.datasets.is_empty());
    assert_eq!(bench.app.tab, Some(Tab::Script));
}
