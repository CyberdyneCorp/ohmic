//! Reads a value change dump. The file may come from anywhere, so nothing in it is trusted.

use std::collections::HashMap;
use std::str::SplitAsciiWhitespace;

use super::Tick;

/// Most signals of a file.
const MOST_SIGNALS: usize = 1 << 20;
/// Most bits of a vector.
const WIDEST: u32 = 1 << 16;
/// Most scopes inside each other.
const DEEPEST: usize = 1000;
/// Most bytes in all names with their scopes, which a short file could repeat many times.
const MOST_NAMES: usize = 64 << 20;

/// A signal of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// Its scopes and its name, with dots between them.
    pub path: String,
    /// Its bits.
    pub width: u32,
    /// The numbers of the first and the last bit, if the file has them.
    pub range: Option<(i64, i64)>,
    /// Which signal it is. Several names can mean the same one.
    pub signal: usize,
}

/// A new value of a signal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change<'t> {
    /// When, in ticks of the file.
    pub time: u64,
    /// The signal, see [`Named::signal`].
    pub signal: usize,
    /// What it is from there on.
    pub value: Value<'t>,
}

/// A value in a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'t> {
    /// The bits as `0`, `1`, `x` and `z` in either case. There can be fewer than the signal has;
    /// [`padded`](Self::padded) adds the others.
    Bits(&'t str),
    /// A real number.
    Real(f64),
}

impl Value<'_> {
    /// All `width` bits in small letters, the highest one first. A real number has none.
    #[must_use]
    pub fn padded(self, width: u32) -> Option<String> {
        let Value::Bits(bits) = self else { return None };
        let fill = match bits.chars().next()?.to_ascii_lowercase() {
            '1' => '0',
            other => other,
        };
        let missing = (width as usize).saturating_sub(bits.len());
        Some(
            std::iter::repeat_n(fill, missing)
                .chain(bits.chars())
                .collect::<String>()
                .to_lowercase(),
        )
    }
}

/// A file whose names have been read. As an iterator it gives the changes in the order of time,
/// and at most one mistake as its last item.
#[derive(Clone, Debug)]
pub struct Reader<'t> {
    words: SplitAsciiWhitespace<'t>,
    tick: Tick,
    names: Vec<Named>,
    /// The signal of each code, and its width.
    codes: HashMap<&'t str, (usize, u32)>,
    time: u64,
    is_over: bool,
}

impl<'t> Reader<'t> {
    /// Reads the head of a file. A mistake is a sentence.
    pub fn new(text: &'t str) -> Result<Self, String> {
        let mut reader = Self {
            words: text.split_ascii_whitespace(),
            tick: Tick(super::FEMTOSECOND),
            names: Vec::new(),
            codes: HashMap::new(),
            time: 0,
            is_over: false,
        };
        let (mut scopes, mut size, mut has_tick) = (Vec::new(), 0, false);
        loop {
            match reader.words.next() {
                Some("$enddefinitions") => {
                    reader.section()?;
                    break;
                }
                Some("$timescale") => {
                    let text = reader.section()?.join(" ");
                    let wrong = || format!("`{}` is not a time scale", shown(&text));
                    reader.tick = Tick::parse(&text).ok_or_else(wrong)?;
                    has_tick = true;
                }
                Some("$scope") => {
                    let [_, name] = reader.section()?[..] else {
                        return Err("a `$scope` needs a kind and a name".to_owned());
                    };
                    scopes.push(name);
                    if scopes.len() > DEEPEST {
                        return Err(format!("more than {DEEPEST} scopes lie inside each other"));
                    }
                }
                Some("$upscope") => {
                    reader.section()?;
                    scopes.pop().ok_or("there are more `$upscope` than `$scope`")?;
                }
                Some("$var") => {
                    let named = reader.variable(&scopes)?;
                    size += named.path.len();
                    if reader.names.len() >= MOST_SIGNALS || size > MOST_NAMES {
                        return Err("the file has too many signals".to_owned());
                    }
                    reader.names.push(named);
                }
                Some(word) if word.starts_with('$') => drop(reader.section()?),
                Some(word) => {
                    return Err(format!("`{}` stands before `$enddefinitions`", shown(word)));
                }
                None => return Err("the file has no `$enddefinitions`".to_owned()),
            }
        }
        if !has_tick {
            return Err("the file has no `$timescale`".to_owned());
        }
        Ok(reader)
    }

