//! Files that a module opens, by 17.2 of the standard.
//!
//! What it writes goes out as notices, like the file of `$dumpvars`. What it reads was read when the
//! model was loaded, because a machine has no access to files.

use std::sync::Arc;

use super::{FileText, Notice, State};
use crate::bits::Bits;
use crate::design::{Design, Effect, Listing, OpenMode, ScanKind, ScanPiece, Scanned, Target};
use crate::limits::TEXT;

/// The mark of the numbers that `$fopen` gives with a mode.
const SINGLE: u32 = 1 << 31;
/// The first numbers with the mark are the input, the output and the errors of the program.
const FIRST_SINGLE: usize = 3;
/// How many files can be open with a mode.
const MOST_SINGLE: usize = 256;
/// How many can be open in one number without the mark. The lowest bit is the output.
const MOST_MANY: usize = 31;
/// What functions about characters give at the end of a file or for a file that is not open.
const NOTHING: i64 = -1;

#[derive(Clone, Debug)]
enum Opened {
    Writing(Arc<str>),
    Reading(Reader),
}

#[derive(Clone, Debug)]
struct Reader {
    bytes: Arc<[u8]>,
    at: usize,
    /// Characters that `$ungetc` has given back; the last one comes first.
    returned: Vec<u8>,
    /// Whether somebody has tried to read beyond the end.
    has_ended: bool,
}

impl Reader {
    const fn new(bytes: Arc<[u8]>) -> Self {
        Self { bytes, at: 0, returned: Vec::new(), has_ended: false }
    }

    fn peek(&self) -> Option<u8> {
        self.returned.last().or_else(|| self.bytes.get(self.at)).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let found = self.peek();
        if self.returned.pop().is_none() {
            self.at += usize::from(found.is_some());
        }
        self.has_ended |= found.is_none();
        found
    }
}

/// All open files. It is copied for the undo, so it holds no texts of its own.
#[derive(Clone, Debug, Default)]
pub(super) struct Files {
    single: Vec<Option<Opened>>,
    many: Vec<Option<Opened>>,
    has_warned: bool,
}

/// The first free place, if there are less than `most`.
fn place(list: &mut Vec<Option<Opened>>, most: usize) -> Option<usize> {
    let free = list.iter().position(Option::is_none).unwrap_or(list.len());
    if free >= most {
        return None;
    }
    if free == list.len() {
        list.push(None);
    }
    Some(free)
}

impl Files {
    fn open(&mut self, opened: Opened, is_many: bool) -> u32 {
        if is_many {
            let Some(at) = place(&mut self.many, MOST_MANY - 1) else { return 0 };
            self.many[at] = Some(opened);
            return 2 << at;
        }
        let Some(at) = place(&mut self.single, MOST_SINGLE) else { return 0 };
        self.single[at] = Some(opened);
        SINGLE | (at + FIRST_SINGLE) as u32
    }

    fn single(&mut self, number: u32) -> Option<&mut Option<Opened>> {
        let at = ((number & !SINGLE) as usize).checked_sub(FIRST_SINGLE)?;
        if number & SINGLE == 0 { None } else { self.single.get_mut(at) }
    }

    fn reader(&mut self, number: u32) -> Option<&mut Reader> {
        match self.single(number)? {
            Some(Opened::Reading(reader)) => Some(reader),
            _ => None,
        }
    }

    fn close(&mut self, number: u32) {
        if number & SINGLE != 0 {
            self.single(number).into_iter().for_each(|place| *place = None);
            return;
        }
        for (at, place) in self.many.iter_mut().enumerate() {
            if number >> (at + 1) & 1 == 1 {
                *place = None;
            }
        }
    }

