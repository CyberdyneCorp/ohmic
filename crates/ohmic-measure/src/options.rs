//! The `name=value` conditions of a `.meas` statement.

use crate::scope::{Failure, Place, Scope};
use crate::statement::Range;
use crate::token::Token;

/// Which way a signal passes its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Rise,
    Fall,
    Either,
}

/// Which of the matching events is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Count {
    /// Counting from 1.
    Number(u32),
    Last,
}

/// Picks one event out of many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Occurrence {
    pub(crate) edge: Edge,
    pub(crate) count: Count,
}

impl Occurrence {
    /// The first event of either direction.
    pub(crate) const FIRST: Self = Self { edge: Edge::Either, count: Count::Number(1) };
}

/// Conditions as written. Each may be given once; which of them make sense is
/// for the statement to decide.
pub(crate) struct Options<'a> {
    place: Place<'a>,
    /// Name, the word that was written, and value.
    numbers: Vec<(&'static str, Token<'a>, f64)>,
    occurrence: Option<(Token<'a>, Occurrence)>,
}

const NUMBERS: [&str; 5] = ["val", "td", "from", "to", "at"];

impl<'a> Options<'a> {
    pub(crate) fn parse(
        mut tokens: &[Token<'a>],
        place: Place<'a>,
        scope: &Scope,
    ) -> Result<Self, Failure> {
        let mut options = Self { place, numbers: Vec::new(), occurrence: None };
        while let Some((&name, after)) = tokens.split_first() {
            if name.is("last") {
                options.set_occurrence(name, Edge::Either, Count::Last)?;
                tokens = after;
                continue;
            }
            let [equal, value, after @ ..] = after else {
                return Err(place.malformed_at(name, format!("unexpected `{}`", name.text)));
            };
            if equal.text != "=" || value.text == "=" {
                return Err(place.malformed_at(name, format!("unexpected `{}`", name.text)));
            }
            options.set(name, *value, scope)?;
            tokens = after;
        }
        Ok(options)
    }

    fn set(&mut self, name: Token<'a>, value: Token<'a>, scope: &Scope) -> Result<(), Failure> {
        for (word, edge) in [("rise", Edge::Rise), ("fall", Edge::Fall), ("cross", Edge::Either)] {
            if name.is(word) {
                let count = self.count(value, scope)?;
                return self.set_occurrence(name, edge, count);
            }
        }
        let Some(&known) = NUMBERS.iter().find(|known| name.is(known)) else {
            let message = format!("`{}` is not a known condition", name.text);
            return Err(self.place.malformed_at(name, message));
        };
        if self.find(known).is_some() {
            return Err(self.place.malformed_at(name, format!("`{known}` is given twice")));
        }
        let value = scope.value(value, self.place)?;
        self.numbers.push((known, name, value));
        Ok(())
    }

    fn count(&self, value: Token<'a>, scope: &Scope) -> Result<Count, Failure> {
        if value.is("last") {
            return Ok(Count::Last);
        }
        let number = scope.value(value, self.place)?;
        if number.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(&number) {
            return Ok(Count::Number(number as u32));
        }
        let message = format!("`{}` is not `last` or a whole number from 1", value.text);
        Err(self.place.malformed_at(value, message))
    }

    fn set_occurrence(&mut self, name: Token<'a>, edge: Edge, count: Count) -> Result<(), Failure> {
        if self.occurrence.is_some() {
            let message = "only one of `rise`, `fall`, `cross` and `last` can be given";
            return Err(self.place.malformed_at(name, message));
        }
        self.occurrence = Some((name, Occurrence { edge, count }));
        Ok(())
    }

    fn find(&self, name: &str) -> Option<(Token<'a>, f64)> {
        let entry = self.numbers.iter().find(|(known, ..)| *known == name);
        entry.map(|&(_, token, value)| (token, value))
    }

    pub(crate) fn level(&self) -> Option<f64> {
        self.find("val").map(|(_, value)| value)
    }

    pub(crate) fn occurrence(&self) -> Option<Occurrence> {
        self.occurrence.map(|(_, occurrence)| occurrence)
    }

    pub(crate) fn range(&self) -> Range {
        let value = |name| self.find(name).map(|(_, value)| value);
        Range { delay: value("td"), from: value("from"), to: value("to") }
    }

    /// The value of `at` when it is the only condition.
    pub(crate) fn only_at(&self) -> Result<f64, Failure> {
        let other = self.numbers.iter().find(|(name, ..)| *name != "at").map(|entry| entry.1);
        if let Some(name) = other.or(self.occurrence.map(|(name, _)| name)) {
            let message = format!("`{}` has no meaning together with `at`", name.text);
            return Err(self.place.malformed_at(name, message));
        }
        let missing = || self.place.malformed("`at` is missing");
        self.find("at").map(|(_, value)| value).ok_or_else(missing)
    }

    pub(crate) fn reject_at(&self, message: &str) -> Result<(), Failure> {
        self.reject(self.find("at").map(|(name, _)| name), message)
    }

    pub(crate) fn reject_level(&self, message: &str) -> Result<(), Failure> {
        self.reject(self.find("val").map(|(name, _)| name), message)
    }

    pub(crate) fn reject_occurrence(&self, message: &str) -> Result<(), Failure> {
        self.reject(self.occurrence.map(|(name, _)| name), message)
    }

    fn reject(&self, name: Option<Token<'a>>, message: &str) -> Result<(), Failure> {
        name.map_or(Ok(()), |name| Err(self.place.malformed_at(name, message)))
    }
}
