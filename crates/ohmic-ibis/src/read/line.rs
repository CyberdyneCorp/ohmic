//! Lines, words and numbers.

use std::ops::Range;

use crate::file::Spread;

/// A line without its comment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line<'a> {
    text: &'a str,
    /// Where it begins in the file.
    start: usize,
}

/// A word and its place in the file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Word<'a> {
    pub(crate) text: &'a str,
    start: usize,
}

impl Word<'_> {
    pub(crate) const fn range(&self) -> Range<usize> {
        self.start..self.start + self.text.len()
    }

    /// Whether it is this name, in upper or lower case.
    pub(crate) fn is(&self, name: &str) -> bool {
        self.text.eq_ignore_ascii_case(name)
    }
}

impl<'a> Line<'a> {
    /// The line at `start`, up to its comment.
    pub(crate) fn new(text: &'a str, start: usize, comment: char) -> Self {
        let text = text.split(comment).next().unwrap_or("").trim_end();
        let blank = text.len() - text.trim_start().len();
        Self { text: &text[blank..], start: start + blank }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) const fn range(&self) -> Range<usize> {
        self.start..self.start + self.text.len()
    }

    /// The whole of it as one word.
    pub(crate) const fn whole(&self) -> Word<'a> {
        Word { text: self.text, start: self.start }
    }

    /// What follows one of its words.
    pub(crate) fn after(&self, word: Word<'_>) -> &'a str {
        self.text.get(word.range().end.saturating_sub(self.start)..).unwrap_or_default()
    }

    /// The name in brackets in the form of [`plain`] and what follows it, if this is a keyword.
    pub(crate) fn keyword(&self) -> Option<(String, Word<'a>, Self)> {
        let inside = self.text.strip_prefix('[')?;
        let length = inside.find(']')?;
        let name = Word { text: &inside[..length], start: self.start + 1 };
        let rest = &inside[length + 1..];
        let blank = rest.len() - rest.trim_start().len();
        let start = self.start + length + 2 + blank;
        Some((plain(name.text), name, Self { text: &rest[blank..], start }))
    }

    /// Its words. An equals sign separates them, too.
    pub(crate) fn words(&self) -> Vec<Word<'a>> {
        let is_gap = |c: char| c.is_whitespace() || c == '=';
        let offset = |part: &str| part.as_ptr() as usize - self.text.as_ptr() as usize;
        let parts = self.text.split(is_gap).filter(|part| !part.is_empty());
        parts.map(|text| Word { text, start: self.start + offset(text) }).collect()
    }
}

/// A keyword in lower case with single blanks, which underscores are equal to.
fn plain(name: &str) -> String {
    let parts = name.split(|c: char| c == '_' || c.is_whitespace());
    let parts: Vec<_> =
        parts.filter(|part| !part.is_empty()).map(str::to_ascii_lowercase).collect();
    parts.join(" ")
}

/// A number with a letter that scales it. Letters after that are its unit.
pub(crate) fn number(word: &str) -> Option<f64> {
    let (digits, unit) = word.split_at(digits(word));
    if unit.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let value: f64 = digits.parse().ok()?;
    // A division by a power of ten is exact but for one rounding, a product with 1e-9 is not.
    let value = match unit.chars().next() {
        Some('T') => value * 1e12,
        Some('G') => value * 1e9,
        Some('M') => value * 1e6,
        Some('k' | 'K') => value * 1e3,
        Some('m') => value / 1e3,
        Some('u') => value / 1e6,
        Some('n') => value / 1e9,
        Some('p') => value / 1e12,
        Some('f') => value / 1e15,
        // Clear to a reader, but nothing in the standard.
        Some('N' | 'P' | 'U') => return None,
        Some(letter) if !letter.is_ascii_alphabetic() => return None,
        _ => value,
    };
    value.is_finite().then_some(value)
}

/// The length of the number that a word begins with.
fn digits(word: &str) -> usize {
    let bytes = word.as_bytes();
    let run = |from: usize| {
        let digits = bytes[from..].iter().take_while(|byte| byte.is_ascii_digit());
        from + digits.count()
    };
    let is_sign = |at: usize| matches!(bytes.get(at), Some(b'+' | b'-'));
    let mut end = run(usize::from(is_sign(0)));
    if bytes.get(end) == Some(&b'.') {
        end = run(end + 1);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let first = end + 1 + usize::from(is_sign(end + 1));
        let last = run(first);
        if last > first {
            return last;
        }
    }
    end
}

/// A number or `NA`.
pub(crate) fn entry(word: &str) -> Option<Option<f64>> {
    if word.eq_ignore_ascii_case("na") { Some(None) } else { number(word).map(Some) }
}

/// Volts per second from `volts/seconds`, without a sign.
pub(crate) fn slope(word: &str) -> Option<Option<f64>> {
    if word.eq_ignore_ascii_case("na") {
        return Some(None);
    }
    let (volts, seconds) = word.split_once('/')?;
    let rate = (number(volts)? / number(seconds)?).abs();
    (rate.is_finite() && rate > 0.0).then_some(Some(rate))
}

/// What is wrong with the three values of a line.
pub(crate) enum Fault<'a> {
    /// There are not three of them.
    Count,
    /// One is no number.
    Word(Word<'a>),
    /// The first one is `NA`.
    Typical,
}

/// Reads the three values of a line.
pub(crate) fn spread<'a>(
    words: &[Word<'a>],
    read: impl Fn(&str) -> Option<Option<f64>>,
) -> Result<Spread, Fault<'a>> {
    let [typical, minimum, maximum] = words else { return Err(Fault::Count) };
    let value = |word: &Word<'a>| read(word.text).ok_or(Fault::Word(*word));
    let typical = value(typical)?.ok_or(Fault::Typical)?;
    Ok(Spread { typical, minimum: value(minimum)?, maximum: value(maximum)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_scales_a_number_and_the_rest_is_its_unit() {
        let expected = [
            ("5.0V", 5.0),
            ("-3900.0m", -3.9),
            ("1.2pF", 1.2e-12),
            ("1.5E-3", 1.5e-3),
            ("2e", 2.0),
            (".5n", 0.5e-9),
            ("50ohms", 50.0),
            ("1M", 1e6),
            ("+7.", 7.0),
        ];
        for (word, value) in expected {
            let read = number(word).unwrap();
            assert!((read - value).abs() <= 1e-12 * value.abs(), "{word}: {read}");
        }
        for word in
            ["", "-", "V", "1N", "1.2.3", "0.3O0", "1,5", "1e999", "nan", "inf", "--1", "1é"]
        {
            assert_eq!(number(word), None, "{word}");
        }
    }

    #[test]
    fn slopes_are_fractions() {
        assert_eq!(slope("2.2/1.1n"), Some(Some(2.2 / (1.1 / 1e9))));
        assert_eq!(slope("NA"), Some(None));
        for word in ["1/0", "0/1n", "1", "/", "a/b"] {
            assert_eq!(slope(word), None, "{word}");
        }
    }

    #[test]
    fn keywords_have_one_form() {
        let line = Line::new("  [Rising_Waveform]  x | y", 10, '|');
        let (name, _, rest) = line.keyword().unwrap();
        assert_eq!((name.as_str(), rest.text, rest.start), ("rising waveform", "x", 31));
        assert!(Line::new("[Rising", 0, '|').keyword().is_none());
    }
}