    /// The files that a text goes to, whether it goes to the output too, and whether the number
    /// means a file that is not open for writing.
    fn written(&mut self, number: u32) -> (Vec<Arc<str>>, bool, bool) {
        let name = |place: &Option<Opened>| match place {
            Some(Opened::Writing(name)) => Some(name.clone()),
            _ => None,
        };
        if number & SINGLE != 0 {
            let is_output = matches!(number & !SINGLE, 1 | 2);
            let name = self.single(number).and_then(|place| name(place));
            let is_wrong = !is_output && name.is_none();
            return (name.into_iter().collect(), is_output, is_wrong);
        }
        let (mut names, mut is_wrong) = (Vec::new(), number == 0);
        for at in 0..MOST_MANY - 1 {
            if number >> (at + 1) & 1 == 1 {
                let name = self.many.get(at).and_then(name);
                is_wrong |= name.is_none();
                names.extend(name);
            }
        }
        (names, number & 1 == 1, is_wrong)
    }
}

/// The text in a vector: its characters without those that are zero or unknown.
pub(crate) fn text_of(bits: &Bits) -> Vec<u8> {
    let count = bits.width().div_ceil(8);
    let codes = (0..count).rev().map(|at| bits.extract(at * 8, 8).to_u64().unwrap_or(0) as u8);
    codes.filter(|code| *code != 0).collect()
}

/// Characters as a vector.
pub(super) fn bits_of(bytes: &[u8], width: u32) -> Bits {
    let mut bits = Bits::zero(width);
    let most = bytes.len().min(width.div_ceil(8) as usize);
    for (at, code) in bytes[bytes.len() - most..].iter().rev().enumerate() {
        let start = at as u32 * 8;
        let count = (width - start).min(8);
        bits.insert(start, &Bits::number(8, u64::from(*code)).extract(0, count));
    }
    bits
}

impl State {
    /// A random number below `count`, from the generator of `$urandom`: SplitMix64, by G. Steele,
    /// D. Lea and C. Flood, "Fast splittable pseudorandom number generators", OOPSLA 2014.
    pub(super) const fn roll(&mut self, count: u64) -> u64 {
        self.dice = self.dice.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.dice;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        ((mixed as u128 * count as u128) >> 64) as u64
    }

    /// Writes a text to the files of a number. Returns whether the output of the simulation gets it, too.
    pub(super) fn write_files(&mut self, number: u32, text: &str) -> bool {
        let (names, is_output, is_wrong) = Arc::make_mut(&mut self.files).written(number);
        if is_wrong && !std::mem::replace(&mut Arc::make_mut(&mut self.files).has_warned, true) {
            let message = format!(
                "the module writes to the file number {number:#x}, which is not open for that"
            );
            self.notices.push(Notice::Warning(message));
        }
        for name in names {
            self.write_file(&name, false, text);
        }
        is_output
    }

    fn write_file(&mut self, name: &Arc<str>, is_first: bool, text: &str) {
        self.written += text.len() + 1;
        // Notices from before the last copy of the state may have to stay as they are.
        if self.notices.len() > self.kept_notices
            && !is_first
            && let Some(Notice::File(last)) = self.notices.last_mut()
            && last.name == *name
            && last.text.len() < TEXT
        {
            return last.text.push_str(text);
        }
        let text = text.to_owned();
        self.notices.push(Notice::File(FileText { name: name.clone(), is_first, text }));
    }

    pub(super) fn close(&mut self, number: u32) {
        Arc::make_mut(&mut self.files).close(number);
    }

    /// `$writememh` and `$writememb`
    pub(super) fn list(&mut self, design: &Design, listing: &Listing) {
        let name: Arc<str> = Self::readable(&self.characters(design, listing.name)).into();
        self.work += listing.words.len() as u64;
        let signal = design.signal(listing.signal);
        let mut text = String::new();
        for start in &listing.words {
            let bits = self.store.read(signal, *start, listing.width);
            text.push_str(&super::format::digits(&bits, listing.style));
            text.push('\n');
        }
        self.write_file(&name, true, &text);
    }

    fn number(&mut self, design: &Design, id: crate::design::ExprId) -> i64 {
        let signed = design.expr(id).signed;
        self.eval(design, id).to_i64(signed).unwrap_or(0)
    }

    fn file(&mut self, design: &Design, id: crate::design::ExprId) -> u32 {
        self.eval(design, id).to_u64().unwrap_or(0) as u32
    }

