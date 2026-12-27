//! Value change dumps, the files of clause 18 of IEEE 1364-2005 that waveform viewers read.
//!
//! This has the pieces that several writers share, and a [`Reader`]. A file begins with the names
//! of its signals in their scopes, each with a short code, and goes on with times and what changes
//! at them. Every bit has one of four states: `0`, `1`, `x` for unknown and `z` for not driven.

mod read;

use std::fmt::Write as _;

pub use read::{Change, Named, Reader, Value};

/// The finest unit of time in a file, as a power of ten of a second.
const FEMTOSECOND: i32 = -15;
/// The units that the standard knows, by their power of ten.
const UNITS: [(&str, i32); 6] =
    [("s", 0), ("ms", -3), ("us", -6), ("ns", -9), ("ps", -12), ("fs", -15)];

/// The step of time in a file: 1, 10 or 100 of a unit from seconds to femtoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick(i32);

impl Tick {
    /// A power of ten of a second, from -15 to 2.
    #[must_use]
    pub fn of_power(power: i32) -> Option<Self> {
        (FEMTOSECOND..=2).contains(&power).then_some(Self(power))
    }

    /// The finest one in which `stop` seconds are still a number that programs can count: a
    /// femtosecond for 2.5 hours.
    #[must_use]
    pub fn reaching(stop: f64) -> Self {
        let fits = |power: &i32| stop * 10_f64.powi(-power) < i64::MAX as f64;
        Self((FEMTOSECOND..=2).find(fits).unwrap_or(2))
    }

    /// The nearest tick to a time in seconds.
    #[must_use]
    pub fn count(self, seconds: f64) -> u64 {
        (seconds * 10_f64.powi(-self.0)).round() as u64
    }

    /// Its length in seconds.
    #[must_use]
    pub fn seconds(self) -> f64 {
        10_f64.powi(self.0)
    }

    /// Reads `10 ns` or `10ns`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let digits = text.find(|sign: char| !sign.is_ascii_digit())?;
        let zeros = match &text[..digits] {
            "1" => 0,
            "10" => 1,
            "100" => 2,
            _ => return None,
        };
        let unit = text[digits..].trim_start();
        UNITS.iter().find(|(name, _)| *name == unit).map(|(_, power)| Self(power + zeros))
    }
}

impl std::fmt::Display for Tick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let unit = UNITS.iter().find(|(_, power)| *power <= self.0).unwrap_or(&UNITS[5]);
        write!(f, "{} {}", 10_u32.pow((self.0 - unit.1).unsigned_abs()), unit.0)
    }
}

/// What a signal is to the program that shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Bits that something drives.
    Wire,
    /// Bits that procedures assign.
    Reg,
    /// A whole number of 32 bits.
    Integer,
    /// A real number.
    Real,
}

impl Kind {
    const fn word(self) -> &'static str {
        match self {
            Self::Wire => "wire",
            Self::Reg => "reg",
            Self::Integer => "integer",
            Self::Real => "real",
        }
    }
}

/// A signal at the head of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    /// The scopes around it and its name.
    pub path: Vec<String>,
    /// What it is.
    pub kind: Kind,
    /// Its bits.
    pub width: u32,
    /// The numbers of the first and the last bit, for a vector.
    pub range: Option<(i64, i64)>,
    /// Its number, see [`code`]. Signals with the same number are one under several names.
    pub number: usize,
}

/// Writes everything before the first time. Signals of one scope stand together.
#[must_use]
pub fn header(date: &str, program: &str, tick: Tick, signals: &[Declaration]) -> String {
    let mut text = String::new();
    if !date.is_empty() {
        let _ = writeln!(text, "$date {date} $end");
    }
    let _ = writeln!(text, "$version {program} $end\n$timescale {tick} $end");
    let scopes = |signal: &Declaration| signal.path.len().saturating_sub(1);
    let mut order: Vec<&Declaration> = signals.iter().collect();
    order.sort_by(|a, b| a.path[..scopes(a)].cmp(&b.path[..scopes(b)]));
    let mut around: &[String] = &[];
    for signal in order {
        let own = &signal.path[..scopes(signal)];
        let shared = around.iter().zip(own).take_while(|(a, b)| a == b).count();
        text.push_str(&"$upscope $end\n".repeat(around.len() - shared));
        for scope in &own[shared..] {
            let _ = writeln!(text, "$scope module {} $end", word(scope));
        }
        around = own;
        let name = signal.path.last().map_or("", String::as_str);
        let (kind, code) = (signal.kind.word(), code(signal.number));
        let _ = write!(text, "$var {kind} {} {code} {}", signal.width, word(name));
        if let Some((left, right)) = signal.range {
            let _ = write!(text, " [{left}:{right}]");
        }
        text.push_str(" $end\n");
    }
    text.push_str(&"$upscope $end\n".repeat(around.len()));
    text.push_str("$enddefinitions $end\n");
    text
}

