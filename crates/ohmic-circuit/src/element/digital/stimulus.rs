//! `STIM` of `PSpice`: a device that plays a list of commands.
//!
//! `uname stim(width, format) power ground nodes... io-model [timestep=t]
//! [io_level=n] commands...`. Labels and times become places and delays here, so
//! that the device only counts.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_event::{
    Action, Command, Comparison, DelayChoice, Fault, Level, Primitive, Rounds, Shape, Signal,
    Stimulus, Time,
};
use ohmic_syntax::{Arg, Element, Value, Word};

use super::{Parts, Place};
use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

/// Most nodes of one device.
const WIDEST: usize = 256;

/// A part of the list of commands.
enum Token<'a> {
    Value(Value),
    Assign(&'a Word, &'a [Value]),
}

/// The columns of a value, each with the number of its bits.
pub(super) struct Format(pub(super) Vec<usize>);

/// Reads the commands.
struct Reader<'a> {
    scope: ScopeId,
    tokens: std::iter::Peekable<std::vec::IntoIter<Token<'a>>>,
    /// The whole statement, for messages about its end.
    span: ohmic_base::Span,
    format: Format,
    /// The length of a clock cycle in seconds.
    cycle: f64,
    /// Commands with the places they are written at.
    commands: Vec<(Command, ohmic_base::Span)>,
    /// The place of the next command after each label, and the open loops there.
    labels: HashMap<String, (usize, Vec<usize>)>,
    /// The `REPEAT` commands that are open.
    loops: Vec<usize>,
}

impl Elaborator {
    pub(super) fn stimulus(&mut self, scope: ScopeId, element: &Element) -> Option<()> {
        let (format, args) = self.stimulus_type(element)?;
        let width = format.0.iter().sum();
        let mut flat = Flat::new(args);
        // Those of the commands are read from `tokens`.
        flat.assigned.retain(|(key, _)| key.name.text != "label");
        self.scopes.keep_last(&mut flat.assigned);
        self.scopes.count_numbers(&flat);
        let mut parts = Parts {
            scope,
            span: element.span,
            letter: 'u',
            name: format!("{}{}", self.scopes[scope].path, element.name.text),
            args: flat,
            usage: "a power and a ground node, its nodes, an I/O model and commands",
        };
        let level = self.interface_level(&mut parts)?;
        let cycle = self.digital_number(&mut parts, "timestep")?.map_or(0.0, |(_, value)| value);
        if let Some((key, _)) = self.take(&mut parts, &["stimulus"]) {
            let message = "a stimulus from `.stimulus` is not supported; write its commands here";
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
            return None;
        }
        let supply = [self.next_word(&mut parts)?, self.next_word(&mut parts)?];
        self.note_supply(scope, &supply);
        let nodes = (0..width).map(|_| self.digital_terminal(&mut parts)).collect::<Option<_>>()?;
        self.name_ports(scope, "out");
        let io = self.digital_model(&mut parts, "uio")?;
        let mut reader = Reader {
            scope,
            tokens: tokens(args, 2 + width + 1).into_iter().peekable(),
            span: element.span,
            format,
            cycle,
            commands: Vec::new(),
            labels: HashMap::new(),
            loops: Vec::new(),
        };
        while self.command_of_stimulus(&mut reader)? {}
        let program = self.finish_stimulus(reader, width)?;
        let device = Primitive {
            name: parts.name,
            shape: Shape::stimulus(width),
            nodes,
            timing: None,
            io,
            choice: DelayChoice::Typical,
            copies: self.scopes[scope].multiplier,
            stimulus: Some(Arc::new(program)),
            behavior: None,
            analog: Vec::new(),
            contents: None,
            leads: vec![None; width],
        };
        self.add_digital(device, Place { scope, span: element.span, supply, level })
    }

