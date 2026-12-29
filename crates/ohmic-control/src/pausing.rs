//! Where the analyses of a script pause: `stop` and `step`.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

use ohmic_base::{SimResult, parse_number};
use ohmic_results::{ResultSink, TableInfo};

use crate::number::general;
use crate::plot::stored_name;

/// Two values closer than this, as a share of the larger one, are equal.
const EQUAL: f64 = 1e-9;

/// One side of a condition.
#[derive(Clone, Debug, PartialEq)]
enum Side {
    Number(f64),
    /// A result of the analysis, such as `time` or `v(out)`.
    Name(String),
}

impl Side {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() || text.contains(char::is_whitespace) {
            return None;
        }
        Some(parse_number(text).map_or_else(|| Self::Name(text.to_owned()), Self::Number))
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(value) => f.write_str(&general(*value, 6)),
            Self::Name(name) => f.write_str(name),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Relation {
    Equal,
    Different,
    Above,
    Below,
    AtLeast,
    AtMost,
}

/// The signs of the relations, the longer ones first, with their other names.
const RELATIONS: [(&str, &str, Relation); 6] = [
    ("<>", "ne", Relation::Different),
    (">=", "ge", Relation::AtLeast),
    ("<=", "le", Relation::AtMost),
    ("=", "eq", Relation::Equal),
    (">", "gt", Relation::Above),
    ("<", "lt", Relation::Below),
];

impl Relation {
    fn holds(self, a: f64, b: f64) -> bool {
        let is_equal = (a - b).abs() <= EQUAL * a.abs().max(b.abs());
        match self {
            Self::Equal => is_equal,
            Self::Different => !is_equal,
            Self::Above => a > b,
            Self::Below => a < b,
            Self::AtLeast => a >= b,
            Self::AtMost => a <= b,
        }
    }
}

/// A part of `stop`. All parts of one have to be true at once.
#[derive(Clone, Debug, PartialEq)]
enum Condition {
    /// The number of the point.
    After(usize),
    When(Side, Relation, Side),
}

impl fmt::Display for Condition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::After(count) => write!(f, "after {count}"),
            Self::When(a, relation, b) => {
                let sign = RELATIONS.iter().find(|known| known.2 == *relation);
                write!(f, "when {a} {} {b}", sign.map_or("", |known| known.0))
            }
        }
    }
}

/// What one `stop` asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop(Vec<Condition>);

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stop")?;
        self.0.iter().try_for_each(|condition| write!(f, " {condition}"))
    }
}

impl Stop {
    /// Reads `after 4 when v(1) > 4 when time < 1u`.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let usage = || "expected `stop when value > value` or `stop after count`".to_owned();
        let mut conditions = Vec::new();
        let mut parts: Vec<(bool, Vec<&str>)> = Vec::new();
        for word in text.split_whitespace() {
            match (word, parts.last_mut()) {
                ("when" | "after", _) => parts.push((word == "when", Vec::new())),
                (_, Some((_, words))) => words.push(word),
                (_, None) => return Err(usage()),
            }
        }
        for (is_when, words) in parts {
            conditions.push(if is_when {
                relation(&words).ok_or_else(usage)?
            } else {
                let [count] = words[..] else { return Err(usage()) };
                let count = count.parse().ok().filter(|count| *count > 0);
                Condition::After(count.ok_or_else(usage)?)
            });
        }
        if conditions.is_empty() { Err(usage()) } else { Ok(Self(conditions)) }
    }

    /// The time at which it asks for a point.
    fn time(&self) -> Option<f64> {
        self.0.iter().find_map(|condition| match condition {
            Condition::When(Side::Name(name), Relation::Equal, Side::Number(time))
            | Condition::When(Side::Number(time), Relation::Equal, Side::Name(name))
                if name == "time" =>
            {
                Some(*time)
            }
            _ => None,
        })
    }

    /// The results that it compares.
    fn names(&self) -> impl Iterator<Item = &str> {
        let sides = self.0.iter().flat_map(|condition| match condition {
            Condition::After(_) => [None, None],
            Condition::When(a, _, b) => [Some(a), Some(b)],
        });
        sides.flatten().filter_map(|side| match side {
            Side::Name(name) => Some(name.as_str()),
            Side::Number(_) => None,
        })
    }

    /// Whether it asks to stop at the point with this number.
    fn is_met(&self, point: usize, value: impl Fn(&str) -> Option<f64>) -> bool {
        let side = |side: &Side| match side {
            Side::Number(number) => Some(*number),
            Side::Name(name) => value(name),
        };
        self.0.iter().all(|condition| match condition {
            Condition::After(count) => point == *count,
            Condition::When(a, relation, b) => {
                side(a).zip(side(b)).is_some_and(|(a, b)| relation.holds(a, b))
            }
        })
    }
}

