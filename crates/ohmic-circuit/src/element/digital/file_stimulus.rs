//! `FSTIM` of `PSpice`: a device that plays signals from a file.
//!
//! `uname fstim(outputs) power ground nodes... io-model file=name [io_level=n]
//! [signames= names...]`. The file has the names of its signals, an empty line, and
//! then a line for each time with the values of all signals.

use std::sync::Arc;

use ohmic_base::Dialect;
use ohmic_event::{Action, Command, DelayChoice, Primitive, Shape, Signal, Stimulus, Time};
use ohmic_syntax::{Arg, Element, Value};

use super::stimulus::Format;
use super::{Parts, Place};
use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

/// Most signals of a file. The guide of `PSpice` has 255.
const MOST_SIGNALS: usize = 4096;
/// So many bytes for the commands count as one more element.
const BYTES_PER_ELEMENT: usize = 64;
/// About what a command needs beside one byte for each value.
const BYTES_PER_COMMAND: usize = 64;
/// Times closer than this share of them are the same, as sums are rounded.
const SAME_TIME: f64 = 1e-12;

/// The names that a file begins with.
struct Header {
    names: Vec<String>,
    /// The columns of the values.
    format: Format,
    /// What all times are multiplied with.
    scale: f64,
}

impl Elaborator {
    pub(super) fn file_stimulus(
        &mut self,
        scope: ScopeId,
        element: &Element,
        (shape, args): (Shape, &[Arg]),
    ) -> Option<()> {
        let (args, given) = self.signal_names(args)?;
        let mut parts = Parts {
            scope,
            span: element.span,
            letter: 'u',
            name: format!("{}{}", self.scopes[scope].path, element.name.text),
            args: Flat::new(args),
            usage: "a power and a ground node, its nodes, an I/O model and `file=`",
        };
        let level = self.interface_level(&mut parts)?;
        let file = self.file_of_device(&mut parts)?;
        self.no_parameter_left(&parts)?;
        let Some((name, span)) = file else {
            let message = "a stimulus from a file needs `file=` with the name of the file";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, element.span);
            return None;
        };
        let width = shape.outputs();
        self.count_names(&parts, &shape)?;
        let supply = [self.next_word(&mut parts)?, self.next_word(&mut parts)?];
        self.note_supply(scope, &supply);
        let written = (0..width).filter_map(|index| parts.args.positional.word(index));
        let mut names: Vec<String> = written.map(str::to_owned).collect();
        if given.len() > width {
            let message = format!("there are {} names of signals for {width} nodes", given.len());
            self.scopes.error(code::BAD_VALUE, message, element.span);
            return None;
        }
        // Those that are missing are called like their nodes.
        names.iter_mut().zip(given).for_each(|(name, given)| *name = given);
        let nodes = self.digital_terminals(&mut parts, &shape)?;
        let io = self.digital_model(&mut parts, "uio")?;
        let text = self.text_of_device(&name, span)?;
        let room = self.scopes.context.limits.elements.saturating_sub(self.states);
        let (commands, size) = read(&text, &names, (self.scopes.dialect, room))
            .map_err(|message| {
                self.scopes.error(code::BAD_VALUE, format!("`{name}`: {message}"), span);
            })
            .ok()?;
        self.states += size;
        let device = Primitive {
            name: parts.name,
            shape,
            nodes,
            timing: None,
            io,
            choice: DelayChoice::Typical,
            copies: self.scopes[scope].multiplier,
            stimulus: Some(Arc::new(Stimulus::new(width, commands))),
            behavior: None,
            analog: Vec::new(),
            contents: None,
            leads: vec![None; width],
        };
        self.add_digital(device, Place { scope, span: element.span, supply, level })
    }

    /// Splits off `SIGNAMES=` with all names after it.
    fn signal_names<'a>(&mut self, args: &'a [Arg]) -> Option<(&'a [Arg], Vec<String>)> {
        let is_list = |arg: &Arg| matches!(arg, Arg::Assign(key, _) if key.name.text == "signames");
        let Some(start) = args.iter().position(is_list) else { return Some((args, Vec::new())) };
        let mut names = Vec::new();
        for arg in &args[start..] {
            let values = match arg {
                Arg::Assign(key, values) if key.name.text == "signames" => values,
                Arg::Value(value) => std::slice::from_ref(value),
                Arg::Assign(key, _) => {
                    let message = "`signames` and its names come last";
                    self.scopes.error(code::BAD_VALUE, message, key.name.span);
                    return None;
                }
                _ => &[],
            };
            for value in values {
                match value {
                    Value::Word(word) if !word.text.starts_with('|') => {
                        names.push(word.text.clone());
                    }
                    other => {
                        let message = "expected the name of a signal; an expression between `|` is \
                                       not supported";
                        self.scopes.error(code::BAD_VALUE, message, other.span());
                        return None;
                    }
                }
            }
        }
        Some((&args[..start], names))
    }
}

