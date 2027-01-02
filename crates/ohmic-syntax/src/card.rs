//! Splits source text into cards: statements with their continuation lines
//! joined and comments removed.

use std::ops::Range;

use ohmic_base::{Diagnostic, Dialect, SourceId, Span};

use crate::code;

/// One statement as text, which remembers where every byte came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    text: String,
    source: SourceId,
    dialect: Dialect,
    /// Start of each joined piece in `text` and in the source.
    pieces: Vec<(usize, usize)>,
}

impl Card {
    /// The statement without comments, on one line.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The part of the statement before `end`.
    pub(crate) fn before(&self, end: usize) -> Self {
        let text = self.text[..end].trim_end().to_owned();
        let pieces = self.pieces.iter().filter(|piece| piece.0 <= text.len()).copied().collect();
        Self { text, pieces, ..*self }
    }

    /// The dialect that the statement is written in.
    #[must_use]
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    /// The place in the source of a byte range of [`text`](Self::text).
    #[must_use]
    pub fn span(&self, range: Range<usize>) -> Span {
        let start = self.position(range.start);
        // Mapping the last byte, not the end, keeps a range that stops at the
        // end of a line from reaching into the next one.
        let end = if range.end > range.start { self.position(range.end - 1) + 1 } else { start };
        Span::new(self.source, start as u32, end as u32)
    }

    /// The place of the whole statement.
    #[must_use]
    pub fn whole(&self) -> Span {
        self.span(0..self.text.len())
    }

    /// The place in [`text`](Self::text) of a byte of the source, if it came from there.
    #[must_use]
    pub fn offset(&self, position: u32) -> Option<usize> {
        let (index, joined, source) =
            self.pieces.iter().enumerate().rev().find_map(|(index, &(joined, source))| {
                (source <= position as usize).then_some((index, joined, source))
            })?;
        // A space joins this piece to the next one.
        let end = self.pieces.get(index + 1).map_or(self.text.len() + 1, |next| next.0);
        Some(joined + position as usize - source).filter(|&offset| offset < end)
    }

    /// The comments in and behind the lines of the statement, as written.
    /// `source` is the text that the card came from.
    #[must_use]
    pub fn comments<'a>(&self, source: &'a str) -> Vec<&'a str> {
        let mut found = Vec::new();
        for (index, &(joined, start)) in self.pieces.iter().enumerate() {
            let next = self.pieces.get(index + 1);
            let end = start + next.map_or(self.text.len(), |next| next.0 - 1) - joined;
            let until = next.map_or_else(
                || source[end..].find('\n').map_or(source.len(), |length| end + length),
                |next| next.1,
            );
            found.extend(source[end..until].lines().map(str::trim).filter(|line| {
                !line.trim_end_matches('\\').is_empty() && !line.trim_start_matches('+').is_empty()
            }));
        }
        found
    }

    /// The places in [`text`](Self::text) of the lines that were joined.
    pub(crate) fn lines(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let ends = self.pieces.iter().skip(1).map(|next| next.0 - 1);
        let starts = self.pieces.iter().map(|piece| piece.0);
        starts.zip(ends.chain([self.text.len()])).map(|(start, end)| start..end)
    }

    /// The first word in lower case, such as `.param` or `r1`.
    #[must_use]
    pub fn keyword(&self) -> String {
        first_word(&self.text).to_ascii_lowercase()
    }

    fn position(&self, offset: usize) -> usize {
        let index = self.pieces.partition_point(|piece| piece.0 <= offset).max(1) - 1;
        let (joined, source) = self.pieces[index];
        source + (offset - joined)
    }

    fn append(&mut self, content: &str, source: usize) {
        self.text.push(' ');
        self.pieces.push((self.text.len(), source));
        self.text.push_str(content);
    }
}

/// The cards of one source.
#[derive(Clone, Debug, Default)]
pub struct Cards {
    /// The title line, when the source has one.
    pub title: String,
    /// The statements in order, up to `.end`.
    pub cards: Vec<Card>,
    /// Whether the first line is the statement `.title`, as in the netlists of KiCad.
    pub starts_with_title: bool,
    /// The lines inside `.control` blocks as written, without comment lines.
    pub script: Vec<(String, Span)>,
    /// Problems found while splitting.
    pub diagnostics: Vec<Diagnostic>,
}

