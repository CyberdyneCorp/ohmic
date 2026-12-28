//! One card of a description: its name and its parameters.

use crate::names::{self, CARDS, Kind, Shape, Unclear};

/// The value of a parameter.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Flag(bool),
    Number(f64),
    Word(String),
    List(Vec<f64>),
}

/// A card. Asking for a parameter marks it as used, and [`Card::finish`] reports the rest.
#[derive(Debug)]
pub(crate) struct Card {
    kind: &'static Kind,
    params: Vec<(&'static str, Value)>,
    used: Vec<&'static str>,
}

/// A decimal number with the rounding of ngspice 47, which multiplies all digits by a power
/// of ten. Together with the sums of a mesh this decides whether a node counts that lies on the
/// edge of a region, and so where a junction is.
pub(crate) fn rounded_as_ngspice(value: f64) -> f64 {
    let text = format!("{value:e}");
    let parts = text.split_once('e').and_then(|(digits, exponent)| {
        let decimals = digits.split_once('.').map_or(0, |(_, decimals)| decimals.len());
        let digits = digits.replace('.', "").parse::<f64>().ok()?;
        Some((digits, exponent.parse::<i32>().ok()? - i32::try_from(decimals).ok()?))
    });
    match parts {
        Some((digits, exponent)) if exponent < 0 => digits * 10_f64.powi(exponent),
        _ => value,
    }
}

/// The words of a card, without parentheses, commas and equal signs. Text in quotes is one.
fn words(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for (index, part) in text.split('"').enumerate() {
        if index % 2 == 1 {
            found.push(part);
        } else {
            let is_space = |c: char| c.is_whitespace() || "(),=".contains(c);
            found.extend(part.split(is_space).filter(|word| !word.is_empty()));
        }
    }
    found
}

/// What to say about a word that names nothing.
fn unclear(what: &str, word: &str, reason: &Unclear) -> String {
    match reason {
        Unclear::Unknown => format!("there is no {what} `{word}`"),
        Unclear::Ambiguous(names) => {
            format!("the {what} `{word}` could be `{}`", names.join("` or `"))
        }
    }
}

impl Card {
    /// Reads a card. Its numbers must be plain ones, without units.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let words = words(text);
        let Some((&name, mut rest)) = words.split_first() else {
            return Err("the name of a card is missing".to_owned());
        };
        let kind = &CARDS[names::card(name).map_err(|reason| unclear("card", name, &reason))?];
        let mut params = Vec::new();
        if kind.names == ["title"] {
            rest = &[];
        }
        while let Some((&word, after)) = rest.split_first() {
            rest = after;
            let (is_on, plain) = word.strip_prefix('^').map_or((true, word), |rest| (false, rest));
            let what = format!("parameter of `{}`", kind.names[0]);
            let (name, shape) =
                kind.param(plain).map_err(|reason| unclear(&what, plain, &reason))?;
            if !is_on && shape != Shape::Flag {
                return Err(format!("`^` turns off a flag, and `{name}` is none"));
            }
            let value = if shape == Shape::Flag {
                Value::Flag(is_on)
            } else {
                read_value(name, shape, &mut rest)?
            };
            // The last one counts.
            params.retain(|(known, _)| *known != name);
            params.push((name, value));
        }
        Ok(Self { kind, params, used: Vec::new() })
    }

