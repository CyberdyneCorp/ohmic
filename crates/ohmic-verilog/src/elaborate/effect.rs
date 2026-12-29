//! System functions that do more than to calculate: random numbers, and reading files.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::{Role, ScopeId};
use crate::bits::Bits;
use crate::design::{
    Effect, ExprId, Fill, Listing, Node, Op, OpenMode, ScanKind, ScanPiece, Scanned, SignalId,
    Style, Target,
};
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::random::Distribution;
use crate::tree::{Expr, ExprKind, Word};

/// The greatest width that a format for reading can have.
const WIDEST_FIELD: usize = 1 << 16;

/// Whether a system function does more than to calculate. All of these give 32 bits with a sign.
pub(super) fn is_effect(name: &str) -> bool {
    let is_about_files = matches!(
        name,
        "$fopen"
            | "$fgetc"
            | "$ungetc"
            | "$fgets"
            | "$fscanf"
            | "$sscanf"
            | "$feof"
            | "$ftell"
            | "$fseek"
            | "$rewind"
            | "$ferror"
    );
    is_about_files || is_urandom(name) || Distribution::of(name).is_some()
}

/// The random numbers of SystemVerilog, which have no sign.
pub(super) fn is_urandom(name: &str) -> bool {
    matches!(name, "$urandom" | "$urandom_range")
}

