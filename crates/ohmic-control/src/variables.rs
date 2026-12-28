//! Variables of `set`, and their place in the text of commands.

use std::collections::BTreeMap;

use ohmic_base::parse_number;

use crate::number::echoed;

/// The value of a variable.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Setting {
    /// Set without a value.
    Flag,
    Number(f64),
    Text(String),
    List(Vec<String>),
}

impl Setting {
    /// A number when the whole text is one.
    pub(crate) fn from_text(text: &str) -> Self {
        let is_number = text.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c));
        match parse_number(text) {
            Some(value) if is_number && ends_as_number(text) => Self::Number(value),
            _ => Self::Text(text.to_owned()),
        }
    }

    /// The words that take the place of `$name`.
    pub(crate) fn words(&self) -> Vec<String> {
        match self {
            // ngspice writes whole numbers in full and rounds others.
            Self::Number(value) if value.fract() == 0.0 && value.abs() < 2_147_483_648.0 => {
                vec![format!("{value:.0}")]
            }
            Self::Number(value) => vec![echoed(*value, 6)],
            Self::Flag => vec!["TRUE".to_owned()],
            Self::Text(text) => vec![text.clone()],
            Self::List(words) => words.clone(),
        }
    }
}

/// Whether nothing but a scale factor follows the digits: `2n2222` is a name.
fn ends_as_number(text: &str) -> bool {
    let tail = text.trim_start_matches(|c: char| c.is_ascii_digit() || "+-.".contains(c));
    !tail.contains(|c: char| c.is_ascii_digit() || c == '_')
        || tail.strip_prefix(['e', 'E']).is_some_and(|rest| {
            rest.trim_start_matches(['+', '-']).starts_with(|c: char| c.is_ascii_digit())
                && rest.chars().all(|c| c.is_ascii_digit() || "+-".contains(c))
        })
}

/// All variables, by name.
pub(crate) type Variables = BTreeMap<String, Setting>;

/// Finds the values that take the place of `$...`.
pub(crate) trait Lookup {
    /// The words of a variable.
    fn variable(&self, name: &str) -> Option<Vec<String>>;

    /// The values of `$&expression` as text. As in ngspice only the real part
    /// of complex values counts, so that they can take the place of numbers.
    fn vector(&mut self, expression: &str) -> Result<String, String>;
}

/// Replaces every `$name`, `$name[2]`, `$#name`, `$?name` and `$&vector`.
/// What cannot be found is left out and reported in the second value.
pub(crate) fn substitute(text: &str, lookup: &mut dyn Lookup) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut errors = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        let braced = rest[..at].ends_with('{');
        out.push_str(&rest[..at - usize::from(braced)]);
        let (length, value) = reference(&rest[at + 1..], lookup);
        match value {
            Ok(value) => out.push_str(&value),
            Err(error) => errors.push(error),
        }
        rest = &rest[at + 1 + length..];
        if braced {
            match rest.strip_prefix('}') {
                Some(after) => rest = after,
                None => errors.push("expected `}` after `{$...`".to_owned()),
            }
        }
    }
    out.push_str(rest);
    (out, errors)
}

/// Reads what follows a `$`. Returns its length and the text in its place.
fn reference(text: &str, lookup: &mut dyn Lookup) -> (usize, Result<String, String>) {
    if let Some(expression) = text.strip_prefix('&') {
        return vector_reference(expression, lookup);
    }
    let (kind, name) = match text.as_bytes().first() {
        Some(b'?') => ('?', &text[1..]),
        Some(b'#') => ('#', &text[1..]),
        _ => (' ', text),
    };
    let mark = text.len() - name.len();
    let end = name.find(|c: char| !(c.is_alphanumeric() || "_.-#@".contains(c)));
    let full = end.unwrap_or(name.len());
    if full == 0 {
        // A `$` on its own is ordinary text.
        return (mark, Ok(format!("${}", &text[..mark])));
    }
    // In `$file.txt` and `$a-$b` the name is shorter than it looks.
    let found = (1..=full)
        .rev()
        .filter(|&end| {
            end == full || name.get(end..).is_some_and(|rest| rest.starts_with(['.', '-']))
        })
        .find_map(|end| lookup.variable(name.get(..end)?).map(|words| (end, words)));
    if kind == '?' {
        let set = if found.is_some() { "1" } else { "0" };
        return (mark + found.map_or(full, |(end, _)| end), Ok(set.to_owned()));
    }
    let Some((end, words)) = found else {
        return (mark + full, Err(format!("there is no variable `{}`", &name[..full])));
    };
    if kind == '#' {
        return (mark + end, Ok(words.len().to_string()));
    }
    let Some((inside, length)) = enclosed(&name[end..], '[', ']') else {
        return (mark + end, Ok(words.join(" ")));
    };
    let picked = pick(&words, inside, lookup)
        .ok_or_else(|| format!("`{}` has no element [{inside}]", &name[..end]));
    (mark + end + length, picked)
}