    /// The usual name of the card.
    pub(crate) fn name(&self) -> &'static str {
        self.kind.names[0]
    }

    fn get(&mut self, name: &'static str) -> Option<&Value> {
        debug_assert!(self.kind.params.iter().any(|(_, usual, _)| *usual == name), "{name}");
        self.used.push(name);
        self.params.iter().find(|(known, _)| *known == name).map(|(_, value)| value)
    }

    /// The value of a flag, if it is written.
    pub(crate) fn flag(&mut self, name: &'static str) -> Option<bool> {
        match self.get(name) {
            Some(Value::Flag(value)) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn number(&mut self, name: &'static str) -> Option<f64> {
        match self.get(name) {
            Some(Value::Number(value)) => Some(*value),
            _ => None,
        }
    }

    /// A place on the mesh in um.
    pub(crate) fn place(&mut self, name: &'static str) -> Option<f64> {
        self.number(name).map(rounded_as_ngspice)
    }

    /// A number that must be above zero.
    pub(crate) fn positive(&mut self, name: &'static str) -> Result<Option<f64>, String> {
        match self.number(name) {
            Some(value) if value <= 0.0 => {
                Err(format!("`{name}` = {value} must be greater than zero"))
            }
            other => Ok(other),
        }
    }

    /// A number that must be whole, such as that of a material.
    pub(crate) fn count(&mut self, name: &'static str) -> Result<Option<u32>, String> {
        let Some(value) = self.number(name) else { return Ok(None) };
        if value.fract() == 0.0 && (0.0..=1e6).contains(&value) {
            return Ok(Some(value as u32));
        }
        Err(format!("`{name}` = {value} must be a whole number of up to 1000000"))
    }

    pub(crate) fn word(&mut self, name: &'static str) -> Option<String> {
        match self.get(name) {
            Some(Value::Word(value)) => Some(value.clone()),
            _ => None,
        }
    }

    pub(crate) fn list(&mut self, name: &'static str) -> Option<Vec<f64>> {
        match self.get(name) {
            Some(Value::List(value)) => Some(value.clone()),
            _ => None,
        }
    }

    /// The parameters that are written but have no effect.
    pub(crate) fn without_effect(&mut self, names: &[&'static str]) -> Vec<&'static str> {
        names.iter().copied().filter(|name| self.get(name).is_some()).collect()
    }

    /// Reports the first parameter that nobody asked for.
    pub(crate) fn finish(self) -> Result<(), String> {
        let is_asked = |value: &Value| !matches!(value, Value::Flag(false));
        let left =
            self.params.iter().find(|(name, value)| is_asked(value) && !self.used.contains(name));
        match left {
            Some((name, _)) => {
                Err(format!("`{name}` of the card `{}` is not supported yet", self.name()))
            }
            None => Ok(()),
        }
    }
}

fn read_value(name: &str, shape: Shape, rest: &mut &[&str]) -> Result<Value, String> {
    let missing = || format!("`{name}` needs a value");
    let number = |word: &str| word.parse::<f64>().ok().filter(|value| value.is_finite());
    let (&first, mut after) = rest.split_first().ok_or_else(missing)?;
    let value = match shape {
        Shape::Word | Shape::Flag => Value::Word(first.to_owned()),
        Shape::Number | Shape::List => {
            let first =
                number(first).ok_or_else(|| format!("`{name}` needs a number, not `{first}`"))?;
            if shape == Shape::Number {
                Value::Number(first)
            } else {
                let mut list = vec![first];
                while let Some((word, further)) = after.split_first()
                    && let Some(next) = number(word)
                {
                    list.push(next);
                    after = further;
                }
                Value::List(list)
            }
        }
    };
    *rest = after;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_has_flags_numbers_words_and_lists() {
        let mut card =
            Card::parse("doping domains = 1, 2 gauss p.type (conc=1e20) x.l 0 infile \"A b\"")
                .unwrap();
        assert_eq!(card.name(), "doping");
        assert_eq!(card.list("domains"), Some(vec![1.0, 2.0]));
        assert_eq!(card.flag("gaussian"), Some(true));
        assert_eq!(card.flag("p.type"), Some(true));
        assert_eq!(card.number("concentration"), Some(1e20));
        assert_eq!(card.number("x.low"), Some(0.0));
        assert_eq!(card.word("infile").as_deref(), Some("A b"));
        assert_eq!(card.finish(), Ok(()));
    }

    #[test]
    fn a_caret_turns_a_flag_off() {
        let mut card = Card::parse("models srh auger ^srh").unwrap();
        assert_eq!((card.flag("srh"), card.flag("auger")), (Some(false), Some(true)));
        assert!(Card::parse("x.mesh ^loc=1").unwrap_err().contains("`location` is none"));
    }

    #[test]
    fn mistakes_are_named() {
        let error = |text: &str| Card::parse(text).unwrap_err();
        assert!(error("contcat num=1").contains("no card `contcat`"));
        assert!(error("m").contains("could be"));
        assert!(error("x.mesh lok=1").contains("no parameter of `x.mesh` `lok`"));
        assert!(error("x.mesh loc=").contains("`location` needs a value"));
        assert!(error("x.mesh loc=here").contains("not `here`"));
        let mut card = Card::parse("method itlim=10 onec").unwrap();
        card.number("itlim");
        assert!(card.finish().unwrap_err().contains("`onecarrier` of the card `method`"));
    }

    #[test]
    fn places_have_the_rounding_errors_of_ngspice() {
        assert_eq!(rounded_as_ngspice(0.7), 0.700_000_000_000_000_1);
        assert_eq!(rounded_as_ngspice(-0.3), -0.300_000_000_000_000_04);
        for value in [0.0, 1.0, 1.5, 30.0, 1e18] {
            assert_eq!(rounded_as_ngspice(value), value);
        }
    }
}