    /// The width and the format, and the arguments after them.
    fn stimulus_type<'a>(&mut self, element: &'a Element) -> Option<(Format, &'a [Arg])> {
        let (group, rest) = match &element.args[..] {
            [Arg::Group(group), rest @ ..] | [_, Arg::Group(group), rest @ ..] => (group, rest),
            _ => {
                let message = "write `stim(width, format)`, such as `stim(8, 44)`";
                self.scopes.error(code::INCOMPLETE_ELEMENT, message, element.span);
                return None;
            }
        };
        let words = match &group.args[..] {
            [Arg::Value(Value::Word(width)), Arg::Value(Value::Word(format))] => {
                let digits = format.text.chars().map(|digit| match digit {
                    '1' | '3' | '4' => digit.to_digit(10).map(|bits| bits as usize),
                    _ => None,
                });
                width.text.parse::<usize>().ok().zip(digits.collect::<Option<Vec<_>>>())
            }
            _ => None,
        };
        let message = match words {
            Some((width, format)) if width == format.iter().sum::<usize>() && width <= WIDEST => {
                return Some((Format(format), rest));
            }
            Some((width, _)) if width > WIDEST => {
                format!("a stimulus has no more than {WIDEST} nodes")
            }
            _ => "the format has a digit 1, 3 or 4 for each column of a value, and their sum is \
                  the width, as in `stim(8, 44)`"
                .to_owned(),
        };
        self.scopes.error(code::BAD_VALUE, message, group.span);
        None
    }

    /// Reads one command. Returns false at the end.
    fn command_of_stimulus(&mut self, reader: &mut Reader<'_>) -> Option<bool> {
        match reader.tokens.next() {
            None => Some(false),
            Some(Token::Assign(name, values)) => {
                self.setting_of_stimulus(reader, name, values)?;
                Some(true)
            }
            Some(Token::Value(Value::Word(word))) if word.text == "repeat" => {
                let rounds = self.rounds(reader, true)?;
                reader.loops.push(reader.commands.len());
                reader.commands.push((Command::Repeat(rounds), word.span));
                Some(true)
            }
            Some(Token::Value(Value::Word(word))) if word.text == "endrepeat" => {
                if reader.loops.pop().is_none() {
                    let message = "this `ENDREPEAT` has no `REPEAT`";
                    self.scopes.error(code::BAD_VALUE, message, word.span);
                    return None;
                }
                reader.commands.push((Command::EndRepeat, word.span));
                Some(true)
            }
            Some(Token::Value(value)) => {
                let span = value.span();
                let time = self.time_of_stimulus(reader, value)?;
                let action = self.action_of_stimulus(reader)?;
                reader.commands.push((Command::Timed(time, action), span));
                Some(true)
            }
        }
    }

    /// `LABEL=name`. The parameters of the device were read before.
    fn setting_of_stimulus(
        &mut self,
        reader: &mut Reader<'_>,
        name: &Word,
        values: &[Value],
    ) -> Option<()> {
        match (name.text.as_str(), values) {
            ("label", [Value::Word(label)]) => {
                let place = (reader.commands.len(), reader.loops.clone());
                if reader.labels.insert(label.text.clone(), place).is_some() {
                    let message = format!("there is another `LABEL={}` before this", label.text);
                    self.scopes.error(code::BAD_VALUE, message, label.span);
                    return None;
                }
                Some(())
            }
            ("io_level" | "timestep", _) => Some(()),
            ("file", _) => {
                let message = "commands from a file are not supported; write them here, or use \
                               `FSTIM` for a table of times and values";
                self.scopes.error(code::BAD_VALUE, message, name.span);
                None
            }
            (other, _) => {
                let message = format!("a stimulus has no parameter `{other}`");
                self.scopes.error(code::UNKNOWN_PARAMETER, message, name.span);
                None
            }
        }
    }

    /// Reads a time such as `10ns`, `+5ns`, `3c` or `+{delay}`. It stays as
    /// written until the loops are known.
    fn time_of_stimulus(&mut self, reader: &mut Reader<'_>, value: Value) -> Option<Time> {
        let (value, is_relative) = match value {
            Value::Word(mut word) if word.text.starts_with('+') => {
                word.text.remove(0);
                let value = if word.text.is_empty() {
                    self.next_of_stimulus(reader, "a time")?
                } else {
                    Value::Word(word)
                };
                (value, true)
            }
            value => (value, false),
        };
        let cycles = match &value {
            Value::Word(word) => word.text.strip_suffix('c').and_then(ohmic_base::parse_number),
            _ => None,
        };
        let seconds = match cycles {
            Some(cycles) => cycles * reader.cycle,
            None => self.scopes.number(reader.scope, &value)?,
        };
        if !(seconds >= 0.0 && seconds.is_finite()) {
            let message = format!("{seconds} is not a time");
            self.scopes.error(code::BAD_VALUE, message, value.span());
            return None;
        }
        Some(if is_relative { Time::After(seconds) } else { Time::At(seconds) })
    }

    fn action_of_stimulus(&mut self, reader: &mut Reader<'_>) -> Option<Action> {
        let word = self.word_of_stimulus(reader, "a value, `INCR BY`, `DECR BY` or `GOTO`")?;
        match word.text.as_str() {
            "incr" | "decr" => {
                self.keyword_of_stimulus(reader, "by")?;
                let number = self.word_of_stimulus(reader, "a number")?;
                let number = self.bits(&reader.format, &number)?;
                Some(if word.text == "incr" {
                    Action::Add(number)
                } else {
                    Action::Subtract(number)
                })
            }
            "goto" => self.jump(reader),
            _ => self.signals(&reader.format, &word).map(Action::Set),
        }
    }

    /// `label n TIMES` or `label UNTIL GE value`.
    fn jump(&mut self, reader: &mut Reader<'_>) -> Option<Action> {
        let label = self.word_of_stimulus(reader, "a label")?;
        let target = match reader.labels.get(&label.text) {
            Some((target, loops)) if *loops == reader.loops => *target,
            Some(_) => {
                let message = "a `GOTO` cannot enter or leave a `REPEAT`";
                self.scopes.error(code::BAD_VALUE, message, label.span);
                return None;
            }
            None => {
                let message = format!("there is no `LABEL={}` before this", label.text);
                self.scopes.error(code::BAD_VALUE, message, label.span);
                return None;
            }
        };
        if !matches!(reader.tokens.peek(), Some(Token::Value(Value::Word(word))) if word.text == "until")
        {
            return Some(Action::Jump(target, self.rounds(reader, false)?));
        }
        reader.tokens.next();
        let word = self.word_of_stimulus(reader, "`GT`, `GE`, `LT` or `LE`")?;
        let comparison = match word.text.as_str() {
            "gt" => Comparison::Greater,
            "ge" => Comparison::GreaterOrEqual,
            "lt" => Comparison::Less,
            "le" => Comparison::LessOrEqual,
            _ => {
                let message = "expected `GT`, `GE`, `LT` or `LE` here";
                self.scopes.error(code::BAD_VALUE, message, word.span);
                return None;
            }
        };
        let number = self.word_of_stimulus(reader, "a number")?;
        Some(Action::JumpUntil(target, comparison, self.bits(&reader.format, &number)?))
    }

    /// `n TIMES`, or `FOREVER` for a `REPEAT`. -1 means forever, too.
    fn rounds(&mut self, reader: &mut Reader<'_>, is_repeat: bool) -> Option<Rounds> {
        let value = self.next_of_stimulus(reader, "a number of rounds")?;
        if is_repeat && matches!(&value, Value::Word(word) if word.text == "forever") {
            return Some(None);
        }
        let number = self.scopes.number(reader.scope, &value)?;
        self.keyword_of_stimulus(reader, "times")?;
        if number == -1.0 {
            return Some(None);
        }
        let least = if is_repeat { 1.0 } else { 0.0 };
        if number.fract() != 0.0 || !(least..=f64::from(u32::MAX)).contains(&number) {
            let message = format!("{number} is not a number of rounds; -1 means forever");
            self.scopes.error(code::BAD_VALUE, message, value.span());
            return None;
        }
        Some(Some(number as u32))
    }

    fn next_of_stimulus(&mut self, reader: &mut Reader<'_>, what: &str) -> Option<Value> {
        match reader.tokens.next() {
            Some(Token::Value(value)) => Some(value),
            other => {
                let span = match other {
                    Some(Token::Assign(name, _)) => name.span,
                    _ => reader.span,
                };
                let message = format!("expected {what} here");
                self.scopes.error(code::INCOMPLETE_ELEMENT, message, span);
                None
            }
        }
    }

    fn word_of_stimulus(&mut self, reader: &mut Reader<'_>, what: &str) -> Option<Word> {
        match self.next_of_stimulus(reader, what)? {
            Value::Word(word) => Some(word),
            other => {
                let message = format!("expected {what} here");
                self.scopes.error(code::INCOMPLETE_ELEMENT, message, other.span());
                None
            }
        }
    }

    fn keyword_of_stimulus(&mut self, reader: &mut Reader<'_>, keyword: &str) -> Option<()> {
        let what = format!("`{}`", keyword.to_uppercase());
        let word = self.word_of_stimulus(reader, &what)?;
        if word.text == keyword {
            return Some(());
        }
        let message = format!("expected {what} here");
        self.scopes.error(code::INCOMPLETE_ELEMENT, message, word.span);
        None
    }

    fn signals(&mut self, format: &Format, word: &Word) -> Option<Vec<Signal>> {
        let signals = format.signals(&word.text);
        if signals.is_none() {
            let message = format!(
                "`{}` does not fit the format; it needs {} digits, or `X`, `Z`, `R` or `F` in \
                 their place",
                word.text,
                format.0.len()
            );
            self.scopes.error(code::BAD_VALUE, message, word.span);
        }
        signals
    }

    /// The bits of a number.
    fn bits(&mut self, format: &Format, word: &Word) -> Option<Vec<bool>> {
        let bit = |signal| match signal {
            Signal::Level(Level::Zero) => Some(false),
            Signal::Level(Level::One) => Some(true),
            _ => None,
        };
        let bits: Option<Vec<bool>> = self.signals(format, word)?.into_iter().map(bit).collect();
        if bits.is_none() {
            let message = format!("`{}` is not a number", word.text);
            self.scopes.error(code::BAD_VALUE, message, word.span);
        }
        bits
    }

    /// Makes the times in loops relative and checks the result.
    fn finish_stimulus(&mut self, reader: Reader<'_>, width: usize) -> Option<Stimulus> {
        let error = |elaborator: &mut Self, message: String, span| {
            elaborator.scopes.error(code::BAD_VALUE, message, span);
        };
        if let Some(open) = reader.loops.last() {
            error(self, "this `REPEAT` has no `ENDREPEAT`".to_owned(), reader.commands[*open].1);
            return None;
        }
        let (mut commands, spans): (Vec<Command>, Vec<_>) = reader.commands.into_iter().unzip();
        if commands.is_empty() {
            error(self, "this stimulus has no commands".to_owned(), reader.span);
            return None;
        }
        if let Err((index, before)) = make_relative(&mut commands) {
            error(self, format!("this is earlier than the time before it, {before}"), spans[index]);
            return None;
        }
        let stimulus = Stimulus::new(width, commands);
        match stimulus.check() {
            None => {}
            Some(Fault::Late(index, now)) => {
                let message = format!("this time has passed, as the loops before it end at {now}");
                error(self, message, spans[index]);
                return None;
            }
            Some(Fault::Stuck(index)) => {
                error(self, "this loop takes no time, or less than 1 ps".to_owned(), spans[index]);
                return None;
            }
            Some(Fault::Unchecked(index)) => {
                let message = "the loops before this are too long to check whether its time has \
                               passed when they end; if so, it happens at once";
                self.scopes.warn(code::INFORMATION_IGNORED, message, spans[index]);
            }
        }
        Some(stimulus)
    }
}

