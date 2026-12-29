//! The grammar of `.meas` statements.
//!
//! ```text
//! <analysis> <name> trig <point> targ <point>
//! <analysis> <name> when <signal>=<level> [conditions]
//! <analysis> <name> find|deriv <signal> at=<x>
//! <analysis> <name> find|deriv <signal> when <signal>=<level> [conditions]
//! <analysis> <name> avg|rms|integ|min|max|pp|min_at|max_at <signal> [td= from= to=]
//! <analysis> <name> param=<expression>
//! point:      at=<x> | <signal> val=<level> rise|fall|cross=<n|last> [conditions]
//! conditions: td= from= to= rise|fall|cross=<n|last> | last
//! ```

use ohmic_base::Diagnostic;

use crate::code;
use crate::options::{Count, Occurrence, Options};
use crate::scope::{Failure, Place, Scope};
use crate::token::Token;

/// What a statement measures.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kind {
    /// The value of an expression.
    Parameter(f64),
    /// The distance from one point to another.
    Delay { trigger: Point, target: Point },
    /// Where an event happens.
    When(Event),
    /// The value of a signal in results that are a single point.
    Value(String),
    /// The value of a signal at a point.
    Find { signal: String, at: Point },
    /// The slope of a signal at a point.
    Derivative { signal: String, at: Point },
    /// A property of a signal over a window.
    Window { function: Function, signal: String, range: Range },
}

impl Kind {
    /// Whether the values up to `end` decide the result, if there is one.
    pub(crate) fn is_settled(&self, end: f64) -> bool {
        match self {
            Self::Parameter(_) => true,
            Self::Value(_) => false,
            Self::When(event) => event.is_settled(),
            Self::Delay { trigger, target } => trigger.is_settled(end) && target.is_settled(end),
            Self::Find { at, .. } | Self::Derivative { at, .. } => at.is_settled(end),
            Self::Window { range, .. } => range.to.is_some_and(|to| to < end),
        }
    }
}

/// A place on the scale.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Point {
    At(f64),
    Event(Event),
}

impl Point {
    fn is_settled(&self, end: f64) -> bool {
        match self {
            Self::At(at) => *at < end,
            Self::Event(event) => event.is_settled(),
        }
    }
}

/// A signal meeting a level.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Event {
    pub(crate) signal: String,
    pub(crate) level: Level,
    pub(crate) range: Range,
    pub(crate) occurrence: Occurrence,
}

impl Event {
    /// A counted event stays where it is, but there can always be a later last one.
    fn is_settled(&self) -> bool {
        self.occurrence.count != Count::Last
    }
}

/// What a signal is compared with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Level {
    Value(f64),
    Signal(String),
}

/// Limits on the scale. A missing limit is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Range {
    pub(crate) delay: Option<f64>,
    pub(crate) from: Option<f64>,
    pub(crate) to: Option<f64>,
}

/// Functions over a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Function {
    Average,
    Rms,
    Integral,
    Minimum,
    Maximum,
    PeakToPeak,
    MinimumAt,
    MaximumAt,
}

impl Function {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "avg" => Self::Average,
            "rms" => Self::Rms,
            "integ" | "integral" => Self::Integral,
            "min" => Self::Minimum,
            "max" => Self::Maximum,
            "pp" => Self::PeakToPeak,
            "min_at" => Self::MinimumAt,
            "max_at" => Self::MaximumAt,
            _ => return None,
        })
    }

    /// Whether the result is one of the samples, or where or how far apart they are.
    pub(crate) const fn is_extreme(self) -> bool {
        !matches!(self, Self::Average | Self::Rms | Self::Integral)
    }
}

