//! System tasks: texts, the end of the simulation, and files with the contents of a memory.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::scope::{Role, ScopeId};
use super::{Elaborator, Routine};
use crate::bits::Bits;
use crate::design::{Contents, Format, Message, Op, Piece, Shown, Style};
use crate::number::{Literal, parse};
use crate::problem::Checked;
use crate::tree::{Expr, ExprKind, Word};

/// The greatest width that a format can ask for.
const WIDEST_FIELD: usize = 1000;

impl Elaborator<'_> {
    pub(super) fn system_task(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Option<Expr>],
        place: Place,
    ) -> Checked<()> {
        let op = match &*word.text {
            "$finish" | "$stop" => {
                if self.routine == Some(Routine::Function) {
                    let message = format!("a function cannot have `{}`", word.text);
                    return Err(Problem::error(code::NOT_HERE, place, message).into());
                }
                Op::Finish
            }
            "$readmemh" => Op::Load(Arc::new(self.contents(scope, word, 'h', arguments)?)),
            "$readmemb" => Op::Load(Arc::new(self.contents(scope, word, 'b', arguments)?)),
            "$dumpfile" | "$dumpvars" | "$dumpon" | "$dumpoff" | "$dumpall" | "$dumpflush" => {
                self.warn(place, format!("`{}` has no effect, as no file is written", word.text));
                return Ok(());
            }
            name => {
                let Some((kind, base)) = display(name) else {
                    return Err(Problem::unsupported(word.place, format!("`{name}`")).into());
                };
                let mut pieces = Vec::new();
                self.pieces(scope, base, arguments, &mut pieces)?;
                let (ends_line, waits) = (kind != "$write", kind == "$strobe");
                Op::Display(Arc::new(Message { pieces, ends_line, waits }))
            }
        };
        self.count(1, place)?;
        self.code.push(op, place);
        Ok(())
    }

    fn pieces(
        &mut self,
        scope: ScopeId,
        base: Style,
        arguments: &[Option<Expr>],
        pieces: &mut Vec<Piece>,
    ) -> Checked<()> {
        let mut rest = arguments.iter();
        while let Some(argument) = rest.next() {
            let Some(expr) = argument else {
                pieces.push(Piece::Text(" ".to_owned()));
                continue;
            };
            if let ExprKind::Text(text) = &expr.kind {
                self.formatted(scope, text, expr.place, &mut rest, pieces)?;
                continue;
            }
            let shown = self.shown(scope, expr)?;
            let style = if matches!(shown, Shown::Vector(_)) { base } else { Style::Real(' ') };
            pieces.push(Piece::Value(shown, Format::plain(style)));
        }
        Ok(())
    }

    fn shown(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Shown> {
        if let ExprKind::System(word, _) = &expr.kind
            && &*word.text == "$realtime"
        {
            return Ok(Shown::RealTime(self.unit(scope)));
        }
        if self.size(scope, expr)?.is_real {
            return self.real_constant(scope, expr).map(Shown::Real);
        }
        self.alone(scope, expr).map(Shown::Vector)
    }

    /// Splits a text at its percent signs, and takes an argument for each.
    fn formatted<'e>(
        &mut self,
        scope: ScopeId,
        text: &str,
        place: Place,
        arguments: &mut impl Iterator<Item = &'e Option<Expr>>,
        pieces: &mut Vec<Piece>,
    ) -> Checked<()> {
        let mut parts = text.split('%');
        self.count_text(text.len(), place)?;
        pieces.push(Piece::Text(parts.next().unwrap_or_default().to_owned()));
        while let Some(part) = parts.next() {
            if part.is_empty()
                && let Some(more) = parts.next()
            {
                // Two percent signs are one, and the text after them goes on.
                pieces.push(Piece::Text(format!("%{more}")));
                continue;
            }
            let Some((format, letter, rest)) = Format::read(part) else {
                let message = "the text has a percent sign without a known format";
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message)
                    .with_help("write `%%` for a percent sign")
                    .into());
            };
            if letter == 'm' {
                self.count_text(self.scope(scope).path.len(), place)?;
                pieces.push(Piece::Text(format!("{}{rest}", self.scope(scope).path)));
                continue;
            }
            let Some(style) = self.style(scope, letter) else {
                return Err(Problem::unsupported(place, format!("the format `%{letter}`")).into());
            };
            let Some(Some(argument)) = arguments.next() else {
                let message = format!("there is no argument for `%{letter}`");
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
            };
            let shown = self.shown(scope, argument)?;
            pieces.push(Piece::Value(shown, Format { style, ..format }));
            pieces.push(Piece::Text(rest.to_owned()));
        }
        Ok(())
    }

    fn style(&self, scope: ScopeId, letter: char) -> Option<Style> {
        Some(match letter {
            'd' => Style::Decimal,
            'b' => Style::Binary,
            'o' => Style::Octal,
            'h' | 'x' => Style::Hexadecimal,
            'c' => Style::Character,
            's' => Style::Text,
            't' => Style::Time(self.unit(scope)),
            'e'..='g' => Style::Real(letter),
            _ => return None,
        })
    }

    /// The words of a file for `$readmemh` and `$readmemb`. It is read when the model is loaded.
    fn contents(
        &mut self,
        scope: ScopeId,
        task: &Word,
        base: char,
        arguments: &[Option<Expr>],
    ) -> Checked<Contents> {
        let wrong = |message: &str| -> Box<Problem> {
            let message = format!("`{}` {message}", task.text);
            Problem::error(code::BAD_ARGUMENTS, task.place, message).into()
        };
        let (file, memory, range) = match arguments {
            [Some(file), Some(memory), range @ ..] if range.len() <= 2 => (file, memory, range),
            _ => return Err(wrong("takes a file, a memory, and perhaps two addresses")),
        };
        let ExprKind::Text(name) = &file.kind else {
            return Err(wrong("needs the name of the file as a text"));
        };
        let ExprKind::Name(word, choices) = &memory.kind else {
            return Err(wrong("needs the name of a memory"));
        };
        let view = self.view(scope, word)?;
        let [array] = view.arrays[..] else {
            return Err(wrong("needs a memory with one range of addresses"));
        };
        if view.role != Role::Variable || !choices.is_empty() {
            return Err(wrong("needs a whole memory of variables"));
        }
        let mut ends = [array.left.min(array.right), array.left.max(array.right)];
        for (end, given) in ends.iter_mut().zip(range) {
            if let Some(given) = given {
                *end = self.whole_constant(scope, given)?;
            }
        }
        let text = self.read_file(name, file.place)?;
        let mut address = ends[0];
        let mut found = Vec::new();
        let text = without_comments(&text);
        for word in words(&text, base, view.width()) {
            let word = word.map_err(|message| {
                let message = format!("the file `{name}`: {message}");
                Problem::error(code::BAD_INCLUDE, file.place, message)
            })?;
            self.count(1 + view.width() as usize / 256, task.place)?;
            match word {
                Entry::Address(next) => address = next,
                Entry::Word(bits) => {
                    let (low, high) = (array.left.min(array.right), array.left.max(array.right));
                    if !(low..=high).contains(&address) || address > ends[1] {
                        let message = format!("the file `{name}` has a word for address {address}");
                        let message = format!("{message}, which is outside of the memory");
                        return Err(Problem::error(code::BAD_INCLUDE, file.place, message).into());
                    }
                    let index = address.abs_diff(array.left) as u32;
                    found.push((view.start + index * view.width(), bits));
                    address += 1;
                }
            }
        }
        Ok(Contents { signal: view.signal, words: found })
    }

    fn read_file(&mut self, name: &str, place: Place) -> Checked<String> {
        let wrong = |message: String| Problem::error(code::BAD_INCLUDE, place, message).into();
        match self.around.files.read(name, self.around.name) {
            Ok(Some(file)) => Ok(file.text),
            Ok(None) => Err(wrong(format!("there is no file `{name}`"))),
            Err(message) => Err(wrong(message)),
        }
    }
}

