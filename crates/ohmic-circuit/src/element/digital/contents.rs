//! `DATA` and `FILE` of memories and logic arrays.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::Span;
use ohmic_device::ModelCard;
use ohmic_event::{Level, Program, Shape};
use ohmic_syntax::{Arg, Value, Word};

use super::Parts;
use super::formats::{Fuses, read_hex};
use crate::code;
use crate::elaborate::Elaborator;

/// Most bits of all memories and logic arrays of a netlist, as for `d_ram`.
const MOST_BITS: usize = 1 << 26;
/// So many bits of a memory count as one more element.
const BITS_PER_ELEMENT: usize = 1024;
/// The same for the connections of a logic array, which are more work.
const CONNECTIONS_PER_ELEMENT: usize = 64;
/// Most fuses of a file. The largest devices with such files have about a
/// million.
const MOST_FUSES: usize = 1 << 24;

/// What digital devices have read so far.
#[derive(Default)]
pub(super) struct Supplies {
    texts: HashMap<PathBuf, Arc<str>>,
    /// Bytes read once more.
    repeated: usize,
    /// The bits of all memories and logic arrays.
    bits: usize,
}

/// `DATA=X$ ... $`, without the signs.
pub(super) struct Data {
    /// Where the name is.
    span: Span,
    /// How many bits a digit has.
    radix: u32,
    /// The digits in pieces.
    pieces: Vec<Word>,
}

impl Elaborator {
    /// Takes `DATA=` with all that belongs to it out of the arguments. The error
    /// was reported.
    pub(super) fn cut_data(&mut self, args: &[Arg]) -> Option<(Vec<Arg>, Option<Data>)> {
        let is_data = |arg: &Arg| matches!(arg, Arg::Assign(key, _) if key.name.text == "data");
        let Some(start) = args.iter().position(is_data) else {
            return Some((args.to_vec(), None));
        };
        let Arg::Assign(key, values) = &args[start] else { return None };
        let name = key.name.span;
        let mut words = Vec::new();
        for value in values {
            words.push(self.piece(value)?);
        }
        let mut next = start + 1;
        let signs = |words: &[Word]| -> usize {
            words.iter().map(|word| word.text.matches('$').count()).sum()
        };
        while signs(&words) < 2 {
            let Some(Arg::Value(value)) = args.get(next) else {
                let message = "the data need a `$` at each end, as in `DATA=X$ 1F 2E $`";
                self.scopes.error(code::BAD_VALUE, message, name);
                return None;
            };
            words.push(self.piece(value)?);
            next += 1;
        }
        let data = split_data(words, name)
            .map_err(|(message, span)| self.scopes.error(code::BAD_VALUE, message, span))
            .ok()?;
        let rest = args[..start].iter().chain(&args[next..]).cloned().collect();
        Some((rest, Some(data)))
    }

    fn piece(&mut self, value: &Value) -> Option<Word> {
        if let Value::Word(word) = value {
            return Some(word.clone());
        }
        let message = "the data between the signs `$` consist of digits";
        self.scopes.error(code::BAD_VALUE, message, value.span());
        None
    }