/// Reads the part of a statement after its name. Harmless oddities are added
/// to `warnings`.
pub(crate) fn parse(
    tokens: &[Token<'_>],
    place: Place<'_>,
    scope: &Scope,
    warnings: &mut Vec<Diagnostic>,
) -> Result<Kind, Failure> {
    let Some((&keyword, rest)) = tokens.split_first() else {
        return Err(place.malformed("the statement does not say what to measure"));
    };
    let mut parser = Parser { rest, place, scope, warnings };
    let name = keyword.text.to_ascii_lowercase();
    match name.as_str() {
        "param" | "expr" => parser.parameter(),
        "trig" | "targ" | "delay" => parser.delay(tokens),
        "when" => {
            let event = parser.event()?;
            Ok(Kind::When(event))
        }
        "find" => {
            if let [_] = rest {
                return Ok(Kind::Value(parser.signal("find")?));
            }
            let (signal, at) = parser.signal_and_point()?;
            Ok(Kind::Find { signal, at })
        }
        "deriv" | "derivative" => {
            let (signal, at) = parser.signal_and_point()?;
            Ok(Kind::Derivative { signal, at })
        }
        name => match Function::from_name(name) {
            Some(function) => parser.window(function),
            None => {
                let message = format!("`{}` is not a supported measurement", keyword.text);
                let known = "use trig, when, find, deriv, avg, rms, integ, min, max, pp, \
                             min_at, max_at or param";
                let span = place.token(keyword);
                Err(Diagnostic::error(code::UNSUPPORTED, message, span).with_help(known).into())
            }
        },
    }
}

struct Parser<'a, 'b> {
    rest: &'b [Token<'a>],
    place: Place<'a>,
    scope: &'b Scope,
    warnings: &'b mut Vec<Diagnostic>,
}

impl<'a, 'b> Parser<'a, 'b> {
    /// Reads `= expression` up to the end of the statement.
    fn parameter(&mut self) -> Result<Kind, Failure> {
        self.equal_sign()?;
        let Some((&first, more)) = self.rest.split_first() else {
            return Err(self.place.malformed("`param` needs an expression"));
        };
        let value = if first.unquoted().1 {
            if let Some(&extra) = more.first() {
                return Err(self.unexpected(extra));
            }
            self.scope.value(first, self.place)?
        } else {
            let text = self.place.text[first.start..].trim_end();
            self.scope.evaluate(text, self.place.within(first.start, text.len()))?
        };
        Ok(Kind::Parameter(value))
    }

