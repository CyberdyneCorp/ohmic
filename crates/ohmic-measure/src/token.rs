//! Splits a `.meas` statement into words and equal signs.

/// One piece of a statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    /// The text as written, quotes included. An equal sign stands alone.
    pub(crate) text: &'a str,
    /// Where it starts in the statement.
    pub(crate) start: usize,
}

impl<'a> Token<'a> {
    /// Whether this is the word `word`, in any case.
    pub(crate) fn is(&self, word: &str) -> bool {
        self.text.eq_ignore_ascii_case(word)
    }

    /// The text without surrounding quotes or braces, and whether it had any.
    pub(crate) fn unquoted(&self) -> (&'a str, bool) {
        for (open, close) in [('\'', '\''), ('"', '"'), ('{', '}')] {
            let inner = self.text.strip_prefix(open).and_then(|text| text.strip_suffix(close));
            if let Some(inner) = inner {
                return (inner, true);
            }
        }
        (self.text, false)
    }
}

/// Words that `LTspice` puts before a value without an equal sign.
const ASSIGNED: [&str; 9] = ["from", "to", "td", "at", "val", "rise", "fall", "cross", "param"];

/// Writes out what `LTspice` lets a statement leave out: the equal sign in
/// `from 1m`, and `val` in `trig v(a)=1`.
pub(crate) fn complete(tokens: Vec<Token<'_>>) -> Vec<Token<'_>> {
    let mut full: Vec<Token<'_>> = Vec::with_capacity(tokens.len());
    for token in tokens {
        let is_equal = token.text == "=";
        let before = |back: usize, words: &[&str]| {
            let earlier = full.len().checked_sub(back).map(|index| full[index]);
            earlier.is_some_and(|earlier| words.iter().any(|word| earlier.is(word)))
        };
        let added = if !is_equal && before(1, &ASSIGNED) {
            Some("=")
        } else if is_equal && before(2, &["trig", "targ"]) && !before(1, &["at"]) {
            Some("val")
        } else {
            None
        };
        full.extend(added.map(|text| Token { text, start: token.start }));
        full.push(token);
    }
    full
}

/// Splits at white space, commas and equal signs that are outside
/// parentheses, braces and quotes. The error is a sentence.
pub(crate) fn tokenize(text: &str) -> Result<Vec<Token<'_>>, String> {
    let mut tokens = Vec::new();
    let mut start = None;
    let mut open: Vec<char> = Vec::new();
    let mut finish = |start: &mut Option<usize>, end: usize| {
        if let Some(start) = start.take() {
            tokens.push(Token { text: &text[start..end], start });
        }
    };
    for (at, c) in text.char_indices() {
        if let Some(&closer) = open.last() {
            if c == closer {
                open.pop();
                // A quoted word ends with its quote: `'x'td=1n` is two words.
                if open.is_empty() && c != ')' {
                    finish(&mut start, at + 1);
                }
            } else if !matches!(closer, '\'' | '"') {
                open.extend(closer_of(c));
            }
            continue;
        }
        if c.is_whitespace() || c == ',' {
            finish(&mut start, at);
        } else if c == '=' && !is_comparison(text, at) {
            finish(&mut start, at);
            finish(&mut Some(at), at + 1);
        } else if matches!(c, ')' | '}') {
            return Err(format!("`{c}` has no opening partner"));
        } else {
            // It also starts with its quote.
            if matches!(c, '\'' | '"' | '{') {
                finish(&mut start, at);
            }
            start.get_or_insert(at);
            open.extend(closer_of(c));
        }
    }
    if let Some(closer) = open.last() {
        return Err(format!("a closing `{closer}` is missing"));
    }
    finish(&mut start, text.len());
    Ok(tokens)
}

const fn closer_of(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '{' => Some('}'),
        '\'' | '"' => Some(c),
        _ => None,
    }
}

/// Whether the equal sign at `at` belongs to `==`, `<=`, `>=` or `!=`, which
/// may stand in an unquoted expression.
fn is_comparison(text: &str, at: usize) -> bool {
    text[at + 1..].starts_with('=') || text[..at].ends_with(['=', '<', '>', '!'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<&str> {
        tokenize(text).unwrap().iter().map(|token| token.text).collect()
    }

    #[test]
    fn words_quotes_and_equal_signs() {
        assert_eq!(
            words("tran d trig v(a, b) VAL = 'x = 1' rise=1,targ"),
            ["tran", "d", "trig", "v(a, b)", "VAL", "=", "'x = 1'", "rise", "=", "1", "targ"]
        );
        assert_eq!(words("val='x'td={y+{1}}"), ["val", "=", "'x'", "td", "=", "{y+{1}}"]);
        assert_eq!(words("param = a>=b"), ["param", "=", "a>=b"]);
        assert_eq!(words("  "), Vec::<&str>::new());
    }

    #[test]
    fn unbalanced_text_is_refused() {
        for text in ["v(a", "val='x", "a)", "{a", "b}"] {
            assert!(tokenize(text).is_err(), "{text}");
        }
    }

    #[test]
    fn quotes_come_off() {
        let unquoted = |text| tokenize(text).unwrap()[0].unquoted();
        assert_eq!(unquoted("'a b'"), ("a b", true));
        assert_eq!(unquoted("{a}"), ("a", true));
        assert_eq!(unquoted("a"), ("a", false));
    }
}