    /// What the device holds at the start. The outer `None` means that an error
    /// was reported.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    pub(super) fn contents(
        &mut self,
        parts: &Parts<'_>,
        shape: &Shape,
        (data, file, timing): (Option<Data>, Option<(String, Span)>, Option<&ModelCard>),
    ) -> Option<Option<Arc<[Level]>>> {
        let Some(program) = shape.program() else {
            let Some(data) = data else { return Some(None) };
            let message = "a digital device of this type has no parameter `data`";
            self.scopes.error(code::UNKNOWN_PARAMETER, message, data.span);
            return None;
        };
        self.count_bits(program, parts.span)?;
        let contents = match (&file, data) {
            (Some((name, span)), data) => {
                if let Some(data) = data {
                    let message = "the data have no effect, as there is a `FILE`";
                    self.scopes.warn(code::INFORMATION_IGNORED, message, data.span);
                }
                let text = self.text_of_device(name, *span)?;
                self.file_contents(&text, (name, *span), program, timing)?
            }
            (None, Some(data)) => self.written_contents(&data, program)?,
            (None, None) => {
                if let Some(message) = empty(shape) {
                    self.scopes.warn(code::INFORMATION_IGNORED, message, parts.span);
                }
                return Some(None);
            }
        };
        Some(Some(contents.into()))
    }

    /// Keeps the memory for all contents within bounds.
    fn count_bits(&mut self, program: Program, span: Span) -> Option<()> {
        self.primitives.supplies.bits += program.bits();
        self.states += match program {
            Program::Words { .. } => program.bits() / BITS_PER_ELEMENT,
            Program::Connections { .. } => program.bits() / CONNECTIONS_PER_ELEMENT,
        };
        if self.primitives.supplies.bits <= MOST_BITS {
            return Some(());
        }
        let message = format!("all memories and logic arrays together have up to {MOST_BITS} bits");
        self.scopes.error(code::CIRCUIT_LIMIT, message, span);
        None
    }

    /// The name that `FILE=` gives.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    pub(super) fn file_of_device(
        &mut self,
        parts: &mut Parts<'_>,
    ) -> Option<Option<(String, Span)>> {
        let Some((key, values)) = self.take(parts, &["file"]) else { return Some(None) };
        let message = match values {
            [Value::Text(name, span)] if !name.starts_with('|') => {
                return Some(Some((name.clone(), *span)));
            }
            [Value::Text(..)] => {
                "the name of a file as an expression between `|` is not supported; write it in \
                 quotes"
            }
            _ => "`file` needs the name of a file in quotes",
        };
        self.scopes.error(code::BAD_VALUE, message, key.name.span);
        None
    }

    /// Reads a file beside the main netlist. Each is kept, as many devices can
    /// share it.
    pub(super) fn text_of_device(&mut self, name: &str, span: Span) -> Option<Arc<str>> {
        let unreadable = |error: &dyn std::fmt::Display| format!("cannot read `{name}`: {error}");
        let files = Arc::clone(&self.scopes.context.files);
        // PSpice runs on Windows.
        let path = self.scopes.folder.join(name.replace('\\', "/"));
        let found = files
            .locate(&path)
            .or_else(|error| files.locate_any_case(&path).ok_or(error))
            .map_err(|error| unreadable(&error));
        let text = found.and_then(|identity| {
            let supplies = &mut self.primitives.supplies;
            if let Some(text) = supplies.texts.get(&identity) {
                supplies.repeated = supplies.repeated.saturating_add(text.len());
                let most = self.scopes.context.limits.repeated_bytes;
                if supplies.repeated > most {
                    return Err(format!(
                        "digital devices read the same files too often; beyond the first time that \
                         may be {most} bytes in all"
                    ));
                }
                return Ok(Arc::clone(text));
            }
            let bytes = files.read(&identity).map_err(|error| unreadable(&error))?;
            // Comments may be in any code. All the rest is ASCII.
            let text: Arc<str> = String::from_utf8_lossy(&bytes).into();
            supplies.texts.insert(identity, Arc::clone(&text));
            Ok(text)
        });
        text.map_err(|message| self.scopes.error(code::UNREADABLE, message, span)).ok()
    }

    fn file_contents(
        &mut self,
        text: &str,
        (name, span): (&str, Span),
        program: Program,
        timing: Option<&ModelCard>,
    ) -> Option<Vec<Level>> {
        let contents = match program {
            Program::Words { count, width: 8 } => {
                let mut bytes = vec![None; count];
                read_hex(text, &mut bytes).map(|()| bits_of(&bytes))
            }
            Program::Words { width, .. } => Err(format!(
                "a file has bytes, and how they become words of {width} bits is not known; use \
                 `DATA`, or 8 outputs"
            )),
            Program::Connections { .. } => Fuses::read(text, MOST_FUSES).and_then(|fuses| {
                if fuses.is_doubtful {
                    let message = format!("the check sum of the fuses in `{name}` is wrong");
                    self.scopes.warn(code::INFORMATION_IGNORED, message, span);
                }
                connections(&fuses, program, timing)
            }),
        };
        let report = |message| {
            self.scopes.error(code::BAD_VALUE, format!("`{name}`: {message}"), span);
        };
        contents.map_err(report).ok()
    }

    fn written_contents(&mut self, data: &Data, program: Program) -> Option<Vec<Level>> {
        let most = program.bits();
        let mut bits = Vec::new();
        for piece in &data.pieces {
            for digit in piece.text.chars() {
                let Some(value) = digit.to_digit(1 << data.radix) else {
                    let message = format!("`{digit}` is not a digit of these data");
                    self.scopes.error(code::BAD_VALUE, message, piece.span);
                    return None;
                };
                let levels =
                    (0..data.radix).rev().map(|place| Level::from(value >> place & 1 == 1));
                bits.extend(levels);
                // The last digit can have more bits than are left.
                let extra = bits.len().saturating_sub(most);
                if extra >= data.radix as usize || bits[bits.len() - extra..].contains(&Level::One)
                {
                    let message = format!("there are more data than the {most} bits of the device");
                    self.scopes.error(code::BAD_VALUE, message, piece.span);
                    return None;
                }
            }
        }
        if bits.len() < most {
            let (what, level) = match program {
                Program::Words { .. } => ("unknown", Level::Unknown),
                Program::Connections { .. } => ("not connected", Level::Zero),
            };
            let message =
                format!("there are data for {} of {most} bits; the rest is {what}", bits.len());
            self.scopes.warn(code::INFORMATION_IGNORED, message, data.span);
            bits.resize(most, level);
        }
        bits.truncate(most);
        Some(bits)
    }
}