impl Elaborator<'_> {
    pub(super) fn effect(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Expr],
        place: Place,
    ) -> Checked<ExprId> {
        let name = &*word.text;
        let effect = if let Some((kind, count)) = Distribution::of(name) {
            self.random(scope, word, (kind, count), arguments)?
        } else {
            match (name, arguments) {
                ("$fopen", [file]) => Effect::Open(self.characters(scope, file)?, OpenMode::Many),
                ("$fopen", [file, mode]) => self.open(scope, file, mode)?,
                ("$urandom", []) => Effect::Dice(None),
                ("$urandom", [seed]) => Effect::Dice(Some(self.alone(scope, seed)?)),
                ("$urandom_range", [end]) => {
                    let zero = self.constant(Bits::zero(INTEGER), false, place)?;
                    Effect::DiceBetween(self.unsigned(scope, end)?, zero)
                }
                ("$urandom_range", [a, b]) => {
                    Effect::DiceBetween(self.unsigned(scope, a)?, self.unsigned(scope, b)?)
                }
                ("$fgetc", [file]) => Effect::Character(self.alone(scope, file)?),
                ("$feof", [file]) => Effect::IsAtEnd(self.alone(scope, file)?),
                ("$ftell", [file]) => Effect::Position(self.alone(scope, file)?),
                ("$rewind", [file]) => Effect::Move(self.alone(scope, file)?, None),
                ("$fseek", [file, distance, from]) => {
                    let distance = (self.alone(scope, distance)?, self.alone(scope, from)?);
                    Effect::Move(self.alone(scope, file)?, Some(distance))
                }
                ("$ungetc", [code, file]) => {
                    Effect::Return(self.alone(scope, code)?, self.alone(scope, file)?)
                }
                ("$fgets", [text, file]) => {
                    Effect::Line(self.alone(scope, file)?, self.text_target(scope, text)?)
                }
                ("$ferror", [file, text]) => {
                    Effect::Error(self.alone(scope, file)?, self.text_target(scope, text)?)
                }
                ("$fscanf" | "$sscanf", [source, format, targets @ ..]) => {
                    let source = match name {
                        "$fscanf" => Scanned::File(self.alone(scope, source)?),
                        _ => Scanned::Text(self.characters(scope, source)?),
                    };
                    Effect::Scan(source, self.scan_pieces(scope, word, format, targets)?)
                }
                _ => return Err(Self::other_count(word)),
            }
        };
        self.node(Node::Effect(Arc::new(effect)), INTEGER, !is_urandom(name), place)
    }

    /// 32 bits without a sign.
    fn unsigned(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        self.for_target(scope, expr, super::real::Goal { width: INTEGER, is_real: false })
    }

    /// Uses a function like a task. Its result is lost.
    pub(super) fn effect_alone(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Option<Expr>],
        place: Place,
    ) -> Checked<Op> {
        let given: Option<Vec<Expr>> = arguments.iter().cloned().collect();
        let given = given.ok_or_else(|| Self::other_count(word))?;
        let value = self.effect(scope, word, &given, place)?;
        let signal = self.signal(u64::from(INTEGER), Fill::Unknown, None, place)?;
        Ok(Op::Assign(Box::new(super::statement::whole(signal, INTEGER)), value))
    }

    fn other_count(word: &Word) -> Box<Problem> {
        let message = format!("`{}` has another number of arguments", word.text);
        Problem::error(code::BAD_ARGUMENTS, word.place, message).into()
    }

    fn random(
        &mut self,
        scope: ScopeId,
        word: &Word,
        (kind, count): (Distribution, usize),
        arguments: &[Expr],
    ) -> Checked<Effect> {
        let Some((seed, numbers)) = arguments.split_first() else {
            if kind != Distribution::Any {
                return Err(Self::other_count(word));
            }
            return Ok(Effect::Random(kind, self.common_seed(word.place)?, 0, Vec::new()));
        };
        if numbers.len() != count {
            return Err(Self::other_count(word));
        }
        let target = self.target(scope, seed, Role::Variable)?;
        let place = match &target.parts[..] {
            [part] if part.width == INTEGER && !self.is_real(part.signal) => {
                part.fixed().map(|start| (part.signal, start))
            }
            _ => None,
        };
        let Some((signal, start)) = place else {
            let message = "the seed is a variable of 32 bits, such as an `integer`";
            return Err(Problem::error(code::BAD_ARGUMENTS, seed.place, message).into());
        };
        let numbers = numbers.iter().map(|number| self.alone(scope, number));
        Ok(Effect::Random(kind, signal, start, numbers.collect::<Checked<Vec<ExprId>>>()?))
    }

    /// The seed of `$random` without one.
    fn common_seed(&mut self, place: Place) -> Checked<SignalId> {
        if let Some(seed) = self.seed {
            return Ok(seed);
        }
        // It is no variable of a function, which would lose it.
        let outer = std::mem::take(&mut self.locals);
        let seed = self.signal(u64::from(INTEGER), Fill::Zero, None, place);
        self.locals = outer;
        self.seed = Some(seed?);
        self.common_seed(place)
    }

    fn open(&mut self, scope: ScopeId, file: &Expr, mode: &Expr) -> Checked<Effect> {
        let how = self.constant_text(scope, mode)?;
        let name = self.characters(scope, file)?;
        let mode = match &*how {
            "w" | "wb" => OpenMode::Write,
            "r" | "rb" => {
                let known = self.constant_text(scope, file).map_err(|_| {
                    let what = "reading a file whose name is not constant";
                    Problem::unsupported(file.place, what)
                        .with_help("files are read when the model is loaded")
                })?;
                let bytes = self.found_file(&known, file.place)?;
                OpenMode::Read(bytes.map(|text| text.into_bytes().into()))
            }
            "a" | "ab" | "r+" | "r+b" | "rb+" | "w+" | "w+b" | "wb+" | "a+" | "a+b" | "ab+" => {
                let what = format!("opening a file with the mode `{how}`");
                return Err(Problem::unsupported(mode.place, what).into());
            }
            _ => {
                let message = format!("`{how}` is no mode for a file; `r` reads and `w` writes");
                return Err(Problem::error(code::BAD_ARGUMENTS, mode.place, message).into());
            }
        };
        Ok(Effect::Open(name, mode))
    }

    /// A text that is known when the model is loaded.
    pub(super) fn constant_text(&mut self, scope: ScopeId, expr: &Expr) -> Checked<String> {
        if let ExprKind::Text(text) = &expr.kind {
            return Ok(text.to_string());
        }
        let codes = if self.is_text(scope, expr)? {
            let id = self.text(scope, expr)?;
            let bits = self.value_of(id, expr.place)?;
            self.characters_of(&bits).to_vec()
        } else {
            crate::machine::text_of(&self.constant_bits(scope, expr)?.0)
        };
        String::from_utf8(codes).map_err(|_| {
            let message = "this is not a text";
            Problem::error(code::BAD_ARGUMENTS, expr.place, message).into()
        })
    }

    pub(super) fn text_target(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Target> {
        let target = self.target(scope, expr, Role::Variable)?;
        if self.goal_of(&target, expr.place)?.is_real {
            let message = "a text needs a vector";
            return Err(Problem::error(code::WRONG_TYPE, expr.place, message).into());
        }
        Ok(target)
    }

    /// Reads a format, and takes a target for each value in it.
    fn scan_pieces(
        &mut self,
        scope: ScopeId,
        word: &Word,
        format: &Expr,
        targets: &[Expr],
    ) -> Checked<Vec<ScanPiece>> {
        let text = self.constant_text(scope, format)?;
        self.count(text.len() / 16, format.place)?;
        let unit = self.unit(scope);
        let mut targets = targets.iter();
        let mut pieces = Vec::new();
        let mut rest = text.as_bytes();
        while let Some((code, after)) = rest.split_first() {
            rest = after;
            if code.is_ascii_whitespace() {
                pieces.push(ScanPiece::Blank);
                continue;
            }
            if *code != b'%' {
                pieces.push(ScanPiece::Exact(*code));
                continue;
            }
            let Some((is_skipped, width, letter, after)) = conversion(rest) else {
                let message = "the text has a percent sign without a known format";
                return Err(Problem::error(code::BAD_ARGUMENTS, format.place, message).into());
            };
            rest = after;
            let kind = match letter {
                b'%' => {
                    pieces.push(ScanPiece::Exact(b'%'));
                    continue;
                }
                b'b' => ScanKind::Digits(2),
                b'o' => ScanKind::Digits(8),
                b'd' => ScanKind::Digits(10),
                b'h' | b'x' => ScanKind::Digits(16),
                b'e'..=b'g' => ScanKind::Real,
                b't' => ScanKind::Time(unit),
                b's' => ScanKind::Text,
                b'c' => ScanKind::Character,
                letter => {
                    let what = format!("the format `%{}` for reading", char::from(letter));
                    return Err(Problem::unsupported(format.place, what).into());
                }
            };
            if is_skipped {
                pieces.push(ScanPiece::Value(kind, width, None));
                continue;
            }
            let target = match targets.next() {
                Some(expr) => {
                    let target = self.target(scope, expr, Role::Variable)?;
                    let is_real = self.goal_of(&target, expr.place)?.is_real;
                    Some((target, is_real))
                }
                None => {
                    let message = format!("there is no variable for `%{}`", char::from(letter));
                    let problem = Problem::error(code::BAD_ARGUMENTS, format.place, message);
                    return Err(problem.into());
                }
            };
            pieces.push(ScanPiece::Value(kind, width, target));
        }
        if let Some(more) = targets.next() {
            let message = format!("`{}` has more variables than its format", word.text);
            return Err(Problem::error(code::BAD_ARGUMENTS, more.place, message).into());
        }
        Ok(pieces)
    }

    /// The words of a memory for `$writememh` and `$writememb`.
    pub(super) fn listing(
        &mut self,
        scope: ScopeId,
        task: &Word,
        style: Style,
        arguments: &[Option<Expr>],
    ) -> Checked<Listing> {
        let (file, view, range) = self.memory_of(scope, task, arguments)?;
        let name = self.characters(scope, file)?;
        let array = view.arrays[0];
        let (low, high) = (array.left.min(array.right), array.left.max(array.right));
        let mut ends = [low, high];
        for (end, given) in ends.iter_mut().zip(range) {
            if let Some(given) = given {
                *end = self.whole_constant(scope, given)?;
                if !(low..=high).contains(end) {
                    let message = "this address is outside of the memory";
                    return Err(Problem::error(code::BAD_CONSTANT, given.place, message).into());
                }
            }
        }
        let width = view.width();
        let count = ends[0].abs_diff(ends[1]) + 1;
        self.count(count as usize, task.place)?;
        let step = if ends[0] <= ends[1] { 1 } else { -1 };
        let addresses = (0..count as i64).map(|at| ends[0] + step * at);
        let words = addresses.map(|at| view.start + at.abs_diff(array.left) as u32 * width);
        Ok(Listing { name, signal: view.signal, style, words: words.collect(), width })
    }
}

/// What follows a percent sign: whether the value is skipped, its width, the letter and the rest.
fn conversion(text: &[u8]) -> Option<(bool, Option<usize>, u8, &[u8])> {
    let is_skipped = text.first() == Some(&b'*');
    let text = &text[usize::from(is_skipped)..];
    let digits = text.iter().take_while(|code| code.is_ascii_digit()).count();
    let (width, rest) = text.split_at(digits);
    let width = match width {
        [] => None,
        digits => {
            let width = std::str::from_utf8(digits).ok()?.parse().ok()?;
            Some(width).filter(|width| (1..=WIDEST_FIELD).contains(width))
        }
    };
    if digits > 0 && width.is_none() {
        return None;
    }
    let (letter, rest) = rest.split_first()?;
    Some((is_skipped, width, letter.to_ascii_lowercase(), rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversion_has_a_star_a_width_and_a_letter() {
        assert_eq!(conversion(b"*12d,"), Some((true, Some(12), b'd', &b","[..])));
        assert_eq!(conversion(b"H"), Some((false, None, b'h', &b""[..])));
        assert_eq!(conversion(b"0d"), None);
        assert_eq!(conversion(b"99999999d"), None);
        assert_eq!(conversion(b"7"), None);
    }
}
