//! Signals that are read together as one number.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use ohmic_base::BusSpec;

use crate::{Quantity, Table, TableInfo};

/// Most bits of a bus.
const WIDEST: usize = 4096;
/// Below this difference between the voltages of all bits nothing counts as switching.
const SMALLEST_SWING: f64 = 1e-3;

/// A bus in a table.
#[derive(Clone, Debug, PartialEq)]
pub struct Bus {
    /// Its name, with the path of its subcircuit.
    pub name: String,
    /// The numbers of the first and the last bit, if they have some.
    pub range: Option<(i64, i64)>,
    /// The columns of the bits, the highest one first.
    pub columns: Vec<usize>,
    /// The voltage between 0 and 1, for bits on analog nodes. Without one it is half way between
    /// the lowest and the highest voltage of all bits, see [`threshold_in`](Self::threshold_in).
    pub threshold: Option<f64>,
}

impl Bus {
    /// The buses of a circuit that a table has all bits of.
    #[must_use]
    pub fn known(specs: &[BusSpec], info: &TableInfo) -> Vec<Self> {
        if specs.is_empty() {
            return Vec::new();
        }
        let nodes = Nodes::of(info);
        let bus = |spec: &BusSpec| {
            let columns = spec.nodes.iter().map(|node| nodes.find(node)).collect::<Option<_>>()?;
            let (name, range) = (spec.name.clone(), Some(spec.range));
            Some(Self { name, range, columns, threshold: None })
        };
        specs.iter().filter_map(bus).collect()
    }

    /// Reads what a user writes: `d[7:0]` for the nodes `d[7]` to `d[0]`, which can also be called
    /// `d<7>`, `d_7` or `d7`, or a list `a,b,c` that begins with the highest bit. `name=` in front
    /// gives another name, and `@1.2` at the end the voltage between 0 and 1.
    pub fn parse(text: &str, info: &TableInfo) -> Result<Self, String> {
        let text = text.trim();
        let (rest, threshold) = match text.rsplit_once('@') {
            Some((rest, volts)) => {
                let volts = ohmic_base::parse_number(volts.trim());
                (rest, Some(volts.ok_or_else(|| format!("`{text}` has no voltage after `@`"))?))
            }
            None => (text, None),
        };
        let (name, nodes) = match rest.split_once('=') {
            Some((name, nodes)) if !name.trim().is_empty() => (Some(name.trim()), nodes.trim()),
            Some(_) => return Err(format!("`{text}` has no name before `=`")),
            None => (None, rest.trim()),
        };
        let known = Nodes::of(info);
        let mut columns = Vec::new();
        let mut range = None;
        let parts: Vec<&str> = nodes.split(',').map(str::trim).collect();
        for part in &parts {
            if let Some((base, left, right)) = split_range(part) {
                columns.extend(bits_of(&known, base, left, right)?);
                range = (parts.len() == 1).then_some((left, right));
            } else {
                let found = known.find(part);
                columns.push(found.ok_or_else(|| format!("there is no node `{part}`"))?);
            }
        }
        if columns.len() < 2 {
            return Err(format!("`{text}` is not a bus; write `d[7:0]` or `name=a,b,c`"));
        }
        if columns.len() > WIDEST {
            return Err(format!("a bus has at most {WIDEST} bits"));
        }
        let usual = match parts[..] {
            [part] => split_range(part).map_or(part, |(base, ..)| base).to_owned(),
            _ => parts.join(","),
        };
        Ok(Self { name: name.map_or(usual, str::to_owned), range, columns, threshold })
    }

    /// The name of the bit at a place, counted from the highest one.
    #[must_use]
    pub fn bit_name(&self, place: usize) -> String {
        let place = place as i64;
        let number = match self.range {
            Some((left, right)) if left >= right => left - place,
            Some((left, _)) => left + place,
            None => self.columns.len() as i64 - 1 - place,
        };
        format!("{}[{number}]", self.name)
    }