/// Reads `v(1) > 4` or `v(1) gt 4`.
fn relation(words: &[&str]) -> Option<Condition> {
    let text = words.join(" ");
    for (sign, name, relation) in RELATIONS {
        let sides = match words {
            [a, word, b] if *word == name => Some(((*a).to_owned(), (*b).to_owned())),
            _ => text.split_once(sign).map(|(a, b)| (a.to_owned(), b.to_owned())),
        };
        if let Some((a, b)) = sides {
            return Some(Condition::When(Side::parse(&a)?, relation, Side::parse(&b)?));
        }
    }
    None
}

/// Where the next analysis pauses.
#[derive(Clone, Debug, Default)]
pub struct Pausing {
    /// The conditions of `stop`. One that is met is enough.
    pub stops: Vec<Stop>,
    /// How many points `step` asks for.
    pub steps: Option<usize>,
}

impl Pausing {
    pub(crate) fn times(&self) -> Vec<f64> {
        self.stops.iter().filter_map(Stop::time).collect()
    }
}

/// Passes results on, and notes when an analysis has to pause.
pub(crate) struct Watch<'a> {
    sink: &'a mut dyn ResultSink,
    pausing: &'a Pausing,
    is_due: &'a AtomicBool,
    /// Points of the whole analysis, and those since it began or went on.
    points: &'a mut usize,
    new_points: usize,
    names: Vec<String>,
    /// Names in conditions that are no results.
    pub(crate) unknown: Vec<String>,
}

impl<'a> Watch<'a> {
    pub(crate) fn new(
        sink: &'a mut dyn ResultSink,
        pausing: &'a Pausing,
        is_due: &'a AtomicBool,
        points: &'a mut usize,
    ) -> Self {
        let (names, unknown) = (Vec::new(), Vec::new());
        Self { sink, pausing, is_due, points, new_points: 0, names, unknown }
    }
}

impl ResultSink for Watch<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.names = info.variables.iter().map(|variable| stored_name(&variable.name)).collect();
        for name in self.pausing.stops.iter().flat_map(Stop::names) {
            if !self.unknown.iter().any(|known| known == name)
                && !self.names.contains(&stored_name(name))
            {
                self.unknown.push(name.to_owned());
            }
        }
        self.sink.begin(info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        // A snapshot can hold any number of points.
        *self.points = self.points.saturating_add(1);
        self.new_points += 1;
        let value = |name: &str| {
            let name = stored_name(name);
            row.get(self.names.iter().position(|known| *known == name)?).copied()
        };
        let is_met = self.pausing.stops.iter().any(|stop| stop.is_met(*self.points, value))
            || self.pausing.steps.is_some_and(|steps| self.new_points >= steps);
        if is_met {
            self.is_due.store(true, Ordering::Relaxed);
        }
        self.sink.row(row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.sink.terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        self.sink.opening(at, column, is_open)
    }

    fn end(&mut self) -> SimResult<()> {
        self.sink.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_have_several_conditions() {
        let stop = Stop::parse("after 4 when v(1)>4 when 2u ge time").unwrap();
        assert_eq!(stop.to_string(), "stop after 4 when v(1) > 4 when 2e-06 >= time");
        let value = |name: &str| Some(if name == "time" { 2e-6 } else { 5.0 });
        assert!(stop.is_met(4, value));
        assert!(!stop.is_met(5, value));
        assert_eq!(Stop::parse("when time = 1u").unwrap().time(), Some(1e-6));
        assert_eq!(stop.time(), None);
        for wrong in ["", "4", "after", "after 0", "when", "when time", "when a b > 1", "when > 1"]
        {
            assert!(Stop::parse(wrong).is_err(), "{wrong}");
        }
    }
}