    /// Carries out a system function, and returns its value.
    pub(super) fn effect(&mut self, design: &Design, effect: &Effect) -> Bits {
        let value = match effect {
            Effect::Open(name, mode) => {
                let name: Arc<str> = Self::readable(&self.characters(design, *name)).into();
                i64::from(self.open(name, mode))
            }
            Effect::Random(distribution, seed, start, numbers) => {
                let mut given = [0; 2];
                for (given, id) in given.iter_mut().zip(numbers) {
                    *given = self.number(design, *id) as i32;
                }
                let bits = self.store.read(design.signal(*seed), *start, 32);
                let mut state = bits.to_u64().unwrap_or(0) as i32;
                let (value, steps) = distribution.draw(&mut state, given);
                self.work += steps;
                let bits = Bits::number(32, u64::from(state.cast_unsigned()));
                self.write(design, *seed, *start, &bits);
                i64::from(value)
            }
            Effect::Character(file) => {
                let file = self.file(design, *file);
                Arc::make_mut(&mut self.files)
                    .reader(file)
                    .and_then(Reader::next)
                    .map_or(NOTHING, i64::from)
            }
            Effect::Return(code, file) => {
                let code = self.number(design, *code) as u8;
                let file = self.file(design, *file);
                Arc::make_mut(&mut self.files).reader(file).map_or(NOTHING, |reader| {
                    if reader.returned.len() < TEXT {
                        reader.returned.push(code);
                    }
                    reader.has_ended = false;
                    0
                })
            }
            Effect::Line(file, target) => self.line_of(design, *file, target),
            Effect::Scan(source, pieces) => self.scan(design, *source, pieces),
            Effect::IsAtEnd(file) => {
                let file = self.file(design, *file);
                Arc::make_mut(&mut self.files)
                    .reader(file)
                    .map_or(NOTHING, |reader| i64::from(reader.has_ended))
            }
            Effect::Position(file) => {
                let file = self.file(design, *file);
                let at = |reader: &mut Reader| reader.at.saturating_sub(reader.returned.len());
                Arc::make_mut(&mut self.files)
                    .reader(file)
                    .map_or(NOTHING, |reader| at(reader) as i64)
            }
            Effect::Move(file, distance) => self.move_in(design, *file, *distance),
            Effect::Error(_, target) => {
                self.assign_text(design, target, &[]);
                0
            }
            Effect::Ticked(clock) => {
                return Bits::number(1, u64::from(self.has_ticked(*clock)));
            }
            Effect::Inquire(inquiry) => return self.inquire(design, inquiry),
            Effect::Pop(pop) => return self.pop(design, pop),
            Effect::Walk(walk) => i64::from(self.walk(design, walk)),
            Effect::Dice(seed) => {
                if let Some(seed) = seed {
                    self.dice = self.eval(design, *seed).to_u64().unwrap_or(0);
                }
                self.roll(1 << 32) as i64
            }
            Effect::DiceBetween(a, b) => {
                let ends = [a, b].map(|id| self.eval(design, *id).to_u64().unwrap_or(0));
                let (low, high) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
                (low + self.roll(high - low + 1)) as i64
            }
        };
        Bits::number(32, u64::from(value as u32))
    }

    fn open(&mut self, name: Arc<str>, mode: &OpenMode) -> u32 {
        if let OpenMode::Read(bytes) = mode {
            let Some(bytes) = bytes else { return 0 };
            return Arc::make_mut(&mut self.files)
                .open(Opened::Reading(Reader::new(bytes.clone())), false);
        }
        let number = Arc::make_mut(&mut self.files)
            .open(Opened::Writing(name.clone()), matches!(mode, OpenMode::Many));
        if number != 0 {
            self.write_file(&name, true, "");
        }
        number
    }

    /// `$fgets` reads up to the end of the line, but not more than there is room for.
    fn line_of(&mut self, design: &Design, file: crate::design::ExprId, target: &Target) -> i64 {
        let file = self.file(design, file);
        let room = if target.is_text { TEXT } else { (target.width / 8) as usize };
        let Some(reader) = Arc::make_mut(&mut self.files).reader(file) else { return 0 };
        let mut line = Vec::new();
        while line.len() < room
            && let Some(code) = reader.next()
        {
            line.push(code);
            if code == b'\n' {
                break;
            }
        }
        self.work += line.len() as u64;
        if !line.is_empty() {
            self.assign_text(design, target, &line);
        }
        line.len() as i64
    }

