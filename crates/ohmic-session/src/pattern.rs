//! Names of parts in a specification, in which `*` stands for any text.

use ohmic_base::Span;
use ohmic_syntax::settings::{Read, word};
use ohmic_syntax::{Arg, Value};

/// A name such as `r1`, `x1.q3` or `c*`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pattern {
    /// In lower case.
    pub(crate) text: String,
    pub(crate) span: Span,
}

impl Pattern {
    pub(crate) fn read(value: &Value) -> Read<Self> {
        match value {
            Value::Text(text, span) => Ok(Self { text: text.to_lowercase(), span: *span }),
            other => word(other).map(|word| Self { text: word.text.clone(), span: word.span }),
        }
    }

    /// The names at the start of a statement, and what follows them.
    pub(crate) fn leading(args: &[Arg]) -> Read<(Vec<Self>, &[Arg])> {
        let is_name = |arg: &Arg| matches!(arg, Arg::Value(_));
        let count = args.iter().take_while(|arg| is_name(arg)).count();
        let names = args[..count].iter().filter_map(|arg| match arg {
            Arg::Value(value) => Some(Self::read(value)),
            _ => None,
        });
        Ok((names.collect::<Read<_>>()?, &args[count..]))
    }

    /// Whether the name fits. A `*` does not reach into subcircuits: `r*` is not `x1.r2`.
    pub(crate) fn fits(&self, name: &str) -> bool {
        let depth = |text: &str| text.matches('.').count();
        let mut parts = self.text.split('*');
        let Some(mut rest) = parts.next().and_then(|start| name.strip_prefix(start)) else {
            return false;
        };
        let mut parts = parts.peekable();
        if parts.peek().is_none() {
            return rest.is_empty();
        }
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                return rest.ends_with(part) && depth(name) == depth(&self.text);
            }
            let Some(at) = rest.find(part) else { return false };
            rest = &rest[at + part.len()..];
        }
        false
    }
}

/// Whether one of the names fits.
pub(crate) fn any_fits(patterns: &[Pattern], name: &str) -> bool {
    patterns.iter().any(|pattern| pattern.fits(name))
}

#[cfg(test)]
mod tests {
    use ohmic_base::SourceId;

    use super::*;

    #[test]
    fn a_star_stands_for_any_text_at_its_level() {
        let fits = |pattern: &str, name: &str| {
            let span = Span::new(SourceId(0), 0, 0);
            Pattern { text: pattern.to_owned(), span }.fits(name)
        };
        for (pattern, name) in [
            ("r1", "r1"),
            ("r*", "r1"),
            ("r*", "r"),
            ("*", "q7"),
            ("x1.r*", "x1.r2"),
            ("r*a*b", "r1a22b"),
        ] {
            assert!(fits(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [
            ("r1", "r10"),
            ("r*", "x1.r2"),
            ("*", "x1.r2"),
            ("r*a*b", "r1b"),
            ("c*", "r1"),
            ("r*b", "r1"),
        ] {
            assert!(!fits(pattern, name), "{pattern} {name}");
        }
    }
}