/// The task without the letter for its base, and that base.
fn display(name: &str) -> Option<(&str, Style)> {
    let is_known = |name: &str| matches!(name, "$display" | "$write" | "$strobe");
    if is_known(name) {
        return Some((name, Style::Decimal));
    }
    let (kind, base) = name.split_at_checked(name.len().checked_sub(1)?)?;
    let base = match base {
        "b" => Style::Binary,
        "o" => Style::Octal,
        "h" => Style::Hexadecimal,
        _ => return None,
    };
    is_known(kind).then_some((kind, base))
}

impl Format {
    pub(crate) const fn plain(style: Style) -> Self {
        Self { style, width: None, digits: None, is_left: false, fills_with_zeros: false }
    }

    /// Reads what follows a percent sign: the format, its letter and the text behind it.
    fn read(text: &str) -> Option<(Self, char, &str)> {
        let mut format = Self::plain(Style::Decimal);
        let after = text.trim_start_matches('-');
        format.is_left = after.len() < text.len();
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (width, mut rest) = after.split_at(digits);
        format.fills_with_zeros = width.starts_with('0') && width.len() > 1;
        if !width.is_empty() {
            format.width = Some(width.parse().ok().filter(|width| *width <= WIDEST_FIELD)?);
        }
        if let Some(after) = rest.strip_prefix('.') {
            let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            format.digits = Some(after[..digits].parse().ok().filter(|digits| *digits <= 100)?);
            rest = &after[digits..];
        }
        let letter = rest.chars().next()?;
        Some((format, letter.to_ascii_lowercase(), &rest[letter.len_utf8()..]))
    }
}