    /// The voltage that divides 0 and 1 in a table. Bits that differ by less than a tenth all have
    /// one level, and only 0 V beside them can tell which.
    #[must_use]
    pub fn threshold_in(&self, table: &Table) -> f64 {
        if let Some(threshold) = self.threshold {
            return threshold;
        }
        let is_analog = |column: &&usize| {
            table.info.variables.get(**column).is_some_and(|v| v.quantity != Quantity::Logic)
        };
        let columns: HashSet<&usize> = self.columns.iter().filter(is_analog).collect();
        let values = columns.into_iter().filter_map(|column| table.columns.get(*column)).flatten();
        let (low, high) = values
            .filter(|value| value.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                (low.min(*value), high.max(*value))
            });
        let is_switching = high - low >= low.abs().max(high.abs()) / 10.0;
        let (low, high) = if is_switching { (low, high) } else { (low.min(0.0), high.max(0.0)) };
        // Without a signal everything is 0.
        if high - low < SMALLEST_SWING { SMALLEST_SWING } else { f64::midpoint(low, high) }
    }
}

/// The columns of a table by the names of their nodes, and by their own.
struct Nodes(HashMap<String, usize>);

impl Nodes {
    fn of(info: &TableInfo) -> Self {
        let mut columns = HashMap::with_capacity(2 * info.variables.len());
        for (index, variable) in info.variables.iter().enumerate() {
            let name = variable.name.to_ascii_lowercase();
            if let Some(node) = name.strip_prefix("v(").and_then(|name| name.strip_suffix(')')) {
                columns.entry(node.to_owned()).or_insert(index);
            }
            columns.entry(name).or_insert(index);
        }
        Self(columns)
    }

    fn find(&self, node: &str) -> Option<usize> {
        self.0.get(&node.to_ascii_lowercase()).copied()
    }
}

/// Takes `d[7:0]` or `d<7:0>` apart.
fn split_range(text: &str) -> Option<(&str, i64, i64)> {
    let (text, open) = match text.strip_suffix(']') {
        Some(text) => (text, '['),
        None => (text.strip_suffix('>')?, '<'),
    };
    let (base, range) = text.rsplit_once(open)?;
    let (left, right) = range.split_once(':')?;
    Some((base, left.trim().parse().ok()?, right.trim().parse().ok()?))
}

/// The columns of numbered nodes, in whatever way the netlist writes the number.
fn bits_of(nodes: &Nodes, base: &str, left: i64, right: i64) -> Result<Vec<usize>, String> {
    let count = left.abs_diff(right);
    if count >= WIDEST as u64 {
        return Err(format!("a bus has at most {WIDEST} bits"));
    }
    let numbers = (0..=count as i64).map(|at| if left >= right { left - at } else { left + at });
    let numbers: Vec<i64> = numbers.collect();
    let styles: [fn(&str, i64) -> String; 4] = [
        |base, number| format!("{base}[{number}]"),
        |base, number| format!("{base}<{number}>"),
        |base, number| format!("{base}_{number}"),
        |base, number| format!("{base}{number}"),
    ];
    let find = |style: &fn(&str, i64) -> String| {
        numbers.iter().map(|number| nodes.find(&style(base, *number))).collect::<Option<Vec<_>>>()
    };
    styles.iter().find_map(find).ok_or_else(|| {
        format!("there are no nodes `{base}{left}` to `{base}{right}`, `{base}[{left}]` and so on")
    })
}

/// How the number of a bus is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Radix {
    /// `1010`
    Binary,
    /// `a`
    #[default]
    Hexadecimal,
    /// `10`
    Unsigned,
    /// `-6`, as two's complement.
    Signed,
}

impl Radix {
    /// All of them, in the order in which programs offer them.
    pub const ALL: [Self; 4] = [Self::Hexadecimal, Self::Unsigned, Self::Signed, Self::Binary];

    /// Its name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Hexadecimal => "hexadecimal",
            Self::Unsigned => "unsigned",
            Self::Signed => "signed",
        }
    }

    /// Writes states such as `b"10xz"`, the highest bit first. As in Verilog, a digit is `x` or
    /// `z` if all of its bits are, `X` if only some are unknown, and otherwise `Z` if some are
    /// open. A decimal number is one digit in this respect.
    #[must_use]
    pub fn write(self, states: &[u8]) -> String {
        match self {
            Self::Binary => states.iter().map(|state| char::from(*state)).collect(),
            Self::Hexadecimal => {
                let first = states.len() % 4;
                let digits = [&states[..first]].into_iter().chain(states[first..].chunks(4));
                digits.filter(|digit| !digit.is_empty()).map(hexadecimal).collect()
            }
            Self::Unsigned => unclear(states).map_or_else(|| decimal(states), String::from),
            Self::Signed => unclear(states).map_or_else(|| signed(states), String::from),
        }
    }
}