/// Splits `text` into cards. The first line of the main netlist is its title;
/// included files have none, so they pass `has_title` as false.
///
/// `text` must be shorter than 4 GiB, the reach of a [`Span`].
#[must_use]
pub fn split_cards(source: SourceId, text: &str, has_title: bool, dialect: Dialect) -> Cards {
    let out = Cards::default();
    let mut splitter = Splitter {
        source,
        dialect,
        out,
        script: None,
        is_skipped: false,
        end: None,
        joins: false,
        table: None,
    };
    let mut offset = 0;
    let mut lines = text.split_inclusive('\n');
    if text.starts_with('\u{feff}') {
        offset = '\u{feff}'.len_utf8();
        lines = text[offset..].split_inclusive('\n');
    }
    if has_title && let Some(line) = lines.next() {
        splitter.title(line, offset);
        offset += line.len();
    }
    for line in lines {
        splitter.line(line, offset);
        offset += line.len();
    }
    splitter.finish()
}

struct Splitter {
    source: SourceId,
    dialect: Dialect,
    out: Cards,
    /// Where the open `.control` block started.
    script: Option<Span>,
    /// Whether it has a command that only `ohmic run` runs.
    is_skipped: bool,
    /// How many cards precede `.end`.
    end: Option<usize>,
    /// Whether backslashes at the end of the last line continue it, as in HSPICE and ngspice.
    joins: bool,
    /// Where the open `.data` block of HSPICE started.
    table: Option<Span>,
}

impl Splitter {
    fn title(&mut self, line: &str, offset: usize) {
        let mut title = line.trim();
        // KiCad starts its netlists with this statement.
        if first_word(title).eq_ignore_ascii_case(".title") {
            title = title[".title".len()..].trim_start();
            self.out.starts_with_title = true;
        }
        title.clone_into(&mut self.out.title);
        if title.starts_with('.') {
            let indent = line.len() - line.trim_start().len();
            let span = self.span(offset + indent, title.len());
            let message = "the first line of a netlist is its title, so this statement is not read";
            self.out.diagnostics.push(
                Diagnostic::warning(code::TITLE_IS_STATEMENT, message, span)
                    .with_help("put a title line above it"),
            );
        }
    }

    fn line(&mut self, line: &str, offset: usize) {
        let indent = line.len() - line.trim_start().len();
        let body = line.trim();
        if body.is_empty() || body.starts_with(['*', '#']) {
            return;
        }
        let word = first_word(body);
        if let Some(start) = self.script {
            if word.eq_ignore_ascii_case(".endc") {
                self.script = None;
            } else if word.eq_ignore_ascii_case(".end") {
                self.script_without_end();
                self.end = self.end.or(Some(self.out.cards.len()));
            } else {
                // The sources of compiled models are read without running the script.
                let has_effect =
                    word.eq_ignore_ascii_case("osdi") || word.eq_ignore_ascii_case("pre_osdi");
                if !(self.is_skipped || has_effect || body.starts_with('+')) {
                    self.is_skipped = true;
                    let message =
                        "only `ohmic run` runs this `.control` script; it has no effect here";
                    let found = Diagnostic::warning(code::SCRIPT_SKIPPED, message, start);
                    self.out.diagnostics.push(found);
                }
                let span = self.span(offset + indent, body.len());
                self.out.script.push((body.to_owned(), span));
            }
            return;
        }
        let mut content = strip_comment(body, self.dialect);
        if content.is_empty() {
            return;
        }
        let continues = std::mem::take(&mut self.joins);
        let continues_below = match self.dialect {
            Dialect::Hspice => content.ends_with('\\'),
            // Two of them, as one also divides.
            Dialect::Ngspice | Dialect::NgspiceHs => content.ends_with("\\\\"),
            Dialect::Pspice | Dialect::Ltspice => false,
        };
        if continues_below {
            content = content.trim_end_matches('\\').trim_end();
            self.joins = true;
        }
        let start = offset + indent;
        if self.table.is_some() && !ends_table(content) {
            // The rows of a table need no `+`.
            let rest = content.trim_start_matches('+');
            return self.continuation(rest, start + content.len() - rest.len());
        }
        if let Some(open) = self.table.take() {
            if word.eq_ignore_ascii_case(".enddata") {
                return;
            }
            self.unclosed_table(open);
        }
        if self.dialect == Dialect::Hspice && word.eq_ignore_ascii_case(".data") {
            self.table = Some(self.span(start, word.len()));
        }
        if word.eq_ignore_ascii_case(".control") {
            self.script = Some(self.span(start, word.len()));
            self.is_skipped = false;
        } else if word.eq_ignore_ascii_case(".endc") {
            let message = "no `.control` block is open here, so this `.endc` has no effect";
            let span = self.span(start, word.len());
            self.out.diagnostics.push(Diagnostic::warning(code::STRAY_SCRIPT_END, message, span));
        } else if let Some(rest) = content.strip_prefix('+') {
            self.continuation(rest, start + 1);
        } else if continues {
            self.continuation(content, start);
        } else if word.eq_ignore_ascii_case(".end") && self.end.is_none() {
            self.end = Some(self.out.cards.len());
        } else {
            let pieces = vec![(0, start)];
            let (source, dialect) = (self.source, self.dialect);
            self.out.cards.push(Card { text: content.to_owned(), source, dialect, pieces });
        }
    }

