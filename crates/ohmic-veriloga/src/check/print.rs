//! Formats of `$strobe` and similar tasks.

use super::Checker;
use crate::form::{Piece, Type};
use crate::print::{Format, Style, WIDEST};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::tree::{NodeId, NodeKind};

impl Checker<'_> {
    /// The parts of a text from the arguments of a task. Every text that is written
    /// there is a format for the values after it.
    pub(super) fn pieces(&mut self, arguments: &[Option<NodeId>]) -> Checked<Vec<Piece>> {
        let mut pieces = Vec::new();
        let mut arguments = arguments.iter();
        while let Some(argument) = arguments.next() {
            let Some(id) = argument else {
                pieces.push(Piece::Text(" ".to_owned()));
                continue;
            };
            let node = self.tree.node(*id);
            if let NodeKind::Text(text) = node.kind {
                let format = self.names.text(text);
                self.format(format, node.place, &mut arguments, &mut pieces)?;
                continue;
            }
            let value = self.expression(*id)?;
            let style = match self.type_of(value) {
                Type::Real => Style::General,
                Type::Integer => Style::Decimal,
                Type::Text => Style::Text,
            };
            pieces.push(Piece::Value(value, Format::plain(style)));
        }
        Ok(pieces)
    }

    fn format(
        &mut self,
        format: &str,
        place: Place,
        arguments: &mut std::slice::Iter<'_, Option<NodeId>>,
        pieces: &mut Vec<Piece>,
    ) -> Checked<()> {
        let mut rest = format;
        while let Some(at) = rest.find('%') {
            if at > 0 {
                pieces.push(Piece::Text(rest[..at].to_owned()));
            }
            let (format, letter, after) = directive(&rest[at + 1..]);
            rest = after;
            let style = match letter {
                Some('%') => {
                    pieces.push(Piece::Text("%".to_owned()));
                    continue;
                }
                Some('m') => {
                    pieces.push(Piece::InstanceName);
                    pieces.extend(self.inner_path().map(|path| Piece::Text(format!(".{path}"))));
                    continue;
                }
                Some('l') => {
                    pieces.push(Piece::ModuleName);
                    continue;
                }
                letter => letter.and_then(style),
            };
            let Some(style) = style else {
                let message = "this text has a `%` without a known letter after it";
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message)
                    .with_help(
                        "known are b, c, d, e, f, g, h, l, m, o, r and s; write `%%` for `%`",
                    )
                    .into());
            };
            let Some(Some(value)) = arguments.next() else {
                let message = "the text asks for more values than there are";
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
            };
            let value = self.expression(*value)?;
            if (self.type_of(value) == Type::Text) != (style == Style::Text) {
                let place = self.module.expr(value).place;
                let message = "`%s` is for texts, and all other formats are for numbers";
                return Err(Problem::error(code::WRONG_TYPE, place, message).into());
            }
            pieces.push(Piece::Value(value, Format { style, ..format }));
        }
        if !rest.is_empty() {
            pieces.push(Piece::Text(rest.to_owned()));
        }
        Ok(())
    }

    /// The path of the present instance inside the module, such as `x1.x2`.
    fn inner_path(&self) -> Option<&str> {
        let owner = self.names.text(self.owner?);
        // A number may follow, see [`PART`](crate::PART).
        let path = owner.split_once(" #").map_or(owner, |(path, _)| path);
        (!path.is_empty()).then_some(path)
    }
}

/// Reads what follows a `%`: flags, width and precision, then the letter in lower
/// case, and what is left of the text.
fn directive(text: &str) -> (Format, Option<char>, &str) {
    let body = text.trim_start_matches(['-', '+', ' ', '0']);
    let flags = &text[..text.len() - body.len()];
    let number = |text: &str| -> (Option<usize>, usize) {
        let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        (text[..digits].parse().ok().map(|value: usize| value.min(WIDEST)), digits)
    };
    let (width, used) = number(body);
    let mut rest = &body[used..];
    let mut precision = None;
    if let Some(after) = rest.strip_prefix('.') {
        let (found, used) = number(after);
        precision = Some(found.unwrap_or(0));
        rest = &after[used..];
    }
    let is_left = flags.contains('-');
    let format = Format {
        is_left,
        sign: ['+', ' '].into_iter().find(|sign| flags.contains(*sign)),
        is_zero_filled: flags.contains('0') && !is_left,
        width: width.unwrap_or(0),
        precision,
        ..Format::plain(Style::General)
    };
    let mut letters = rest.chars();
    let letter = letters.next().map(|letter| letter.to_ascii_lowercase());
    (format, letter, letters.as_str())
}

const fn style(letter: char) -> Option<Style> {
    Some(match letter {
        'd' => Style::Decimal,
        'h' | 'x' => Style::Hexadecimal,
        'o' => Style::Octal,
        'b' => Style::Binary,
        'c' => Style::Character,
        'e' => Style::Exponent,
        'f' => Style::Fixed,
        'g' => Style::General,
        'r' => Style::Engineering,
        's' => Style::Text,
        _ => return None,
    })
}