impl Radix {
    /// The number of states of up to 120 bits that are all 0 or 1.
    #[must_use]
    pub fn number(states: &[u8], is_signed: bool) -> Option<i128> {
        const MOST: usize = 120;
        if states.len() > MOST || unclear(states).is_some() {
            return None;
        }
        let number = states.iter().fold(0, |sum, state| 2 * sum + i128::from(*state == b'1'));
        let is_negative = is_signed && states.first() == Some(&b'1');
        Some(if is_negative { number - (1 << states.len()) } else { number })
    }
}

/// The letter for a digit with a bit that is neither 0 nor 1.
fn unclear(states: &[u8]) -> Option<char> {
    let count = |wanted: u8| states.iter().filter(|state| **state == wanted).count();
    let (unknown, open) = (count(b'x'), count(b'z'));
    match (unknown, open) {
        (0, 0) => None,
        (all, _) if all == states.len() => Some('x'),
        (_, all) if all == states.len() => Some('z'),
        (0, _) => Some('Z'),
        _ => Some('X'),
    }
}

fn hexadecimal(states: &[u8]) -> char {
    let number = |states: &[u8]| {
        states.iter().fold(0, |number, state| 2 * number + u32::from(*state == b'1'))
    };
    unclear(states).or_else(|| char::from_digit(number(states), 16)).unwrap_or('?')
}

/// A number of any size, in groups of nine digits.
fn decimal(states: &[u8]) -> String {
    const GROUP: u64 = 1_000_000_000;
    let mut groups = vec![0_u64];
    for state in states {
        let mut carry = u64::from(*state == b'1');
        for group in &mut groups {
            let value = 2 * *group + carry;
            (*group, carry) = (value % GROUP, value / GROUP);
        }
        if carry > 0 {
            groups.push(carry);
        }
    }
    let mut groups = groups.into_iter().rev();
    let first = groups.next().unwrap_or(0).to_string();
    groups.fold(first, |text, group| format!("{text}{group:09}"))
}