/// What a device without contents does, if that is not normal.
fn empty(shape: &Shape) -> Option<&'static str> {
    match shape.program() {
        Some(Program::Connections { .. }) => {
            Some("this logic array has no `DATA` and no `FILE`, so no input is connected")
        }
        Some(Program::Words { .. }) if shape.timing() == Some("urom") => {
            Some("this memory has no `DATA` and no `FILE`, so its words are unknown")
        }
        _ => None,
    }
}

/// Splits the words from `X$` to `$` into the digits between.
fn split_data(mut words: Vec<Word>, name: Span) -> Result<Data, (String, Span)> {
    let text: String = words.iter().map(|word| word.text.as_str()).collect();
    let radix = match text.split_once('$').map(|(radix, _)| radix) {
        Some("b") => 1,
        Some("o") => 3,
        Some("x") => 4,
        _ => {
            let message = "the data begin with `B$`, `O$` or `X$`, for binary, octal or \
                           hexadecimal digits";
            return Err((message.to_owned(), name));
        }
    };
    let mut signs = 0;
    for word in &mut words {
        let mut digits = String::new();
        for sign in word.text.chars() {
            match (sign, signs) {
                ('$', _) => signs += 1,
                (_, 0) => {}
                (digit, 1) => digits.push(digit),
                _ => return Err(("nothing can follow this `$` directly".to_owned(), word.span)),
            }
        }
        word.text = digits;
    }
    Ok(Data { span: name, radix, pieces: words })
}

/// The bits of bytes, the highest first.
fn bits_of(bytes: &[Option<u8>]) -> Vec<Level> {
    let level = |byte: Option<u8>, place: u32| {
        byte.map_or(Level::Unknown, |byte| Level::from(byte >> place & 1 == 1))
    };
    bytes.iter().flat_map(|&byte| (0..8).rev().map(move |place| level(byte, place))).collect()
}

/// Finds the fuse of each connection by the numbers in the timing model.
fn connections(
    fuses: &Fuses,
    program: Program,
    timing: Option<&ModelCard>,
) -> Result<Vec<Level>, String> {
    let Program::Connections { inputs, gates, has_complements } = program else {
        return Ok(Vec::new());
    };
    let number = |name: &str, default: usize| {
        let value = timing.and_then(|timing| timing.params.number(name));
        let value = value.unwrap_or(default as f64);
        let is_good = value >= 0.0 && value.fract() == 0.0 && value <= MOST_FUSES as f64;
        is_good.then_some(value as usize).ok_or_else(|| {
            format!("`{name}` of the timing model is {value}, but it is an address or a distance")
        })
    };
    let columns = 1 + usize::from(has_complements);
    let starts = [number("offset", 0)?, number("compoffset", 1)?];
    let (across, down) = (number("inscale", columns)?, number("outscale", columns * inputs)?);
    let mut connections = Vec::with_capacity(program.bits());
    for gate in 0..gates {
        for input in 0..inputs {
            for start in &starts[..columns] {
                // Three products of numbers below 2^24 can exceed 32 bits.
                let address =
                    *start as u64 + input as u64 * across as u64 + gate as u64 * down as u64;
                let state = usize::try_from(address).ok().and_then(|at| fuses.connects(at));
                let state = state.ok_or_else(|| {
                    format!(
                        "the array needs the fuse {address}, but there are {}; see `OFFSET`, \
                         `COMPOFFSET`, `INSCALE` and `OUTSCALE` of the timing model",
                        fuses.len()
                    )
                })?;
                connections.push(Level::from(state));
            }
        }
    }
    Ok(connections)
}
