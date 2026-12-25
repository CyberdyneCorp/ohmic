use super::*;

fn open(text: &str) -> Buffer {
    Buffer::new(Some("rc.cir".into()), Some(text.to_owned()))
}

fn typed(buffer: &mut Buffer, text: &str) {
    for character in text.chars() {
        let key =
            if character == '\n' { KeySymbol::Enter } else { KeySymbol::Character(character) };
        buffer.input(&InteractionInput::key(key)).unwrap();
    }
}

#[test]
fn a_word_is_undone_in_one_go() {
    let mut buffer = open("");
    typed(&mut buffer, "R1 in out\nC1");
    for expected in ["R1 in out\n", "R1 in out", "R1 in ", "R1 ", ""] {
        buffer.travel(true).unwrap();
        assert_eq!(buffer.text(), expected);
    }
    assert!(buffer.travel(true).is_err());
    for _ in 0..5 {
        buffer.travel(false).unwrap();
    }
    assert_eq!(buffer.text(), "R1 in out\nC1");
    assert_eq!(buffer.cursor(), buffer.text().len());
    assert!(buffer.travel(false).is_err());
}

#[test]
fn more_can_be_undone_than_the_editor_of_termite_remembers() {
    let mut buffer = open("");
    typed(&mut buffer, &"x ".repeat(300));
    for _ in 0..300 {
        buffer.travel(true).unwrap();
    }
    assert_eq!(buffer.text(), "");
}

#[test]
fn undo_gives_a_replaced_selection_back() {
    let mut buffer = open("R1 in out 1k\n");
    buffer.place(3, false);
    buffer.place(5, true);
    typed(&mut buffer, "a");
    assert_eq!(buffer.text(), "R1 a out 1k\n");
    buffer.travel(true).unwrap();
    assert_eq!((buffer.text(), buffer.selection()), ("R1 in out 1k\n", 3..5));
}

#[test]
fn the_caret_goes_to_any_byte_and_selects_on_the_way() {
    let text = "title\n\tR1 é 0 日本\n\nlast";
    let mut buffer = open(text);
    for (offset, _) in text.char_indices().chain([(text.len(), ' ')]) {
        buffer.place(offset, false);
        assert_eq!((buffer.cursor(), buffer.selection()), (offset, offset..offset));
        buffer.place(8, true);
        assert_eq!(buffer.selection(), offset.min(8)..offset.max(8));
    }
    assert_eq!(buffer.line_at(text.len()), (4, text.len() - 4));
}

#[test]
fn cut_text_can_be_pasted() {
    let mut buffer = open("R1 in out 1k\n");
    assert_eq!(buffer.copy(false), None);
    assert!(buffer.paste().is_err());
    buffer.place(12, true);
    assert_eq!(buffer.copy(true).as_deref(), Some("R1 in out 1k"));
    assert_eq!(buffer.text(), "\n");
    buffer.paste().unwrap();
    buffer.paste().unwrap();
    assert_eq!(buffer.text(), "R1 in out 1kR1 in out 1k\n");
}

#[test]
fn line_ends_are_kept() {
    let mut buffer = open("a\r\nb\r\n");
    assert!(!buffer.is_modified());
    typed(&mut buffer, "c\n");
    let text = buffer.text_to_save();
    assert_eq!(text, "c\r\na\r\nb\r\n");
    buffer.saved("rc.cir".into(), text.clone());
    assert!(!buffer.is_modified());
    assert_eq!(buffer.file_changed(Some(text)), Change::None);
}

#[test]
fn a_file_that_vanishes_for_a_moment_is_no_edit() {
    let mut buffer = open("one\n");
    assert_eq!(buffer.file_changed(None), Change::None);
    assert!(buffer.is_gone() && buffer.is_modified());
    assert_eq!(buffer.file_changed(Some("two\n".to_owned())), Change::Adopted);
    assert_eq!((buffer.text(), buffer.is_modified()), ("two\n", false));
    buffer.file_changed(None);
    assert_eq!(buffer.file_changed(Some("two\n".to_owned())), Change::None);
    assert!(!buffer.is_gone() && !buffer.is_modified());
}

#[test]
fn a_conflict_ends_when_the_file_returns_to_what_it_was() {
    let mut buffer = open("one\n");
    typed(&mut buffer, "x");
    assert_eq!(buffer.file_changed(Some("two\n".to_owned())), Change::Conflict);
    assert_eq!(buffer.text(), "xone\n");
    assert_eq!(buffer.file_changed(Some("one\n".to_owned())), Change::None);
    assert_eq!(buffer.disk.conflict, None);
    // Someone else wrote just what stands here.
    assert_eq!(buffer.file_changed(Some("xone\n".to_owned())), Change::Adopted);
    assert!(!buffer.is_modified());
}