fn signed(states: &[u8]) -> String {
    if states.first() != Some(&b'1') {
        return decimal(states);
    }
    // The negative number is the inverse and one more.
    let mut size: Vec<u8> = states.iter().map(|s| if *s == b'1' { b'0' } else { b'1' }).collect();
    let ones: Range<usize> =
        size.iter().rposition(|state| *state == b'0').map_or(0, |zero| zero + 1)..size.len();
    if ones.start == 0 {
        // The lowest number of all: only its first bit is set.
        return format!("-{}", decimal(states));
    }
    size[ones.start - 1] = b'1';
    size[ones].fill(b'0');
    format!("-{}", decimal(&size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Openings, Variable};

    fn info(nodes: &[&str]) -> TableInfo {
        let node = |name: &&str| Variable {
            name: if *name == "time" { name.to_string() } else { format!("v({name})") },
            quantity: Quantity::Voltage,
        };
        let variables = nodes.iter().map(node).collect();
        TableInfo { analysis: "tran", title: String::new(), complex: false, variables }
    }

    #[test]
    fn a_range_finds_the_nodes_in_every_style() {
        let nodes =
            ["time", "x1.d1", "x1.d0", "q[0]", "q[1]", "q[2]", "a<1>", "a<0>", "b_4", "b_3", "clk"];
        let info = info(&nodes);
        let columns = |text: &str| Bus::parse(text, &info).unwrap().columns;
        assert_eq!(columns("x1.d[1:0]"), [1, 2]);
        assert_eq!(columns("Q[2:0]"), [5, 4, 3]);
        assert_eq!(columns("q<0:2>"), [3, 4, 5]);
        assert_eq!(columns("a[1:0]"), [6, 7]);
        assert_eq!(columns("b[4:3]"), [8, 9]);
        let bus = Bus::parse(" both = clk, v(q[0]), a[1:0] @ 1.2", &info).unwrap();
        assert_eq!((&*bus.name, &bus.columns[..]), ("both", &[10, 3, 6, 7][..]));
        assert_eq!((bus.range, bus.threshold), (None, Some(1.2)));
        assert_eq!([0, 3].map(|place| bus.bit_name(place)), ["both[3]", "both[0]"]);
        let bus = Bus::parse("q[0:2]", &info).unwrap();
        assert_eq!((&*bus.name, bus.range), ("q", Some((0, 2))));
        assert_eq!([0, 2].map(|place| bus.bit_name(place)), ["q[0]", "q[2]"]);
    }

    #[test]
    fn mistakes_in_a_bus_are_sentences() {
        let info = info(&["time", "d1", "d0"]);
        for (text, part) in [
            ("d[2:0]", "no nodes `d2` to `d0`"),
            ("d1", "is not a bus"),
            ("a=d1,none", "no node `none`"),
            ("=d1,d0", "no name before"),
            ("d1,d0@high", "no voltage"),
            ("d[9999999999:0]", "at most 4096 bits"),
            ("d[-9223372036854775808:9223372036854775807]", "at most 4096 bits"),
            ("", "no node ``"),
        ] {
            let message = Bus::parse(text, &info).unwrap_err();
            assert!(message.contains(part), "{text}: {message}");
        }
    }

    #[test]
    fn numbers_in_every_radix() {
        let all = |states: &[u8]| Radix::ALL.map(|radix| radix.write(states));
        assert_eq!(all(b"11111010"), ["fa", "250", "-6", "11111010"]);
        assert_eq!(all(b"101010"), ["2a", "42", "-22", "101010"]);
        assert_eq!(all(b"1000"), ["8", "8", "-8", "1000"]);
        assert_eq!(all(b"1111"), ["f", "15", "-1", "1111"]);
        assert_eq!(all(b"0000"), ["0", "0", "0", "0000"]);
        assert_eq!(all(b"xx1x0101"), ["X5", "X", "X", "xx1x0101"]);
        assert_eq!(all(b"zzzz1z01"), ["zZ", "Z", "Z", "zzzz1z01"]);
        assert_eq!(all(b"zzzzz"), ["zz", "z", "z", "zzzzz"]);
        assert_eq!(all(b"xxxxx"), ["xx", "x", "x", "xxxxx"]);
        let number = |states: &[u8]| [false, true].map(|signed| Radix::number(states, signed));
        assert_eq!(number(b"11111010"), [Some(250), Some(-6)]);
        assert_eq!(number(b"0101"), [Some(5); 2]);
        assert_eq!((number(b"0z01"), number(&[b'1'; 121])), ([None; 2], [None; 2]));
        let wide = [&b"1"[..], &[b'0'; 100]].concat();
        assert_eq!(Radix::Unsigned.write(&wide), "1267650600228229401496703205376");
        assert_eq!(Radix::Signed.write(&wide), "-1267650600228229401496703205376");
    }

    #[test]
    fn the_threshold_is_half_way() {
        let table = |high: f64| Table {
            info: info(&["time", "d1", "d0"]),
            columns: vec![vec![0.0, 1.0], vec![0.0, high], vec![high, high]],
            complete: true,
            openings: Openings::default(),
        };
        let mut bus = Bus::parse("d[1:0]", &table(5.0).info).unwrap();
        assert_eq!(bus.threshold_in(&table(5.0)), 2.5);
        assert!(bus.threshold_in(&table(1e-9)) > 1e-9);
        let levels = |low: f64, high: f64| {
            let mut table = table(high);
            table.columns[1] = vec![low, high];
            bus.threshold_in(&table)
        };
        // Emitter-coupled logic is never near 0 V.
        assert!((levels(-1.7, -0.9) + 1.3).abs() < 1e-12);
        // Noise on a level is no signal.
        assert_eq!((levels(4.99, 5.0), levels(-5.0, -5.0)), (2.5, -2.5));
        bus.threshold = Some(1.0);
        assert_eq!(bus.threshold_in(&table(5.0)), 1.0);
    }
}
