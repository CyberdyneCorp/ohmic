//! Messages in the style of a compiler: file, line, source text and caret.

use std::fmt::Write as _;
use std::io::IsTerminal;

use ohmic_base::{Diagnostic, Severity};
use ohmic_session::SourceFile;

/// Whether messages on standard error may use colour: only on a terminal, and
/// not when `NO_COLOR` is set to anything but an empty text (no-color.org).
pub(crate) fn use_color() -> bool {
    std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
}

/// Terminal styles, all empty when colour is off.
struct Style {
    severity: &'static str,
    frame: &'static str,
    bold: &'static str,
    reset: &'static str,
}

impl Style {
    const fn new(severity: Severity, color: bool) -> Self {
        if !color {
            return Self { severity: "", frame: "", bold: "", reset: "" };
        }
        let severity = match severity {
            Severity::Error => "\x1b[1;31m",
            Severity::Warning => "\x1b[1;33m",
        };
        Self { severity, frame: "\x1b[1;34m", bold: "\x1b[1m", reset: "\x1b[0m" }
    }
}

const fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}

/// Formats one message that has no place in a source, ending in a newline.
pub(crate) fn plain(severity: Severity, message: &str, color: bool) -> String {
    let Style { severity: start, bold, reset, .. } = Style::new(severity, color);
    let name = severity_name(severity);
    format!("{start}{name}{reset}{bold}: {}{reset}\n", printable(message))
}

/// Formats a diagnostic with the source line it points at, ending in a newline.
pub(crate) fn render(diagnostic: &Diagnostic, sources: &[SourceFile], color: bool) -> String {
    let Diagnostic { severity, code, message, span, help } = diagnostic;
    let Style { severity: start, frame, bold, reset } = Style::new(*severity, color);
    let name = severity_name(*severity);
    let mut out = format!("{start}{name}[{code}]{reset}{bold}: {}{reset}\n", printable(message));
    let mut margin = String::from(" ");
    // Writing to a string cannot fail, so the results are ignored below.
    if let Some(source) = sources.get(span.source.0 as usize) {
        let (line, column) = span.line_column(&source.text);
        let text = source.text.split('\n').nth(line - 1).unwrap_or("").trim_end_matches('\r');
        let number = line.to_string();
        margin = " ".repeat(number.len());
        let path = printable(&source.path.display().to_string());
        let _ = writeln!(out, "{margin}{frame}-->{reset} {path}:{line}:{column}");
        let _ = writeln!(out, "{margin} {frame}|{reset}");
        let _ = writeln!(out, "{frame}{number} |{reset} {}", printable(text));
        let before = text.chars().take(column - 1).map(printable_char).map(blank);
        let padding: String = before.collect();
        let carets = "^".repeat(caret_width(diagnostic, text, column));
        let _ = writeln!(out, "{margin} {frame}|{reset} {padding}{start}{carets}{reset}");
    }
    if let Some(help) = help {
        let _ = writeln!(out, "{margin} {frame}={reset} {bold}help{reset}: {}", printable(help));
    }
    out
}

/// Characters to underline: the span, cut at the end of its first line, and
/// at least one so that a missing item at the end of a line is still marked.
fn caret_width(diagnostic: &Diagnostic, line: &str, column: usize) -> usize {
    let bytes = diagnostic.span.end.saturating_sub(diagnostic.span.start) as usize;
    let rest = line.char_indices().skip(column - 1);
    let first = rest.clone().next().map_or(0, |(at, _)| at);
    rest.take_while(|(at, _)| at - first < bytes).count().max(1)
}

/// Keeps tabs, so that a caret below lines up however wide the terminal draws them.
const fn blank(c: char) -> char {
    if c == '\t' { '\t' } else { ' ' }
}

/// Replaces control characters, which could otherwise change the terminal.
fn printable(text: &str) -> String {
    text.chars().map(printable_char).collect()
}

fn printable_char(c: char) -> char {
    if c.is_control() && c != '\t' { char::REPLACEMENT_CHARACTER } else { c }
}

#[cfg(test)]
mod tests {
    use ohmic_base::{SourceId, Span};

    use super::*;

    fn sources(text: &str) -> Vec<SourceFile> {
        vec![SourceFile { path: "deck.cir".into(), text: text.to_owned() }]
    }

    fn at(text: &str, needle: &str) -> Span {
        let start = text.find(needle).unwrap() as u32;
        Span::new(SourceId(0), start, start + needle.len() as u32)
    }

    #[test]
    fn shows_the_line_and_underlines_the_span() {
        let text = "title\nR1 é out 1kk5\n.end\n";
        let error = Diagnostic::error("E0001", "`1kk5` is not a number", at(text, "1kk5"))
            .with_help("write 1.5k");
        assert_eq!(
            render(&error, &sources(text), false),
            "error[E0001]: `1kk5` is not a number\n \
             --> deck.cir:2:10\n  \
             |\n\
             2 | R1 é out 1kk5\n  \
             |          ^^^^\n  \
             = help: write 1.5k\n"
        );
    }

    #[test]
    fn carets_line_up_after_tabs_and_wide_line_numbers() {
        let text = format!("{}\tR1\tx\r\n", "*\n".repeat(99));
        let warning = Diagnostic::warning("W1", "m", at(&text, "x"));
        let shown = render(&warning, &sources(&text), false);
        assert!(shown.contains("\n100 | \tR1\tx\n    | \t  \t^\n"), "{shown}");
        assert!(shown.contains("\n   --> deck.cir:100:5\n"), "{shown}");
    }

    #[test]
    fn odd_spans_do_not_panic() {
        let text = "ab\ncd";
        for (start, end) in [(5, 5), (99, 100), (1, 5), (4, 2), (2, 3)] {
            let error = Diagnostic::error("E1", "m", Span::new(SourceId(0), start, end));
            assert!(render(&error, &sources(text), false).contains('^'));
        }
        let elsewhere = Diagnostic::error("E1", "m", Span::new(SourceId(7), 0, 1)).with_help("h");
        assert_eq!(render(&elsewhere, &sources(text), false), "error[E1]: m\n  = help: h\n");
    }

    #[test]
    fn colour_is_optional_and_source_text_cannot_add_any() {
        let text = "R1 \x1b[31mred";
        let error = Diagnostic::error("E1", "bad \x1b[0m", at(text, "red"));
        assert!(!render(&error, &sources(text), false).contains('\x1b'));
        let coloured = render(&error, &sources(text), true);
        assert!(coloured.starts_with("\x1b[1;31merror[E1]\x1b[0m"));
        assert!(!coloured.contains("\x1b[31m"));
    }
}