/// A line without its comment. The parser of a netlist has the same rules.
fn content(line: &str) -> &str {
    let line = line.trim();
    if line.starts_with('*') { "" } else { line.split(';').next().unwrap_or("").trim_end() }
}

/// Reads the signals called `names` from the text of a file. Returns also for how many
/// elements they count, which are `room` at most: a short file can fill many nodes.
fn read(
    text: &str,
    names: &[String],
    (dialect, room): (Dialect, usize),
) -> Result<(Vec<Command>, usize), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let size = |commands: usize| commands * (BYTES_PER_COMMAND + names.len()) / BYTES_PER_ELEMENT;
    let mut lines = text.lines().enumerate();
    let header = Header::read(&mut lines, dialect)?;
    let mut places = Vec::with_capacity(names.len());
    for name in names {
        let is_it = |other: &String| other.eq_ignore_ascii_case(name);
        let place = header.names.iter().position(is_it);
        places.push(place.ok_or_else(|| format!("the file has no signal `{name}`"))?);
    }
    let mut commands: Vec<Command> = Vec::new();
    let (mut now, mut last) = (0.0, None);
    for (index, line) in lines {
        let line = content(line).to_ascii_lowercase();
        if line.is_empty() {
            continue;
        }
        let wrong = |what: String| format!("line {}: {what}", index + 1);
        let (time, values) = header.row(&line, now, dialect).map_err(wrong)?;
        if time < now * (1.0 - SAME_TIME) {
            return Err(wrong(format!("the time {time} is before that of the line above, {now}")));
        }
        let time = time.max(now);
        now = time;
        let values: Vec<Signal> = places.iter().map(|&place| values[place]).collect();
        if last.as_ref() == Some(&values) {
            continue;
        }
        // Of several lines for one time the last one counts.
        if matches!(commands.last(), Some(Command::Timed(Time::At(at), _)) if *at == time) {
            commands.pop();
        }
        last = Some(values.clone());
        commands.push(Command::Timed(Time::At(time), Action::Set(values)));
        if size(commands.len()) > room {
            return Err(wrong("the netlist has no room for so many values".to_owned()));
        }
    }
    if commands.is_empty() {
        return Err("there are no values; an empty line comes between them and the names".into());
    }
    let size = size(commands.len());
    Ok((commands, size))
}