/// Everything after the first `skipped` values, which are nodes and a model.
fn tokens(args: &[Arg], skipped: usize) -> Vec<Token<'_>> {
    let mut left = skipped;
    let mut tokens = Vec::new();
    for arg in args {
        match arg {
            Arg::Assign(key, values) => tokens.push(Token::Assign(&key.name, values)),
            other => {
                for value in Flat::new(std::slice::from_ref(other)).positional {
                    if left == 0 {
                        tokens.push(Token::Value(value));
                    } else {
                        left -= 1;
                    }
                }
            }
        }
    }
    tokens
}

impl Format {
    /// The signals of a value. A letter that is no digit stands for all bits of
    /// its column.
    pub(super) fn signals(&self, text: &str) -> Option<Vec<Signal>> {
        if text.chars().count() != self.0.len() {
            return None;
        }
        let mut signals = Vec::new();
        for (letter, &bits) in text.chars().zip(&self.0) {
            if let Some(digit) = letter.to_digit(1 << bits) {
                let level = |bit| if digit >> bit & 1 == 1 { Level::One } else { Level::Zero };
                signals.extend((0..bits).rev().map(|bit| Signal::Level(level(bit))));
                continue;
            }
            let signal = match letter {
                'x' => Signal::Level(Level::Unknown),
                'r' => Signal::Level(Level::Rising),
                'f' => Signal::Level(Level::Falling),
                'z' => Signal::Off,
                _ => return None,
            };
            signals.extend(std::iter::repeat_n(signal, bits));
        }
        Some(signals)
    }
}