    fn continuation(&mut self, rest: &str, start: usize) {
        let content = rest.trim_start();
        let skipped = rest.len() - content.len();
        // A continuation right after `.end` belongs to `.end`, which has no arguments.
        let after_end = self.end == Some(self.out.cards.len());
        match self.out.cards.last_mut() {
            Some(card) if !after_end => card.append(content, start + skipped),
            _ => {
                let message = "this line continues a statement, but there is none before it";
                let span = self.span(start, 1);
                self.out.diagnostics.push(Diagnostic::error(
                    code::STRAY_CONTINUATION,
                    message,
                    span,
                ));
            }
        }
    }

    fn finish(mut self) -> Cards {
        self.script_without_end();
        if let Some(open) = self.table.take() {
            self.unclosed_table(open);
        }
        if let Some(end) = self.end
            && let Some(card) = self.out.cards.get(end)
        {
            let message = "statements after `.end` are not read";
            let warning = Diagnostic::warning(code::TEXT_AFTER_END, message, card.whole());
            self.out.diagnostics.push(warning);
            self.out.cards.truncate(end);
        }
        self.out
    }

    /// A script that goes to the end of the netlist is clear enough, and ngspice runs it.
    fn script_without_end(&mut self) {
        if let Some(span) = self.script.take() {
            let message = "this `.control` block has no `.endc`; it goes to the end of the netlist";
            self.out.diagnostics.push(Diagnostic::warning(code::UNCLOSED_SCRIPT, message, span));
        }
    }

    fn unclosed_table(&mut self, span: Span) {
        let message = "this `.data` block has no `.enddata`";
        self.out.diagnostics.push(Diagnostic::error(code::UNCLOSED_TABLE, message, span));
    }

    fn span(&self, start: usize, length: usize) -> Span {
        Span::new(self.source, start as u32, (start + length) as u32)
    }
}

fn first_word(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or_default()
}