    fn move_in(
        &mut self,
        design: &Design,
        file: crate::design::ExprId,
        distance: Option<(crate::design::ExprId, crate::design::ExprId)>,
    ) -> i64 {
        let file = self.file(design, file);
        let (distance, from) = distance.map_or((0, 0), |(distance, from)| {
            (self.number(design, distance), self.number(design, from))
        });
        let Some(reader) = Arc::make_mut(&mut self.files).reader(file) else { return NOTHING };
        let start = match from {
            0 => 0,
            1 => reader.at.saturating_sub(reader.returned.len()),
            2 => reader.bytes.len(),
            _ => return NOTHING,
        };
        let Some(at) = usize::try_from(start as i64 + distance).ok() else { return NOTHING };
        reader.at = at.min(reader.bytes.len());
        reader.returned.clear();
        reader.has_ended = false;
        0
    }

    /// Reads values by a format. Returns how many it has found, or -1 if there was nothing at all.
    fn scan(&mut self, design: &Design, source: Scanned, pieces: &[ScanPiece]) -> i64 {
        let (file, mut reader) = match source {
            Scanned::File(file) => {
                let file = self.file(design, file);
                let Some(reader) = Arc::make_mut(&mut self.files).reader(file) else {
                    return NOTHING;
                };
                (Some(file), reader.clone())
            }
            Scanned::Text(text) => (None, Reader::new(self.characters(design, text))),
        };
        let step = self
            .time_format
            .as_ref()
            .map_or(1.0, |shape| 10_f64.powi(shape.unit - design.precision));
        let (mut count, mut has_failed) = (0, false);
        for piece in pieces {
            let before = reader.at;
            let found = match piece {
                ScanPiece::Blank => {
                    skip_blanks(&mut reader);
                    continue;
                }
                ScanPiece::Exact(code) => {
                    let is_same = reader.peek() == Some(*code);
                    if is_same {
                        reader.next();
                        continue;
                    }
                    None
                }
                ScanPiece::Value(kind, width, _) => taken(&mut reader, *kind, *width),
            };
            self.work += 1 + (reader.at - before) as u64;
            let Some(found) = found else {
                has_failed = reader.peek().is_none();
                break;
            };
            let ScanPiece::Value(kind, _, Some((target, is_real))) = piece else { continue };
            if target.is_text {
                self.assign_text(design, target, &found);
                count += 1;
                continue;
            }
            let Some(bits) = value(&found, *kind, target.width, *is_real, step) else { break };
            self.assign(design, target, &bits);
            count += 1;
        }
        reader.has_ended |= has_failed;
        if let Some(place) = file.and_then(|file| Arc::make_mut(&mut self.files).reader(file)) {
            *place = reader;
        }
        if count == 0 && has_failed { NOTHING } else { count }
    }
}

fn skip_blanks(reader: &mut Reader) {
    while reader.peek().is_some_and(|code| code.is_ascii_whitespace()) {
        reader.next();
    }
}

/// The characters of the next value, if there are any.
fn taken(reader: &mut Reader, kind: ScanKind, width: Option<usize>) -> Option<Vec<u8>> {
    let mut found = Vec::new();
    if kind == ScanKind::Character {
        for _ in 0..width.unwrap_or(1) {
            found.push(reader.next()?);
        }
        return Some(found);
    }
    skip_blanks(reader);
    let most = width.unwrap_or(TEXT);
    while found.len() < most
        && let Some(code) = reader.peek().filter(|code| fits(*code, kind, &found))
    {
        found.push(code);
        reader.next();
    }
    let has_value = match kind {
        ScanKind::Text => !found.is_empty(),
        _ => found.iter().any(|code| code.is_ascii_alphanumeric() || *code == b'?'),
    };
    has_value.then_some(found)
}

