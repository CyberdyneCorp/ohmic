//! A table of states played at fixed times, as in a vector file or a value change dump.

use std::collections::HashMap;

use ohmic_base::vcd::{Named, Reader, Value};

use super::{Context, Memory, Post, When};
use crate::logic::{Level, State, Strength};

/// Most states in the rows of a dump, which a short file with many outputs could reach.
const MOST_STATES: usize = 1 << 25;

/// States of all outputs from a certain time on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) time: f64,
    pub(crate) states: Vec<State>,
}

/// Rows in the order of time.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pattern {
    rows: Vec<Row>,
}

impl Pattern {
    /// Reads rows of the form `time state state ...` for `outputs` outputs.
    /// Lines that start with `*` are comments.
    pub(crate) fn parse(text: &str, outputs: usize) -> Result<Self, String> {
        let mut rows: Vec<Row> = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let mut words = line.split_whitespace();
            let Some(first) = words.next().filter(|word| !word.starts_with('*')) else { continue };
            let fail = |message: String| Err(format!("line {}: {message}", number + 1));
            let Some(time) = ohmic_base::parse_number(first).filter(|time| *time >= 0.0) else {
                return fail(format!("`{first}` is not a time"));
            };
            if let Some(last) = rows.last().filter(|last| time <= last.time) {
                return fail(format!("the time {first} is not later than {}", last.time));
            }
            let mut states = Vec::with_capacity(outputs);
            for word in words {
                match State::parse(word) {
                    Some(state) => states.push(state),
                    None => return fail(format!("`{word}` is not a state such as `0s` or `Uz`")),
                }
            }
            if states.len() != outputs {
                let found = states.len();
                return fail(format!("{found} states are given for {outputs} outputs"));
            }
            rows.push(Row { time, states });
        }
        if rows.is_empty() {
            return Err("there is no line with a time and states".to_owned());
        }
        Ok(Self { rows })
    }

    /// Reads a value change dump. `signals` names those to play, one after the other: `tb.clk` or
    /// `tb.d`, whose highest bit comes first, `tb.d[2]` or `tb.d[3:0]`.
    pub(crate) fn from_dump(text: &str, signals: &str, outputs: usize) -> Result<Self, String> {
        let mut reader = Reader::new(text)?;
        let mut wires = Vec::new();
        for name in signals.split([' ', '\t', ',']).filter(|name| !name.is_empty()) {
            wires.extend(bits_of(reader.names(), name)?);
        }
        if wires.len() != outputs {
            return Err(format!("`signals` has {} bits for {outputs} outputs", wires.len()));
        }
        let mut places: HashMap<usize, Vec<(usize, Wire)>> = HashMap::new();
        for (output, wire) in wires.into_iter().enumerate() {
            places.entry(wire.signal).or_default().push((output, wire));
        }
        let tick = reader.tick().seconds();
        let mut present = vec![State::UNKNOWN; outputs];
        let mut rows: Vec<Row> = Vec::new();
        for change in reader.by_ref() {
            let change = change?;
            let Some(places) = places.get(&change.signal) else { continue };
            for (output, wire) in places {
                let Value::Bits(bits) = change.value else {
                    return Err("`signals` names a real number, which has no bits".to_owned());
                };
                present[*output] = wire.state(bits);
            }
            let time = change.time as f64 * tick;
            let count = rows.len();
            match rows.last_mut() {
                Some(last) if last.time == time => last.states.clone_from(&present),
                Some(last) if last.states == present => {}
                _ if count * outputs >= MOST_STATES => {
                    return Err(format!("the signals change more than {count} times"));
                }
                _ => rows.push(Row { time, states: present.clone() }),
            }
        }
        if rows.is_empty() {
            return Err("the signals never have a value".to_owned());
        }
        Ok(Self { rows })
    }

    pub(super) fn run(&self, context: &Context<'_>, memory: &mut Memory, posts: &mut Vec<Post>) {
        let outputs = self.rows[0].states.len();
        if context.time.is_none() {
            let first = self.rows.first().filter(|row| row.time == 0.0);
            for output in 0..outputs {
                let state = first.map_or(State::UNKNOWN, |row| row.states[output]);
                posts.push(Post { output, state, when: When::At(0.0) });
            }
            // The run at time zero schedules the first change.
            (memory.row, memory.wake) = (usize::from(first.is_some()), Some(0.0));
            return;
        }
        // One row ahead, so that the outputs change exactly at its time.
        memory.wake = None;
        if let Some(row) = self.rows.get(memory.row) {
            for (output, &state) in row.states.iter().enumerate() {
                posts.push(Post { output, state, when: When::At(row.time) });
            }
            (memory.row, memory.wake) = (memory.row + 1, Some(row.time));
        }
    }
}

/// One bit of a signal in a dump.
#[derive(Clone, Copy, Debug)]
struct Wire {
    signal: usize,
    /// Its place, counted from the lowest bit.
    place: usize,
}

impl Wire {
    /// Its state in a value whose highest bits can be left out.
    fn state(self, bits: &str) -> State {
        let bits = bits.as_bytes();
        let bit = match bits.len().checked_sub(self.place + 1) {
            Some(at) => bits[at],
            None if bits.first() == Some(&b'1') => b'0',
            None => bits.first().copied().unwrap_or(b'x'),
        };
        let strong = |level| State { level, strength: Strength::Strong };
        match bit.to_ascii_lowercase() {
            b'0' => strong(Level::Zero),
            b'1' => strong(Level::One),
            b'z' => State { level: Level::Unknown, strength: Strength::HighImpedance },
            _ => strong(Level::Unknown),
        }
    }
}