impl Header {
    /// Reads the names up to the first empty line after them. Comments are no
    /// empty lines.
    fn read<'a>(
        lines: &mut impl Iterator<Item = (usize, &'a str)>,
        dialect: Dialect,
    ) -> Result<Self, String> {
        let mut list = String::new();
        let mut scale = 1.0;
        for (index, line) in lines {
            if line.trim().is_empty() {
                if list.trim().is_empty() {
                    continue;
                }
                break;
            }
            let line = content(line).to_ascii_lowercase();
            let Some(value) = line.strip_prefix("timescale") else {
                list.push_str(&line);
                list.push(' ');
                continue;
            };
            let value = value.trim_start().strip_prefix('=').map(str::trim);
            let value = value.and_then(|value| dialect.parse_number(value));
            scale = value.filter(|scale| *scale > 0.0 && scale.is_finite()).ok_or_else(|| {
                format!("line {}: `TIMESCALE=` needs a number above zero", index + 1)
            })?;
        }
        let mut header = Self { names: Vec::new(), format: Format(Vec::new()), scale };
        header.columns(&list)?;
        if header.names.is_empty() || header.names.len() > MOST_SIGNALS {
            return Err(format!(
                "the file must begin with the names of 1 to {MOST_SIGNALS} signals, but there are \
                 {}",
                header.names.len()
            ));
        }
        Ok(header)
    }

    /// Reads names, `oct(...)` and `hex(...)`.
    fn columns(&mut self, list: &str) -> Result<(), String> {
        let is_between = |sign: char| sign.is_whitespace() || sign == ',';
        let mut rest = list.trim_start_matches(is_between);
        while !rest.is_empty() {
            let end = rest.find(|sign| is_between(sign) || "()".contains(sign));
            let (word, after) = rest.split_at(end.unwrap_or(rest.len()));
            let bits = match word {
                "oct" => 3,
                "hex" => 4,
                _ => 1,
            };
            rest = after.trim_start_matches(is_between);
            let Some(inside) = rest.strip_prefix('(').filter(|_| bits > 1) else {
                if word.is_empty() {
                    return Err("only `OCT` and `HEX` have a parenthesis after them".to_owned());
                }
                self.names.push(word.to_owned());
                self.format.0.push(1);
                continue;
            };
            let (group, after) = inside
                .split_once(')')
                .ok_or_else(|| format!("`{word}(` has no closing parenthesis"))?;
            let names = group.split(is_between).filter(|name| !name.is_empty());
            let before = self.names.len();
            self.names.extend(names.map(str::to_owned));
            if self.names.len() - before != bits {
                return Err(format!("`{word}({group})` needs {bits} names"));
            }
            self.format.0.push(bits);
            rest = after.trim_start_matches(is_between);
        }
        Ok(())
    }

    /// The time of a line and the values of all signals.
    fn row(&self, line: &str, now: f64, dialect: Dialect) -> Result<(f64, Vec<Signal>), String> {
        let (is_relative, line) = match line.strip_prefix('+') {
            Some(line) => (true, line.trim_start()),
            None => (false, line),
        };
        let (time, values) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let seconds = dialect.parse_number(time).map(|time| time * self.scale);
        let seconds = seconds.filter(|time| *time >= 0.0 && time.is_finite());
        let seconds = seconds.ok_or_else(|| format!("`{time}` is not a time"))?;
        let values: String = values.split_whitespace().collect();
        let signals = self.format.signals(&values).ok_or_else(|| {
            format!(
                "`{values}` does not fit; there are {} columns, each with a digit or `X`, `Z`, `R` \
                 or `F`",
                self.format.0.len()
            )
        })?;
        Ok((if is_relative { now + seconds } else { seconds }, signals))
    }
}

#[cfg(test)]
mod tests {
    use ohmic_event::Level;

    use super::*;

    /// The values of the signals after each time in nanoseconds.
    fn play(text: &str, names: &str) -> Result<String, String> {
        let names: Vec<String> = names.split(' ').map(str::to_owned).collect();
        let (commands, _) = read(text, &names, (Dialect::Pspice, 100))?;
        let letter = |signal: &Signal| match signal {
            Signal::Level(Level::Zero) => '0',
            Signal::Level(Level::One) => '1',
            Signal::Level(Level::Unknown) => 'X',
            Signal::Level(Level::Rising) => 'R',
            Signal::Level(Level::Falling) => 'F',
            Signal::Off => 'Z',
        };
        let show = |command: &Command| match command {
            Command::Timed(Time::At(time), Action::Set(values)) => {
                let values: String = values.iter().map(letter).collect();
                format!("{}:{values}", (time * 1e9).round())
            }
            _ => String::new(),
        };
        Ok(commands.iter().map(show).collect::<Vec<_>>().join(" "))
    }