    /// The length of a tick.
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// All signals, in the order of the file.
    #[must_use]
    pub fn names(&self) -> &[Named] {
        &self.names
    }

    /// The time of the last change, or a later one at which nothing changes.
    #[must_use]
    pub const fn time(&self) -> u64 {
        self.time
    }

    /// The words up to `$end`. A comment may have many, of which the first ones are enough.
    fn section(&mut self) -> Result<Vec<&'t str>, String> {
        const ENOUGH: usize = 16;
        let mut words = Vec::new();
        loop {
            match self.words.next() {
                Some("$end") => return Ok(words),
                Some(word) if words.len() < ENOUGH => words.push(word),
                Some(_) => {}
                None => return Err("the file ends inside of a section".to_owned()),
            }
        }
    }

    fn variable(&mut self, scopes: &[&str]) -> Result<Named, String> {
        let words = self.section()?;
        let [_, width, code, name, rest @ ..] = &words[..] else {
            return Err("a `$var` needs a kind, a width, a code and a name".to_owned());
        };
        let width = width.parse().ok().filter(|width| (1..=WIDEST).contains(width));
        let width: u32 =
            width.ok_or_else(|| format!("`{}` needs a width from 1 to {WIDEST}", shown(name)))?;
        // The range can stand apart or at the end of the name.
        let brackets = rest.concat();
        let (name, brackets) = match name.find('[').filter(|at| *at > 0 && brackets.is_empty()) {
            Some(at) if width > 1 => name.split_at(at),
            _ => (*name, &*brackets),
        };
        let range = range(brackets);
        if range.is_some_and(|(left, right)| left.abs_diff(right) != u64::from(width) - 1) {
            return Err(format!("the range of `{}` does not fit its width", shown(name)));
        }
        let next = self.codes.len();
        let (signal, known) = *self.codes.entry(*code).or_insert((next, width));
        if known != width {
            return Err(format!("`{}` has another width than its code", shown(name)));
        }
        let mut path = scopes.join(".");
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(name);
        if range.is_none() && !brackets.is_empty() {
            path.push_str(brackets);
        }
        Ok(Named { path, width, range, signal })
    }

    /// The next change, or nothing at the end.
    fn change(&mut self) -> Result<Option<Change<'t>>, String> {
        while let Some(word) = self.words.next() {
            let (first, rest) = word.split_at_checked(1).ok_or_else(|| unknown(word))?;
            let (code, value) = match first {
                "#" => {
                    let time = rest.parse().map_err(|_| unknown(word))?;
                    if time < self.time {
                        return Err(format!("the time {time} is before {}", self.time));
                    }
                    self.time = time;
                    continue;
                }
                // What they contain are changes like all others.
                "$" if matches!(rest, "dumpvars" | "dumpall" | "dumpon" | "dumpoff" | "end") => {
                    continue;
                }
                "$" => {
                    self.section()?;
                    continue;
                }
                "b" | "B" => {
                    let code = self.words.next().ok_or("the file ends inside of a value")?;
                    (code, Value::Bits(rest))
                }
                "r" | "R" => {
                    let code = self.words.next().ok_or("the file ends inside of a value")?;
                    (code, Value::Real(rest.parse().map_err(|_| unknown(word))?))
                }
                _ => (rest, Value::Bits(first)),
            };
            let &(signal, width) = self
                .codes
                .get(code)
                .ok_or_else(|| format!("no signal has the code `{}`", shown(code)))?;
            if let Value::Bits(bits) = value {
                let is_bit = |bit: u8| matches!(bit, b'0' | b'1' | b'x' | b'X' | b'z' | b'Z');
                if bits.is_empty() || bits.len() > width as usize || !bits.bytes().all(is_bit) {
                    return Err(unknown(word));
                }
            }
            return Ok(Some(Change { time: self.time, signal, value }));
        }
        Ok(None)
    }
}

impl<'t> Iterator for Reader<'t> {
    type Item = Result<Change<'t>, String>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.is_over {
            return None;
        }
        let next = self.change().transpose();
        self.is_over = !matches!(next, Some(Ok(_)));
        next
    }
}

/// Reads `[7:0]`.
fn range(text: &str) -> Option<(i64, i64)> {
    let (left, right) = text.strip_prefix('[')?.strip_suffix(']')?.split_once(':')?;
    Some((left.trim().parse().ok()?, right.trim().parse().ok()?))
}