/// Elements of a list: `2`, `2-3`, `2-` or `-3`, counted from 1.
fn pick(words: &[String], range: &str, lookup: &mut dyn Lookup) -> Option<String> {
    let (range, _) = substitute(range, lookup);
    if range.trim() == "0" {
        // The first one, too, as in ngspice.
        return words.first().cloned();
    }
    let place = |text: &str, default: usize| {
        if text.trim().is_empty() { Some(default) } else { text.trim().parse().ok() }
    };
    let (from, to) = match range.split_once('-') {
        Some((from, to)) => (place(from, 1)?, place(to, words.len())?),
        None => (place(&range, 0)?, place(&range, 0)?),
    };
    Some(words.get(from.checked_sub(1)?..to)?.join(" "))
}

/// `$&name`, `$&v(out)[3]` or `$&(expression)`.
fn vector_reference(text: &str, lookup: &mut dyn Lookup) -> (usize, Result<String, String>) {
    let is_name = |c: char| c.is_alphanumeric() || "_.#@".contains(c);
    let mut end = text.find(|c| !is_name(c)).unwrap_or(text.len());
    // A full stop after a name ends the sentence.
    end = text[..end].trim_end_matches('.').len();
    if let Some((_, length)) = enclosed(&text[end..], '(', ')') {
        end += length;
    }
    while let Some((_, length)) = enclosed(&text[end..], '[', ']') {
        end += length;
    }
    if end == 0 {
        return (1, Err("the name of a vector is missing after `$&`".to_owned()));
    }
    let (expression, errors) = substitute(&text[..end], lookup);
    let value = match errors.into_iter().next() {
        Some(error) => Err(error),
        None => lookup.vector(&expression),
    };
    (1 + end, value)
}

/// The text between a bracket at the start and its partner, and the length
/// with both.
pub(crate) fn enclosed(text: &str, open: char, close: char) -> Option<(&str, usize)> {
    if !text.starts_with(open) {
        return None;
    }
    let mut depth = 0;
    for (at, letter) in text.char_indices() {
        if letter == open {
            depth += 1;
        } else if letter == close {
            depth -= 1;
            if depth == 0 {
                return Some((&text[1..at], at + 1));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;

    impl Lookup for Fixed {
        fn variable(&self, name: &str) -> Option<Vec<String>> {
            Some(match name {
                "x" => vec!["5".to_owned()],
                "file" => vec!["out".to_owned()],
                "list" => ["a", "b", "c"].map(ToOwned::to_owned).to_vec(),
                "n.m" => vec!["dotted".to_owned()],
                _ => return None,
            })
        }

        fn vector(&mut self, expression: &str) -> Result<String, String> {
            if expression == "no" { Err("no".to_owned()) } else { Ok(format!("<{expression}>")) }
        }
    }

    fn replaced(text: &str) -> String {
        let (text, errors) = substitute(text, &mut Fixed);
        if errors.is_empty() { text } else { format!("{text}!{}", errors.join("!")) }
    }

    #[test]
    fn names_are_replaced() {
        assert_eq!(replaced("a $x {$x}um $x,$x ($x)"), "a 5 5um 5,5 (5)");
        assert_eq!(replaced("$file.raw $n.m $x-$x"), "out.raw dotted 5-5");
        assert_eq!(replaced("$list $list[2] $list[2-3] $list[$?x] $list[0]"), "a b c b b c a a");
        assert_eq!(replaced("$#list $?x $?y"), "3 1 0");
        assert_eq!(replaced("cost $ 5 $"), "cost $ 5 $");
    }

    #[test]
    fn vectors_are_replaced() {
        assert_eq!(replaced("$&a. $&v(out)[2] $&(a+1)"), "<a>. <v(out)[2]> <(a+1)>");
        assert_eq!(replaced("$&a,$&b[$x] {$&a}x"), "<a>,<b[5]> <a>x");
        assert_eq!(replaced("$&tran1.v(x)"), "<tran1.v(x)>");
    }

    #[test]
    fn what_is_missing_is_reported() {
        assert_eq!(replaced("a $y b"), "a  b!there is no variable `y`");
        assert_eq!(replaced("$list[4]"), "!`list` has no element [4]");
        assert_eq!(replaced("$&no"), "!no");
        assert!(replaced("{$x").contains("expected `}`"));
    }

    #[test]
    fn numbers_are_recognized() {
        let words = |text: &str| Setting::from_text(text).words().join(" ");
        assert_eq!(words("1e-5"), "1E-05");
        assert_eq!(words("5"), "5");
        assert_eq!(words("6.50"), "6.5");
        assert_eq!(Setting::from_text("1k"), Setting::Number(1000.0));
        for text in ["2n2222", "tran1", "", "e5", "1_a"] {
            assert_eq!(Setting::from_text(text), Setting::Text(text.to_owned()));
        }
    }
}