/// The bits that a name means, in the order in which it gives them.
fn bits_of(names: &[Named], name: &str) -> Result<Vec<Wire>, String> {
    if let Some(named) = find(names, name) {
        let places = (0..named.width as usize).rev();
        return Ok(places.map(|place| Wire { signal: named.signal, place }).collect());
    }
    let missing = || format!("the file has no signal `{name}`");
    let (base, numbers) =
        name.strip_suffix(']').and_then(|name| name.rsplit_once('[')).ok_or_else(missing)?;
    let named = find(names, base).ok_or_else(missing)?;
    let (from, to) = numbers.split_once(':').unwrap_or((numbers, numbers));
    let (first, last) = named.range.unwrap_or((i64::from(named.width) - 1, 0));
    let place = |number: &str| {
        let number: i64 = number.trim().parse().ok()?;
        let is_inside = (first.min(last)..=first.max(last)).contains(&number);
        is_inside.then(|| number.abs_diff(last) as usize)
    };
    let outside = || format!("`{base}` has the bits [{first}:{last}], not `[{numbers}]`");
    let (from, to) = place(from).zip(place(to)).ok_or_else(outside)?;
    let count = from.abs_diff(to);
    let places = (0..=count).map(|step| if from >= to { from - step } else { from + step });
    Ok(places.map(|place| Wire { signal: named.signal, place }).collect())
}

/// Netlists do not tell large from small letters, so the exact name only comes first.
fn find<'n>(names: &'n [Named], name: &str) -> Option<&'n Named> {
    let exact = names.iter().find(|named| named.path == name);
    exact.or_else(|| names.iter().find(|named| named.path.eq_ignore_ascii_case(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = "$timescale 10 ps $end $scope module tb $end $var wire 1 ! clk $end
$var reg 4 \" Data [3:0] $end $var reg 2 % up [0:1] $end $var real 64 # level $end
$upscope $end $enddefinitions $end
#0 $dumpvars 0! bx \" b01 % r0.5 # $end #5 1! 0! #100 1! b1z \" #150 r2 # #200 0! b10 % #300 0!";

    fn played(signals: &str, outputs: usize) -> Result<Vec<(f64, String)>, String> {
        let pattern = Pattern::from_dump(DUMP, signals, outputs)?;
        let text = |states: &[State]| states.iter().map(State::to_string).collect::<Vec<_>>();
        Ok(pattern.rows.iter().map(|row| (row.time * 1e9, text(&row.states).join(" "))).collect())
    }

    #[test]
    fn dumps_are_played() {
        let rows = |rows: &[(f64, &str)]| Ok(rows.iter().map(|(t, s)| (*t, (*s).into())).collect());
        let near = |found: Result<Vec<(f64, String)>, String>| {
            found.map(|rows| {
                rows.into_iter().map(|(t, s)| ((t * 1e6).round() / 1e6, s)).collect::<Vec<_>>()
            })
        };
        // Of two values at one time the last one counts.
        let expected =
            [(0.0, "0s Us Us"), (0.05, "0s Us Us"), (1.0, "1s 0s Uz"), (2.0, "0s 0s Uz")];
        assert_eq!(near(played("tb.clk, tb.data[3] TB.DATA[0]", 3)), rows(&expected));
        assert_eq!(near(played("tb.Data", 4)), rows(&[(0.0, "Us Us Us Us"), (1.0, "0s 0s 1s Uz")]));
        // The first number of `up` is its highest bit.
        assert_eq!(near(played("tb.up", 2)), rows(&[(0.0, "0s 1s"), (2.0, "1s 0s")]));
        assert_eq!(near(played("tb.up[1:0]", 2)), rows(&[(0.0, "1s 0s"), (2.0, "0s 1s")]));
        for (signals, outputs, message) in [
            ("tb.clk", 2, "`signals` has 1 bits for 2 outputs"),
            ("tb.none", 1, "the file has no signal `tb.none`"),
            ("clk[0]", 1, "the file has no signal `clk[0]`"),
            ("tb.data[4]", 1, "`tb.data` has the bits [3:0], not `[4]`"),
            ("tb.data[1:x]", 1, "`tb.data` has the bits [3:0], not `[1:x]`"),
            ("tb.level", 64, "`signals` names a real number, which has no bits"),
        ] {
            assert_eq!(played(signals, outputs).unwrap_err(), message);
        }
        let head = "$timescale 1 ns $end $var wire 65536 ! a $end $enddefinitions $end";
        let changes = (0..600).map(|time| format!(" #{time} b{} !", time % 2));
        let wide =
            Pattern::from_dump(&(head.to_owned() + &changes.collect::<String>()), "a", 65536);
        assert_eq!(wide.unwrap_err(), "the signals change more than 512 times");
        let broken = Pattern::from_dump(&DUMP[..DUMP.len() - 1], "tb.clk", 1);
        assert_eq!(broken.unwrap_err(), "no signal has the code ``");
    }

    #[test]
    fn tables_are_checked() {
        let pattern = Pattern::parse("* clock data\n0 0s 1s\n\n 2n 1s Uz\n", 2).unwrap();
        assert_eq!(pattern.rows.len(), 2);
        assert_eq!(pattern.rows[1].time, 2e-9);
        assert_eq!(pattern.rows[1].states[1].to_string(), "Uz");
        for (text, message) in [
            ("", "there is no line with a time and states"),
            ("0 0s", "line 1: 1 states are given for 2 outputs"),
            ("0 0s 1s\n0 1s 1s", "line 2: the time 0 is not later than 0"),
            ("-1 0s 1s", "line 1: `-1` is not a time"),
            ("0 0s 1", "line 1: `1` is not a state such as `0s` or `Uz`"),
        ] {
            assert_eq!(Pattern::parse(text, 2).unwrap_err(), message);
        }
    }
}