fn unknown(word: &str) -> String {
    format!("`{}` is not a value or a time", shown(word))
}

/// The beginning of a word, for a message.
fn shown(word: &str) -> String {
    const LONGEST: usize = 40;
    match word.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}...", &word[..end]),
        None => word.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "$date\n today $end $version 1 $end $timescale 10 ps $end
$scope module top $end
$var wire 1 ! clk $end
$scope module dut $end
$var reg 4 \" count [3:0] $end
$var reg 4 \" copy[3:0] $end
$var real 1 # level $end
$var wire 1 $ bit [2] $end
$upscope $end $upscope $end
$enddefinitions $end
$comment b1 ! $end
#0
$dumpvars
0!
bx \"
r1.5e-3 #
$end
#25
1!
b1Z \"
#30
";

    #[test]
    fn a_file_has_names_and_changes() {
        let mut reader = Reader::new(FILE).unwrap();
        let paths: Vec<&str> = reader.names().iter().map(|named| &*named.path).collect();
        assert_eq!(
            paths,
            ["top.clk", "top.dut.count", "top.dut.copy", "top.dut.level", "top.dut.bit[2]"]
        );
        assert_eq!(reader.names()[2].signal, reader.names()[1].signal);
        assert_eq!(reader.names()[2].range, Some((3, 0)));
        assert_eq!(reader.tick().to_string(), "10 ps");
        let changes: Vec<Change<'_>> = reader.by_ref().map(Result::unwrap).collect();
        let found: Vec<(u64, usize, Option<String>)> =
            changes.iter().map(|c| (c.time, c.signal, c.value.padded(4))).collect();
        let bits = |text: &str| Some(text.to_owned());
        assert_eq!(
            found,
            [
                (0, 0, bits("0000")),
                (0, 1, bits("xxxx")),
                (0, 2, None),
                (25, 0, bits("0001")),
                (25, 1, bits("001z"))
            ]
        );
        assert_eq!(changes[2].value, Value::Real(1.5e-3));
        assert_eq!(reader.time(), 30);
    }

    #[test]
    fn mistakes_are_sentences() {
        let head = "$timescale 1 ns $end $var wire 2 ! a $end $enddefinitions $end ";
        for (text, why) in [
            ("", "no `$enddefinitions`"),
            ("$enddefinitions $end", "no `$timescale`"),
            ("$timescale 3 ns $end", "`3 ns` is not a time scale"),
            ("$scope module", "ends inside"),
            ("$upscope $end", "more `$upscope`"),
            ("$var wire 0 ! a $end", "width from 1"),
            ("$var wire 99999999999 ! a $end", "width from 1"),
            ("$var wire 4 ! a [2:0] $end", "does not fit"),
            ("$var wire 4 ! $end", "needs a kind"),
            ("$var wire 1 ! a $end $var wire 2 ! b $end", "another width"),
            ("hello", "`hello` stands before"),
            (&format!("{head} #5 #4"), "the time 4 is before 5"),
            (&format!("{head} #-1"), "`#-1`"),
            (&format!("{head} b111 !"), "`b111`"),
            (&format!("{head} b1"), "ends inside"),
            (&format!("{head} b !"), "`b`"),
            (&format!("{head} q!"), "`q!`"),
            (&format!("{head} 1?"), "the code `?`"),
            (&format!("{head} é!"), "`é!`"),
            (&format!("{head} rabc !"), "`rabc`"),
        ] {
            let result = Reader::new(text).and_then(|mut reader| {
                reader.by_ref().collect::<Result<Vec<Change<'_>>, String>>().map(drop)
            });
            let message = result.unwrap_err();
            assert!(message.contains(why), "{text}: {message}");
        }
    }

    /// Whatever is cut off or changed, there is an answer.
    #[test]
    fn broken_files_never_panic() {
        for end in 0..FILE.len() {
            if let Ok(reader) = Reader::new(&FILE[..end]) {
                assert!(reader.count() <= 6);
            }
        }
        for at in 0..FILE.len() {
            for sign in ["", "$", "#", "[", "b", "\u{e9}", " ", "$end "] {
                let text = format!("{}{sign}{}", &FILE[..at], &FILE[at + 1..]);
                if let Ok(reader) = Reader::new(&text) {
                    let _ = reader.count();
                }
            }
        }
    }
}