/// A name without blanks, which end a word in the file.
fn word(name: &str) -> String {
    let word: String = name.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
    match &*word {
        "" => "_".to_owned(),
        "$end" => "_$end".to_owned(),
        _ => word,
    }
}

/// The short name of a signal, out of printable characters.
#[must_use]
pub fn code(mut number: usize) -> String {
    const FIRST: u8 = b'!';
    const COUNT: usize = 94;
    let mut code = String::new();
    loop {
        code.push(char::from(FIRST + (number % COUNT) as u8));
        number /= COUNT;
        if number == 0 {
            return code;
        }
        number -= 1;
    }
}

/// Adds the line for one bit.
pub fn push_bit(text: &mut String, state: char, code: &str) {
    text.push(state);
    text.push_str(code);
    text.push('\n');
}

/// Adds the line for a vector, whose highest bit comes first. Bits on the left that a reader puts
/// there again are left out.
pub fn push_vector(text: &mut String, states: &str, code: &str) {
    let states = states.as_bytes();
    let is_implied = |pair: &&[u8]| {
        let (first, next) = (pair[0], pair[1]);
        first == b'0' && next == b'1' || first == next && first != b'1'
    };
    let first = states.windows(2).take_while(is_implied).count();
    text.push('b');
    text.extend(states[first..].iter().map(|state| char::from(*state)));
    text.push(' ');
    text.push_str(code);
    text.push('\n');
}

/// Adds the line for a real number, which reads back exactly.
pub fn push_real(text: &mut String, value: f64, code: &str) {
    let _ = writeln!(text, "r{value:?} {code}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_short_and_differ() {
        assert_eq!(code(0), "!");
        assert_eq!(code(93), "~");
        assert_eq!(code(94), "!!");
        let codes: std::collections::HashSet<String> = (0..100_000).map(code).collect();
        assert_eq!(codes.len(), 100_000);
        assert!(codes.iter().all(|code| code.len() <= 3));
    }

    #[test]
    fn ticks_have_the_units_of_the_standard() {
        for (power, text) in
            [(-15, "1 fs"), (-14, "10 fs"), (-10, "100 ps"), (0, "1 s"), (2, "100 s")]
        {
            let tick = Tick::of_power(power).unwrap();
            assert_eq!(tick.to_string(), text);
            assert_eq!(Tick::parse(text), Some(tick));
            assert_eq!(Tick::parse(&text.replace(' ', "")), Some(tick));
        }
        assert_eq!(Tick::of_power(-16), None);
        for wrong in ["", "1", "fs", "2 fs", "1 as", "-1 fs", "1000 fs"] {
            assert_eq!(Tick::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn long_times_have_a_coarser_tick() {
        assert_eq!(Tick::reaching(1.0).to_string(), "1 fs");
        assert_eq!(Tick::reaching(9000.0).to_string(), "1 fs");
        assert_eq!(Tick::reaching(1e4).to_string(), "10 fs");
        assert_eq!(Tick::reaching(f64::INFINITY).to_string(), "100 s");
        assert_eq!(Tick::reaching(1.0).count(1.5e-9), 1_500_000);
    }

    #[test]
    fn vectors_lose_the_bits_that_a_reader_adds() {
        let line = |states: &str| {
            let mut text = String::new();
            push_vector(&mut text, states, "!");
            text
        };
        for (states, short) in [
            ("0000", "0"),
            ("0010", "10"),
            ("1100", "1100"),
            ("xxxx", "x"),
            ("zzz1", "z1"),
            ("0x01", "0x01"),
            ("x001", "x001"),
            ("00z0", "0z0"),
        ] {
            assert_eq!(line(states), format!("b{short} !\n"), "{states}");
        }
    }

    #[test]
    fn a_header_has_scopes_inside_each_other() {
        let signal = |path: &str, number| Declaration {
            path: path.split('.').map(str::to_owned).collect(),
            kind: Kind::Wire,
            width: 1,
            range: None,
            number,
        };
        let bus = Declaration { width: 4, range: Some((3, 0)), ..signal("x1.x2.q", 3) };
        let signals = [signal("x1.a", 0), signal("b", 1), signal("x2.a b", 2), bus];
        let text = header("", "test", Tick(-12), &signals);
        assert_eq!(
            text,
            "$version test $end\n$timescale 1 ps $end\n$var wire 1 \" b $end\n\
             $scope module x1 $end\n$var wire 1 ! a $end\n$scope module x2 $end\n\
             $var wire 4 $ q [3:0] $end\n$upscope $end\n$upscope $end\n$scope module x2 $end\n\
             $var wire 1 # a_b $end\n$upscope $end\n$enddefinitions $end\n"
        );
    }
}