    /// The example of the Reference Guide with both kinds of times.
    const SCALED: &str = "TIMESCALE=10ns ; must appear on separate line
Clock, Reset, In1, In2
HEX(Addr7 Addr6 Addr5 Addr4) HEX(Addr3 Addr2 Addr1 Addr0)
ReadWrite

0 0000 00 0
1 110R 4E 0 ; transition occurs at 10ns
2 0101 4E 1
+ 3 1111 4E 1 ; transition occurs at 50ns
7 011F C3 0 ; transition occurs at 70ns
8 11X0 C3 1
";

    #[test]
    fn the_example_of_the_guide() {
        let all = "clock reset in1 in2 addr7 addr6 addr5 addr4 addr3 addr2 addr1 addr0 readwrite";
        assert_eq!(
            play(SCALED, all).unwrap(),
            "0:0000000000000 10:110R010011100 20:0101010011101 50:1111010011101 70:011F110000110 \
             80:11X0110000111"
        );
        // Only changes of the signals that are used count.
        assert_eq!(play(SCALED, "ADDR7 readwrite").unwrap(), "0:00 20:01 70:10 80:11");
    }

    #[test]
    fn values_can_stand_apart() {
        let text =
            "* names\n\na OCT(b, c d)\n* no empty line\ne\n\n0 1 7 Z\n0 0 5 0\n+5n RFX\n5n R F 1";
        assert_eq!(play(text, "a b c d e").unwrap(), "0:01010 5:RFFF1");
    }

    /// 0.1 + 0.2 is more than 0.3 in a computer.
    #[test]
    fn sums_of_times_are_rounded() {
        let text = "\u{feff}a\n\n0 0\n+0.1 1\n+0.2 0\n0.3 X\n5 0";
        assert_eq!(play(text, "a").unwrap(), "0:0 100000000:1 300000000:X 5000000000:0");
    }

    /// A short file must not fill the memory through many nodes with one signal.
    #[test]
    fn a_file_has_a_limited_size() {
        let text = |lines: usize| {
            let row = |line| format!("{line} {}\n", line % 2);
            "a\n\n".to_owned() + &(0..lines).map(row).collect::<String>()
        };
        assert!(play(&text(100), "a").is_err());
        assert!(play(&text(90), "a").is_ok());
        let wide = ["a"; 640].join(" ");
        assert!(play(&text(10), &wide).unwrap_err().contains("line 12: the netlist has no room"));
        assert!(play(&text(9), &wide).is_ok());
    }

    #[test]
    fn mistakes_name_their_line() {
        for (text, why) in [
            ("a b\n\n0 00\n1 0", "line 4: `0` does not fit"),
            ("a b\n\n2 00\n1 01", "line 4: the time 1 is before"),
            ("a b\n\nx 00", "line 3: `x` is not a time"),
            ("a b\n\n-1 00", "line 3: `-1` is not a time"),
            ("a b\n0 00", "no values"),
            ("TIMESCALE=0\na b\n\n0 00", "line 1: `TIMESCALE=`"),
            ("a c\n\n0 00", "no signal `b`"),
            ("oct(a b)\n\n0 0", "needs 3 names"),
            ("hex(a b\n\n0 0", "no closing parenthesis"),
            ("a (b)\n\n0 0", "only `OCT` and `HEX`"),
            ("", "names of 1 to"),
        ] {
            let message = play(text, "a b").unwrap_err();
            assert!(message.contains(why), "{text:?}: {message}");
        }
    }
}