    /// Reads the `trig` and `targ` clauses, in either order.
    fn delay(&mut self, tokens: &'b [Token<'a>]) -> Result<Kind, Failure> {
        // `delay` is an old name for `trig`, or a word in front of it.
        let starts_clause = |token: &Token<'_>| token.is("trig") || token.is("targ");
        let mut rest = tokens;
        if rest[0].is("delay") && rest.get(1).is_some_and(starts_clause) {
            rest = &rest[1..];
        }
        let (mut trigger, mut target) = (None, None);
        while let Some((&keyword, after)) = rest.split_first() {
            let end = after.iter().position(starts_clause).unwrap_or(after.len());
            let slot = if keyword.is("targ") { &mut target } else { &mut trigger };
            if slot.is_some() {
                return Err(self.place.malformed_at(keyword, "this clause is given twice"));
            }
            self.rest = &after[..end];
            *slot = Some(self.clause(keyword)?);
            rest = &after[end..];
        }
        let (Some(mut trigger), Some(mut target)) = (trigger, target) else {
            return Err(self.place.malformed("a delay needs both `trig` and `targ`"));
        };
        // As in ngspice, `from` in one clause holds for the other too.
        if let (Point::Event(trigger), Point::Event(target)) = (&mut trigger, &mut target) {
            let from = (trigger.range.from, target.range.from);
            trigger.range.from = from.0.or(from.1);
            target.range.from = from.1.or(from.0);
        }
        Ok(Kind::Delay { trigger, target })
    }

    /// Reads what follows `trig` or `targ`.
    fn clause(&mut self, keyword: Token<'_>) -> Result<Point, Failure> {
        if self.rest.first().is_some_and(|token| token.is("at")) {
            return self.point_at();
        }
        let signal = self.signal(keyword.text)?;
        let options = self.options()?;
        options.reject_at("a clause has either a signal or `at`, not both")?;
        let Some(occurrence) = options.occurrence() else {
            let message = format!("`{}` needs `at`, `rise`, `fall` or `cross`", keyword.text);
            return Err(self.place.malformed_at(keyword, message));
        };
        let level = options.level().unwrap_or_else(|| {
            let message = format!("`{}` has no `val`, so 0 is used", keyword.text);
            let span = self.place.token(keyword);
            self.warnings.push(Diagnostic::warning(code::NO_EFFECT, message, span));
            0.0
        });
        let range = options.range();
        Ok(Point::Event(Event { signal, level: Level::Value(level), range, occurrence }))
    }

    /// Reads `at = x` and nothing else.
    fn point_at(&mut self) -> Result<Point, Failure> {
        let options = self.options()?;
        options.only_at().map(Point::At)
    }

    /// Reads the signal of `find` or `deriv` and where to look at it.
    fn signal_and_point(&mut self) -> Result<(String, Point), Failure> {
        let signal = self.signal("find")?;
        let Some((&next, after)) = self.rest.split_first() else {
            return Err(self.place.malformed("`at` or `when` is missing"));
        };
        if next.is("when") {
            self.rest = after;
            return Ok((signal, Point::Event(self.event()?)));
        }
        Ok((signal, self.point_at()?))
    }

    /// Reads `signal = level conditions`.
    fn event(&mut self) -> Result<Event, Failure> {
        let signal = self.signal("when")?;
        self.equal_sign()?;
        let Some((&level, after)) = self.rest.split_first() else {
            return Err(self.place.malformed("a level is missing after `=`"));
        };
        self.rest = after;
        let level = self.level(level)?;
        let options = self.options()?;
        options.reject_at("`at` cannot be combined with `when`")?;
        options.reject_level("the level is already given after `=`")?;
        // Without a count the first crossing in either direction is meant.
        let occurrence = options.occurrence().unwrap_or(Occurrence::FIRST);
        Ok(Event { signal, level, range: options.range(), occurrence })
    }

    /// A level is a number, an expression over names in scope, or a signal.
    /// Only a quoted word is sure to be an expression, so an unquoted one that
    /// has no value is taken as a signal.
    fn level(&self, token: Token<'_>) -> Result<Level, Failure> {
        match self.scope.value(token, self.place) {
            Ok(value) => Ok(Level::Value(value)),
            Err(Failure::Malformed(_)) if !token.unquoted().1 => {
                Ok(Level::Signal(token.text.to_owned()))
            }
            Err(failure) => Err(failure),
        }
    }

    fn window(&mut self, function: Function) -> Result<Kind, Failure> {
        let signal = self.signal("this measurement")?;
        let options = self.options()?;
        options.reject_at("`at` has no meaning over a window")?;
        options.reject_level("`val` has no meaning over a window")?;
        options.reject_occurrence("`rise`, `fall` and `cross` have no meaning over a window")?;
        Ok(Kind::Window { function, signal, range: options.range() })
    }

    /// Reads all remaining `name = value` pairs.
    fn options(&mut self) -> Result<Options<'a>, Failure> {
        Options::parse(std::mem::take(&mut self.rest), self.place, self.scope)
    }

    fn signal(&mut self, owner: &str) -> Result<String, Failure> {
        match self.rest.split_first() {
            Some((&token, after)) if token.text != "=" => {
                self.rest = after;
                Ok(token.unquoted().0.to_owned())
            }
            _ => Err(self.place.malformed(format!("a signal is missing after `{owner}`"))),
        }
    }

    fn equal_sign(&mut self) -> Result<(), Failure> {
        match self.rest.split_first() {
            Some((token, after)) if token.text == "=" => {
                self.rest = after;
                Ok(())
            }
            Some((&token, _)) => {
                Err(self.place.malformed_at(token, format!("expected `=` before `{}`", token.text)))
            }
            None => Err(self.place.malformed("`=` is missing at the end")),
        }
    }

    fn unexpected(&self, token: Token<'_>) -> Failure {
        self.place.malformed_at(token, format!("unexpected `{}`", token.text))
    }
}