/// Whether a line inside `.data` is the next statement, and not a row that
/// starts with a number such as `.5`.
fn ends_table(line: &str) -> bool {
    line.strip_prefix('.').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// Removes a trailing `$`, `;` or `//` comment that is not inside quotes.
/// `PSpice` and `LTspice` only know `;`, and use `$` in names of nodes.
fn strip_comment(line: &str, dialect: Dialect) -> &str {
    let only_semicolon = dialect.reads_pspice_models();
    let bytes = line.as_bytes();
    // File names may contain `//`, so on these lines it needs a space before it.
    let paths = [".include", ".inc", ".incl", ".lib", ".hdl", ".osdi", ".pre_osdi"];
    let keyword = first_word(line);
    let is_any = |words: &[&str]| words.iter().any(|word| keyword.eq_ignore_ascii_case(word));
    let (is_path, has_many) = (is_any(&paths), is_any(&paths[5..]));
    let mut at = 0;
    while at < bytes.len() {
        let spaced = at == 0 || matches!(bytes[at - 1], b' ' | b'\t' | b',');
        let comment = match bytes[at] {
            b';' => true,
            // `$` is legal inside names, so it only starts a comment after a space.
            // A path can start with a variable, as in `.lib $PDK_ROOT/a.lib tt`.
            b'$' if is_path && line[keyword.len()..at].trim().is_empty() => false,
            // Any of several files may have one.
            b'$' if has_many && bytes.get(at + 1).is_some_and(|next| !b" \t".contains(next)) => {
                false
            }
            b'$' => spaced && !only_semicolon,
            b'/' if !only_semicolon => bytes.get(at + 1) == Some(&b'/') && (spaced || !is_path),
            // In PSpice an apostrophe can stand before a level, as in `'0`.
            b'\'' if dialect == Dialect::Pspice => false,
            quote @ (b'\'' | b'"') => {
                // A quote that is not closed on this line is an ordinary character.
                let rest = &bytes[at + 1..];
                at += rest.iter().position(|&byte| byte == quote).map_or(0, |length| length + 1);
                false
            }
            _ => false,
        };
        if comment {
            return line[..at].trim_end();
        }
        at += 1;
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Cards {
        split_cards(SourceId(0), text, true, Dialect::Ngspice)
    }

    fn texts(cards: &Cards) -> Vec<&str> {
        cards.cards.iter().map(Card::text).collect()
    }

    fn codes(cards: &Cards) -> Vec<&str> {
        cards.diagnostics.iter().map(|diagnostic| diagnostic.code).collect()
    }

    #[test]
    fn title_comments_and_continuations() {
        let cards = split(
            "* My title ; kept\n* note\nR1 a b\n\n* between\n  + 1k ; hey\n\
             C1 a$x 0 1p $ gone\nV1 a 0 5//gone\n.end\n",
        );
        assert_eq!(cards.title, "* My title ; kept");
        assert_eq!(texts(&cards), ["R1 a b 1k", "C1 a$x 0 1p", "V1 a 0 5"]);
        assert!(cards.diagnostics.is_empty());
    }

    #[test]
    fn quotes_protect_comment_characters() {
        assert_eq!(
            strip_comment(".include \"a;b//c.lib\" ; x", Dialect::Ngspice),
            ".include \"a;b//c.lib\""
        );
        assert_eq!(strip_comment(".include a//b.lib // x", Dialect::Ngspice), ".include a//b.lib");
        assert_eq!(strip_comment("R1 a 0 5 ; don't", Dialect::Ngspice), "R1 a 0 5");
        let with_variable = ".lib $PDK_ROOT/a.lib tt $ corner";
        assert_eq!(strip_comment(with_variable, Dialect::Ngspice), ".lib $PDK_ROOT/a.lib tt");
        let models = ".osdi $KIT/a.osdi ${KIT}/b.osdi $ models";
        let names = ".osdi $KIT/a.osdi ${KIT}/b.osdi";
        assert_eq!(strip_comment(models, Dialect::Ngspice), names);
        assert_eq!(strip_comment("R1 a 0 $ value", Dialect::Ngspice), "R1 a 0");
    }

    #[test]
    fn dialects_have_their_own_comments_and_continuations() {
        let texts = |text: &str, dialect| -> Vec<String> {
            let cards = split_cards(SourceId(0), text, true, dialect);
            assert!(cards.diagnostics.is_empty());
            cards.cards.iter().map(|card| card.text().to_owned()).collect()
        };
        let nodes = "t\nR1 a $G_DGND 1k ; note\n";
        assert_eq!(texts(nodes, Dialect::Ngspice), ["R1 a"]);
        for dialect in [Dialect::Pspice, Dialect::Ltspice] {
            assert_eq!(texts(nodes, dialect), ["R1 a $G_DGND 1k"]);
        }
        let joined = "t\n.param x='1 + \\\\\n* note\n 2' y=3 \\ $ note\n+ z=4\nR1 a 0 1\n";
        assert_eq!(texts(joined, Dialect::Hspice), [".param x='1 + 2' y=3 z=4", "R1 a 0 1"]);
        let joined = "t\nR1 a 0 \\\\\n* note\n1k\nR2 a 0 1\n";
        assert_eq!(texts(joined, Dialect::Ngspice), ["R1 a 0 1k", "R2 a 0 1"]);
    }

    #[test]
    fn the_rows_of_a_table_belong_to_one_statement() {
        let split = |text: &str| split_cards(SourceId(0), text, true, Dialect::Hspice);
        let cards = split("t\n.DATA d\n a b $ names\n .5 -1\n* note\n+ 2 3\n.EndData\nR1 a 0 1\n");
        assert_eq!(texts(&cards), [".DATA d a b .5 -1 2 3", "R1 a 0 1"]);
        assert!(cards.diagnostics.is_empty());
        for text in ["t\n.data d a\n1\n", "t\n.data d a\n1\n.op\n", "t\n.data d a\n.end\n"] {
            assert_eq!(codes(&split(text)), ["E0108"], "{text}");
        }
        assert_eq!(split("t\n.data d a\n1\n.op\n").cards.len(), 2);
    }

    #[test]
    fn spans_point_into_the_right_physical_line() {
        let text = "t\r\nR1 a\r\n+  bcd 1k\r\n";
        let cards = split(text);
        let card = &cards.cards[0];
        assert_eq!(card.text(), "R1 a bcd 1k");
        let span = card.span(5..8);
        assert_eq!(&text[span.start as usize..span.end as usize], "bcd");
        let first = card.span(3..4);
        assert_eq!(&text[first.start as usize..first.end as usize], "a");
        assert_eq!(card.whole().line_column(text), (2, 1));
    }

    #[test]
    fn a_card_knows_where_it_came_from_and_its_comments() {
        let text = "t\nR1 a ; first\n* between\n+  bcd 1k $ last\nC1 a 0 1\n";
        let cards = split(text).cards;
        let at = |word: &str| cards[0].offset(text.find(word).unwrap() as u32);
        assert_eq!((at("R1"), at("bcd"), at("1k")), (Some(0), Some(5), Some(9)));
        assert_eq!((at("t"), at("first"), at("C1")), (None, None, None));
        assert_eq!(cards[0].comments(text), ["; first", "* between", "$ last"]);
        assert!(cards[1].comments(text).is_empty());
    }

    #[test]
    fn a_continuation_needs_a_statement() {
        assert_eq!(codes(&split("t\n+ 1k\n")), ["E0101"]);
        assert_eq!(codes(&split("t\nR1 a 0 1\n.end\n+ 1k\n")), ["E0101"]);
    }

    #[test]
    fn scripts_are_reported_and_kept_apart() {
        let cards = split("t\n.control\nrun\nplot v(a)\n.ENDC\nR1 a 0 1\n");
        assert_eq!(texts(&cards), ["R1 a 0 1"]);
        assert_eq!(codes(&cards), ["W0101"]);
        let lines: Vec<&str> = cards.script.iter().map(|(line, _)| line.as_str()).collect();
        assert_eq!(lines, ["run", "plot v(a)"]);
        assert_eq!(codes(&split("t\n.control\nrun\n")), ["W0101", "W0106"]);
        let cards = split("t\n.control\nrun\n.end\nR1 a 0 1\n");
        assert_eq!(codes(&cards), ["W0101", "W0106", "W0102"]);
        assert_eq!((cards.cards.len(), cards.script.len()), (0, 1));
        assert_eq!(codes(&split("t\n.control\n.endc\n.endc\nR1 a 0 1\n")), ["W0107"]);
    }

    #[test]
    fn a_script_that_only_names_compiled_models_has_its_effect() {
        let only = ".control\n* models\npre_osdi a.osdi\n+ b.osdi\nOSDI c.osdi\n.endc\n";
        assert_eq!(codes(&split(&format!("t\n{only}"))), [""; 0]);
        let cards = split(&format!("t\n{only}.control\npre_osdi d.osdi\nop\nrun\n.endc\n"));
        assert_eq!((codes(&cards), cards.script.len()), (vec!["W0101"], 6));
    }

    #[test]
    fn text_after_end_is_reported() {
        let cards = split("t\nR1 a 0 1\n.END\n* fine\nR2 a 0 1\n");
        assert_eq!((texts(&cards), codes(&cards)), (vec!["R1 a 0 1"], vec!["W0102"]));
    }

    #[test]
    fn a_statement_in_the_title_line_is_suspicious() {
        assert_eq!(codes(&split(".param a=1\nR1 a 0 1\n")), ["W0103"]);
        assert!(split("").cards.is_empty());
        assert_eq!(split("\u{feff}title\nR1").title, "title");
        let first = split(".title KiCad schematic\nR1");
        assert_eq!((first.title.as_str(), first.diagnostics.len()), ("KiCad schematic", 0));
    }
}