/// Turns the absolute times inside loops into delays after the command before.
/// In a `REPEAT` they count from its start. An error is a time that lies before
/// the last one.
fn make_relative(commands: &mut [Command]) -> Result<(), (usize, f64)> {
    let mut in_jump = vec![false; commands.len()];
    for (index, command) in commands.iter().enumerate() {
        if let Command::Timed(_, Action::Jump(target, _) | Action::JumpUntil(target, ..)) = command
        {
            in_jump[*target..=index].fill(true);
        }
    }
    // The time of the last command if every loop ran once, and what it was
    // before each open `REPEAT`.
    let (mut last, mut outer) = (0.0, Vec::new());
    for (index, command) in commands.iter_mut().enumerate() {
        match command {
            Command::Repeat(rounds) => {
                outer.push((last, f64::from(rounds.unwrap_or(1))));
                last = 0.0;
            }
            Command::EndRepeat => {
                let (before, rounds) = outer.pop().unwrap_or_default();
                last = before + rounds * last;
            }
            Command::Timed(Time::After(delay), _) => last += *delay,
            Command::Timed(time @ Time::At(_), _) => {
                let Time::At(at) = *time else { continue };
                // Rounding of the sum of delays does not count.
                if at < last * (1.0 - 1e-9) {
                    return Err((index, last));
                }
                if in_jump[index] || !outer.is_empty() {
                    *time = Time::After((at - last).max(0.0));
                }
                last = at;
            }
        }
    }
    Ok(())
}