enum Entry {
    Address(i64),
    Word(Bits),
}

/// Reads the words of a memory file without its comments: numbers, and addresses after `@`.
fn words(text: &str, base: char, width: u32) -> impl Iterator<Item = Result<Entry, String>> + '_ {
    let read = move |word: &str| match word.strip_prefix('@') {
        Some(address) => i64::from_str_radix(&address.replace('_', ""), 16)
            .map(Entry::Address)
            .map_err(|_| format!("`{word}` is not an address")),
        None => match parse(&format!("{width}'{base}{word}")) {
            Ok(Literal::Vector { bits, .. }) => Ok(Entry::Word(bits)),
            _ => Err(format!("`{word}` is not a number")),
        },
    };
    text.split_ascii_whitespace().map(read)
}

fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('/') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else {
            out.push('/');
            1
        };
        rest = &rest[end..];
        out.push(' ');
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_has_flags_a_width_and_a_letter() {
        let (format, letter, rest) = Format::read("-08.3f V").unwrap();
        assert_eq!((format.width, format.digits, letter, rest), (Some(8), Some(3), 'f', " V"));
        assert!(format.is_left && format.fills_with_zeros);
        assert_eq!(Format::read("0d").unwrap().0.width, Some(0));
        assert!(Format::read("99999d").is_none());
        assert!(Format::read("5").is_none());
    }

    #[test]
    fn files_have_words_addresses_and_comments() {
        let text = "// first\n0f x_1 /* two\nlines */ @10 3";
        let read = |text: &str, base| {
            words(&without_comments(text), base, 8).collect::<Result<Vec<Entry>, String>>()
        };
        let list = read(text, 'h').unwrap();
        assert_eq!(list.len(), 4);
        assert!(matches!(list[2], Entry::Address(16)));
        assert!(matches!(&list[0], Entry::Word(bits) if bits.to_u64() == Some(15)));
        assert!(read("0g", 'h').is_err());
        assert!(read("2", 'b').is_err());
    }
}