/// Whether a character can come next in a value.
fn fits(code: u8, kind: ScanKind, before: &[u8]) -> bool {
    let is_first = before.is_empty();
    let is_unknown = matches!(code, b'x' | b'X' | b'z' | b'Z' | b'?' | b'_');
    match kind {
        ScanKind::Text => !code.is_ascii_whitespace(),
        ScanKind::Character => true,
        ScanKind::Digits(base) => {
            let is_sign = is_first && base == 10 && matches!(code, b'+' | b'-');
            is_sign || is_unknown || char::from(code).is_digit(u32::from(base))
        }
        ScanKind::Real | ScanKind::Time(_) => {
            let follows_e = matches!(before.last(), Some(b'e' | b'E'));
            match code {
                b'0'..=b'9' => true,
                b'+' | b'-' => is_first || follows_e,
                b'.' => !before.contains(&b'.'),
                b'e' | b'E' => !is_first && !before.iter().any(|c| matches!(c, b'e' | b'E')),
                _ => false,
            }
        }
    }
}

/// What the characters mean for a target of this width, or for a real number. A time counts units of
/// `step` steps of the precision.
fn value(found: &[u8], kind: ScanKind, width: u32, is_real: bool, step: f64) -> Option<Bits> {
    let text = std::str::from_utf8(found).ok()?;
    let number = |value: f64| {
        if is_real { Bits::real(value) } else { Bits::from_f64(width, value) }
    };
    match kind {
        ScanKind::Text | ScanKind::Character if !is_real => Some(bits_of(found, width)),
        ScanKind::Text | ScanKind::Character => None,
        ScanKind::Real => text.parse().ok().map(number),
        ScanKind::Time(unit) => {
            text.parse::<f64>().ok().map(|value| number(value * step / unit as f64))
        }
        ScanKind::Digits(base) => {
            let (digits, is_negative) = match text.strip_prefix('-') {
                Some(digits) => (digits, true),
                None => (text.trim_start_matches('+'), false),
            };
            let letter = match base {
                2 => 'b',
                8 => 'o',
                16 => 'h',
                _ => 'd',
            };
            let wide = if is_real { 64 } else { width };
            let digits =
                if digits.starts_with('_') { digits.trim_start_matches('_') } else { digits };
            let parsed = crate::number::parse(&format!("{wide}'{letter}{digits}")).ok()?;
            let crate::number::Literal::Vector { bits, .. } = parsed else { return None };
            let bits = if is_negative { bits.negated() } else { bits };
            Some(if is_real { Bits::real(bits.to_f64(true).unwrap_or(0.0)) } else { bits })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_become_vectors_and_back() {
        let bits = bits_of(b"abc", 32);
        assert_eq!(bits.to_u64(), Some(0x61_6263));
        assert_eq!(text_of(&bits), b"abc");
        assert_eq!(text_of(&bits_of(b"abcdef", 20)), [0x4, b'e', b'f']);
    }

    #[test]
    fn numbers_end_where_nothing_fits() {
        let mut reader = Reader::new(b"  -12,1.5e-3x 7f z"[..].into());
        let mut next = |kind, width| {
            taken(&mut reader, kind, width).map(|found| String::from_utf8(found).unwrap())
        };
        assert_eq!(next(ScanKind::Digits(10), None).as_deref(), Some("-12"));
        assert_eq!(next(ScanKind::Digits(10), None), None);
        assert_eq!(next(ScanKind::Character, None).as_deref(), Some(","));
        assert_eq!(next(ScanKind::Real, None).as_deref(), Some("1.5e-3"));
        assert_eq!(next(ScanKind::Digits(16), None).as_deref(), Some("x"));
        assert_eq!(next(ScanKind::Digits(16), Some(1)).as_deref(), Some("7"));
        assert_eq!(next(ScanKind::Text, None).as_deref(), Some("f"));
        assert_eq!(
            value(b"z", ScanKind::Digits(2), 2, false, 1.0),
            Some(Bits::filled(2, crate::bits::Limb::Z))
        );
    }
}
