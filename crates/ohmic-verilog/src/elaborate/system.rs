//! System tasks: texts, the end of the simulation, and files with the contents of a memory.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::effect::is_effect;
use super::scope::{Role, Scope, ScopeId, View};
use super::{Elaborator, Routine};
use crate::bits::Bits;
use crate::design::{Contents, Format, Message, Op, Piece, Shown, Style, TimeFormat, Watch};
use crate::number::{Literal, parse};
use crate::problem::Checked;
use crate::tree::{Expr, ExprKind, Moment, Word};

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
                if self.routine.is_some_and(Routine::is_in_function) {
                    let message = format!("a function cannot have `{}`", word.text);
                    return Err(Problem::error(code::NOT_HERE, place, message).into());
                }
                Op::Finish
            }
            "$exit" if arguments.is_empty() => self.exit(place)?,
            "$readmemh" => Op::Load(Arc::new(self.contents(scope, word, 'h', arguments)?)),
            "$readmemb" => Op::Load(Arc::new(self.contents(scope, word, 'b', arguments)?)),
            "$writememh" => {
                Op::Store(Arc::new(self.listing(scope, word, Style::Hexadecimal, arguments)?))
            }
            "$writememb" => {
                Op::Store(Arc::new(self.listing(scope, word, Style::Binary, arguments)?))
            }
            "$monitoron" | "$monitoroff" if arguments.is_empty() => {
                Op::MonitorSwitch(&*word.text == "$monitoron")
            }
            "$timeformat" => Op::TimeFormat(Arc::new(self.time_format(scope, word, arguments)?)),
            "$printtimescale" => self.time_scale(scope, word, arguments)?,
            "$fclose" => match arguments {
                [Some(file)] => Op::Close(self.alone(scope, file)?),
                _ => return Err(wrong_arguments(word, "takes the number of a file")),
            },
            // Everything is passed on at the end of its time anyway.
            "$fflush" if arguments.len() <= 1 => return Ok(()),
            name if name.starts_with("$dump") => Op::Dump(self.dump_task(scope, word, arguments)?),
            name if is_effect(name) => self.effect_alone(scope, word, arguments, place)?,
            _ => match self.say(scope, word, arguments, Moment::Now)? {
                Some(op) => op,
                None => self.text_task(scope, word, arguments)?,
            },
        };
        self.count(1, place)?;
        self.code.push(op, place);
        Ok(())
    }

    /// A task that writes a text: to the output, to files or into a variable.
    fn text_task(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Option<Expr>],
    ) -> Checked<Op> {
        let Some((kind, base)) = display(&word.text) else {
            return Err(Problem::unsupported(word.place, format!("`{}`", word.text)).into());
        };
        let has_first = kind.starts_with("$f") || matches!(kind, "$swrite" | "$sformat");
        let (first, rest) = match arguments.split_first() {
            _ if !has_first => (None, arguments),
            Some((Some(first), rest)) => (Some(first), rest),
            _ if kind.starts_with("$f") => {
                return Err(wrong_arguments(word, "begins with the number of a file"));
            }
            _ => return Err(wrong_arguments(word, "begins with a variable")),
        };
        let mut pieces = Vec::new();
        self.pieces(scope, base, rest, &mut pieces)?;
        let mut message = Message {
            pieces,
            ends_line: !matches!(kind, "$write" | "$fwrite"),
            waits: matches!(kind, "$strobe" | "$fstrobe"),
            to: None,
        };
        if message.waits || kind.ends_with("monitor") {
            let mut reads = Vec::new();
            message.for_each_expr(&mut |id| self.design.reads(id, &mut reads));
            self.note_event(reads, "`$strobe` or `$monitor` of", word.place);
        }
        let Some(first) = first else {
            let message = Arc::new(message);
            return Ok(match kind {
                "$monitor" => self.monitor(message),
                _ => Op::Display(message),
            });
        };
        if kind.starts_with("$s") {
            let target = Box::new(self.text_target(scope, first)?);
            return Ok(Op::Format(target, Arc::new(message)));
        }
        message.to = Some(self.alone(scope, first)?);
        let message = Arc::new(message);
        Ok(if kind == "$fmonitor" { self.monitor(message) } else { Op::Display(message) })
    }

    /// Every use of `$monitor` watches the signals in its values.
    fn monitor(&mut self, message: Arc<Message>) -> Op {
        let number = self.monitors;
        self.monitors += 1;
        let mut index = 0;
        message.for_each_expr(&mut |id| {
            let mut reads = Vec::new();
            self.design.reads(id, &mut reads);
            for signal in reads {
                self.watch(signal, Watch::Monitor(number, index));
            }
            index += 1;
        });
        Op::Monitor(message, number)
    }

    fn time_format(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Option<Expr>],
    ) -> Checked<TimeFormat> {
        let [Some(unit), Some(digits), Some(suffix), Some(width)] = arguments else {
            if arguments.is_empty() {
                let suffix = "".into();
                return Ok(TimeFormat { unit: self.exponent, digits: 0, suffix, width: 20 });
            }
            let message = "takes a power of ten, a number of digits, a text and a width";
            return Err(wrong_arguments(word, message));
        };
        let suffix: Arc<str> = self.constant_text(scope, suffix)?.into();
        self.count_text(suffix.len(), word.place)?;
        let mut number = |expr: &Expr, range: std::ops::RangeInclusive<i64>| {
            let value = self.whole_constant(scope, expr)?;
            if range.contains(&value) {
                return Ok(value);
            }
            let message = format!("this is a number from {} to {}", range.start(), range.end());
            Err(Box::new(Problem::error(code::BAD_CONSTANT, expr.place, message)))
        };
        Ok(TimeFormat {
            unit: number(unit, -15..=0)? as i32,
            digits: number(digits, 0..=30)? as usize,
            width: number(width, 0..=WIDEST_FIELD as i64)? as usize,
            suffix,
        })
    }

    pub(super) fn pieces(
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
            let style = match shown {
                Shown::Text(_) | Shown::Pattern(..) => Style::Text,
                Shown::Vector(_) if self.is_name(scope, expr)? => Style::Text,
                Shown::Vector(_) => base,
                _ => Style::Real(' '),
            };
            let width = (style == Style::Text).then_some(0);
            pieces.push(Piece::Value(shown, Format { width, ..Format::plain(style) }));
        }
        Ok(())
    }

    /// Whether an argument is the name of a member of an enumeration, which has no blanks in front.
    pub(super) fn is_name(&mut self, scope: ScopeId, expr: &Expr) -> Checked<bool> {
        let other = self.named(scope, expr)?;
        let kind = &other.as_ref().unwrap_or(expr).kind;
        Ok(matches!(kind, ExprKind::Method(_, name, _) if &*name.text == "name"))
    }

    fn shown(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Shown> {
        if self.is_text(scope, expr)? {
            return self.text(scope, expr).map(Shown::Text);
        }
        if self.size(scope, expr)?.is_real {
            return self.real(scope, expr).map(Shown::Real);
        }
        self.alone(scope, expr).map(Shown::Vector)
    }

    /// `$printtimescale`, perhaps with the name of a module or an instance.
    fn time_scale(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Option<Expr>],
    ) -> Checked<Op> {
        let shown = match arguments {
            [] => self.module_around(scope),
            [Some(Expr { kind: ExprKind::Name(name, choices), .. })] if choices.is_empty() => {
                self.instance_named(scope, &name.text).ok_or_else(|| Self::unknown_name(name))?
            }
            _ => return Err(wrong_arguments(word, "takes the name of an instance")),
        };
        let Scope { timescale, path, .. } = self.scope(shown);
        let (unit, precision) = (time_name(timescale.unit), time_name(timescale.precision));
        let text = format!("Time scale of ({path}) is {unit} / {precision}");
        self.count_text(text.len(), word.place)?;
        let pieces = vec![Piece::Text(text)];
        Ok(Op::Display(Arc::new(Message { pieces, ends_line: true, waits: false, to: None })))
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
            if letter == 'v' {
                let shown = match arguments.next() {
                    Some(Some(argument)) => self.with_strength(scope, argument)?,
                    _ => None,
                };
                let shown = shown.ok_or_else(|| {
                    let message = "`%v` shows a bit of a net at a fixed place";
                    Problem::error(code::BAD_ARGUMENTS, place, message)
                })?;
                pieces.push(Piece::Value(shown, Format { style: Style::Character, ..format }));
                pieces.push(Piece::Text(rest.to_owned()));
                continue;
            }
            let Some(style) = self.style(scope, letter) else {
                return Err(Problem::unsupported(place, format!("the format `%{letter}`")).into());
            };
            let Some(Some(argument)) = arguments.next() else {
                let message = format!("there is no argument for `%{letter}`");
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
            };
            if letter == 'p' {
                let data = self.type_of(scope, argument)?;
                let value = self.for_data(scope, argument, &data)?;
                pieces.push(Piece::Value(Shown::Pattern(value, data), format));
                pieces.push(Piece::Text(rest.to_owned()));
                continue;
            }
            let shown = self.shown(scope, argument)?;
            if matches!(shown, Shown::Text(_)) && style != Style::Text {
                let message = format!("`%{letter}` cannot write a string, and `%s` can");
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
            }
            let is_short =
                style == Style::Text && format.width.is_none() && self.is_name(scope, argument)?;
            let width = if is_short { Some(0) } else { format.width };
            pieces.push(Piece::Value(shown, Format { style, width, ..format }));
            pieces.push(Piece::Text(rest.to_owned()));
        }
        Ok(())
    }

    fn with_strength(&mut self, scope: ScopeId, argument: &Expr) -> Checked<Option<Shown>> {
        let value = self.alone(scope, argument)?;
        Ok(self.bit_at(value).map(|(signal, bit)| Shown::Strength(signal, bit)))
    }

    fn style(&self, scope: ScopeId, letter: char) -> Option<Style> {
        Some(match letter {
            'd' => Style::Decimal,
            'b' => Style::Binary,
            'o' => Style::Octal,
            'h' | 'x' => Style::Hexadecimal,
            'c' => Style::Character,
            's' | 'p' => Style::Text,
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
        let (file, view, range) = self.memory_of(scope, task, arguments)?;
        let array = view.arrays[0];
        let name = &self.constant_text(scope, file)?;
        let mut ends = [array.left.min(array.right), array.left.max(array.right)];
        for (end, given) in ends.iter_mut().zip(range) {
            if let Some(given) = given {
                *end = self.whole_constant(scope, given)?;
            }
        }
        let text = self.read_file(name, file.place)?;
        // The second address can be below the first one.
        let step = if ends[0] <= ends[1] { 1 } else { -1 };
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
                    let settles = view.data.as_ref().is_some_and(|data| data.settles());
                    let bits = if settles { bits.settled() } else { bits };
                    let (low, high) = (array.left.min(array.right), array.left.max(array.right));
                    if !(low..=high).contains(&address) || (address - ends[1]) * step > 0 {
                        let message = format!("the file `{name}` has a word for address {address}");
                        let message = format!("{message}, which is outside of the memory");
                        return Err(Problem::error(code::BAD_INCLUDE, file.place, message).into());
                    }
                    let index = address.abs_diff(array.left) as u32;
                    found.push((view.start + index * view.width(), bits));
                    address += step;
                }
            }
        }
        Ok(Contents { signal: view.signal, words: found })
    }

    /// The file, the memory and the addresses of a task that copies between them.
    pub(super) fn memory_of<'e>(
        &mut self,
        scope: ScopeId,
        task: &Word,
        arguments: &'e [Option<Expr>],
    ) -> Checked<(&'e Expr, View, &'e [Option<Expr>])> {
        let (file, memory, range) = match arguments {
            [Some(file), Some(memory), range @ ..] if range.len() <= 2 => (file, memory, range),
            _ => {
                let message = "takes a file, a memory, and perhaps two addresses";
                return Err(wrong_arguments(task, message));
            }
        };
        let other = self.named(scope, memory)?;
        let memory = other.as_ref().unwrap_or(memory);
        let ExprKind::Name(word, choices) = &memory.kind else {
            return Err(wrong_arguments(task, "needs the name of a memory"));
        };
        let view = self.view(scope, word)?;
        if view.arrays.len() != 1 {
            return Err(wrong_arguments(task, "needs a memory with one range of addresses"));
        }
        if view.role != Role::Variable || !choices.is_empty() {
            return Err(wrong_arguments(task, "needs a whole memory of variables"));
        }
        Ok((file, view, range))
    }

    fn read_file(&self, name: &str, place: Place) -> Checked<String> {
        self.found_file(name, place)?.ok_or_else(|| {
            let message = format!("there is no file `{name}`");
            Problem::error(code::BAD_INCLUDE, place, message).into()
        })
    }

    /// The text of a file, if there is one with this name.
    pub(super) fn found_file(&self, name: &str, place: Place) -> Checked<Option<String>> {
        match self.around.files.read(name, self.around.name) {
            Ok(file) => Ok(file.map(|file| file.text)),
            Err(message) => Err(Problem::error(code::BAD_INCLUDE, place, message).into()),
        }
    }
}

fn wrong_arguments(task: &Word, message: &str) -> Box<Problem> {
    let message = format!("`{}` {message}", task.text);
    Problem::error(code::BAD_ARGUMENTS, task.place, message).into()
}

/// A power of ten of a second, such as `100ps`.
fn time_name(power: i32) -> String {
    let units = ["s", "ms", "us", "ns", "ps", "fs"];
    let below = power.unsigned_abs().div_ceil(3) as usize;
    let count = 10_u32.pow((below as i32 * 3 + power).unsigned_abs());
    format!("{count}{}", units.get(below).unwrap_or(&"s"))
}

/// The task without the letter for its base, and that base.
fn display(name: &str) -> Option<(&str, Style)> {
    let is_known = |name: &str| {
        matches!(
            name,
            "$display"
                | "$write"
                | "$strobe"
                | "$monitor"
                | "$swrite"
                | "$fdisplay"
                | "$fwrite"
                | "$fstrobe"
                | "$fmonitor"
        )
    };
    if name == "$sformat" {
        return Some((name, Style::Decimal));
    }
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
