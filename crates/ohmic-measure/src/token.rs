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
