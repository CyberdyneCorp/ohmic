//! The texts of `$strobe` and similar tasks.

use std::fmt::Write as _;

/// How a value is written, from a format such as `%-8.3g`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// What the letter asks for.
    pub style: Style,
    /// Fill up with blanks on the right, not on the left.
    pub is_left: bool,
    /// What stands before a number that is not negative: `+` or a blank.
    pub sign: Option<char>,
    /// Fill up with zeros on the left.
    pub is_zero_filled: bool,
    /// The smallest number of characters.
    pub width: usize,
    /// Digits after the point, or significant digits for [`Style::General`].
    pub precision: Option<usize>,
}

/// The letter of a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// `%d`
    Decimal,
    /// `%h` and `%x`
    Hexadecimal,
    /// `%o`
    Octal,
    /// `%b`
    Binary,
    /// `%c`
    Character,
    /// `%e`
    Exponent,
    /// `%f`
    Fixed,
    /// `%g`
    General,
    /// `%r`: a scale factor such as `k` instead of an exponent
    Engineering,
    /// `%s`
    Text,
}

/// The largest width and precision.
pub(crate) const WIDEST: usize = 400;

impl Format {
    /// A format without any extras.
    #[must_use]
    pub const fn plain(style: Style) -> Self {
        Self { style, is_left: false, sign: None, is_zero_filled: false, width: 0, precision: None }
    }

    /// Writes a whole number. Styles for real numbers convert it.
    #[must_use]
    pub fn integer(&self, value: i32) -> String {
        self.fill(match self.style {
            Style::Decimal | Style::Text => self.signed(value.to_string()),
            Style::Hexadecimal => format!("{value:x}"),
            Style::Octal => format!("{value:o}"),
            Style::Binary => format!("{value:b}"),
            Style::Character => {
                char::from_u32(value.cast_unsigned() & 0xff).unwrap_or(' ').to_string()
            }
            _ => return self.real(f64::from(value)),
        })
    }

    /// Writes a real number. Styles for whole numbers round it.
    #[must_use]
    pub fn real(&self, value: f64) -> String {
        if !value.is_finite() {
            return Self { is_zero_filled: false, ..*self }.fill(value.to_string().to_lowercase());
        }
        let precision = self.precision.unwrap_or(6).min(WIDEST);
        let text = match self.style {
            Style::Exponent => exponential(value, precision),
            Style::Fixed => format!("{value:.precision$}"),
            Style::General | Style::Text => general(value, precision),
            Style::Engineering => engineering(value, precision),
            Style::Decimal => format!("{:.0}", value.round()),
            _ => return self.integer(crate::numbers::round(value)),
        };
        self.fill(self.signed(text))
    }

    fn signed(&self, text: String) -> String {
        match self.sign {
            Some(sign) if !text.starts_with('-') => format!("{sign}{text}"),
            _ => text,
        }
    }

    /// Writes a text.
    #[must_use]
    pub fn text(&self, value: &str) -> String {
        Self { is_zero_filled: false, ..*self }.fill(value.to_owned())
    }

    fn fill(&self, text: String) -> String {
        let width = self.width.min(WIDEST);
        let missing = width.saturating_sub(text.chars().count());
        if missing == 0 {
            text
        } else if self.is_left {
            format!("{text:width$}")
        } else if self.is_zero_filled {
            let digits = text.trim_start_matches(['-', '+', ' ']);
            let sign = &text[..text.len() - digits.len()];
            format!("{sign}{}{digits}", "0".repeat(missing))
        } else {
            format!("{text:>width$}")
        }
    }
}

/// `1.5e-06`, with two digits in the exponent at least.
fn exponential(value: f64, precision: usize) -> String {
    let text = format!("{value:.precision$e}");
    let Some((mantissa, exponent)) = text.split_once('e') else { return text };
    let digits = exponent.trim_start_matches('-');
    let sign = if digits.len() < exponent.len() { '-' } else { '+' };
    format!("{mantissa}e{sign}{digits:0>2}")
}

/// The shorter one of both notations, without zeros at the end.
fn general(value: f64, precision: usize) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let digits = precision.max(1);
    let text = exponential(value, digits - 1);
    let Some((mantissa, exponent)) = text.split_once('e') else { return text };
    let power: i32 = exponent.parse().unwrap_or(0);
    let trimmed = |text: &str| {
        let shorter = if text.contains('.') { text.trim_end_matches('0') } else { text };
        shorter.trim_end_matches('.').to_owned()
    };
    if power < -4 || power >= digits as i32 {
        return format!("{}e{exponent}", trimmed(mantissa));
    }
    let places = usize::try_from(digits as i32 - 1 - power).unwrap_or(0);
    trimmed(&format!("{value:.places$}"))
}

fn engineering(value: f64, precision: usize) -> String {
    const FACTORS: [(f64, &str); 10] = [
        (1e12, "T"),
        (1e9, "G"),
        (1e6, "M"),
        (1e3, "K"),
        (1.0, ""),
        (1e-3, "m"),
        (1e-6, "u"),
        (1e-9, "n"),
        (1e-12, "p"),
        (1e-15, "f"),
    ];
    let mut text = String::new();
    let size = value.abs();
    let found = FACTORS.iter().find(|(factor, _)| size >= *factor);
    let (factor, letter) = match found {
        Some(found) => *found,
        None if size == 0.0 => (1.0, ""),
        None => (1e-18, "a"),
    };
    // Writing to a string cannot fail.
    let _ = write!(text, "{:.precision$}{letter}", value / factor);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_numbers_look_as_in_c() {
        let write =
            |style, precision, value| Format { precision, ..Format::plain(style) }.real(value);
        assert_eq!(write(Style::General, None, 0.0001), "0.0001");
        assert_eq!(write(Style::General, None, 0.00001), "1e-05");
        assert_eq!(write(Style::General, None, 123_456.0), "123456");
        assert_eq!(write(Style::General, None, 1_234_567.0), "1.23457e+06");
        assert_eq!(write(Style::General, Some(3), 299.7), "300");
        assert_eq!(write(Style::Exponent, Some(2), -1.5e-6), "-1.50e-06");
        assert_eq!(write(Style::Fixed, None, 2.5), "2.500000");
        assert_eq!(write(Style::Engineering, Some(2), 4700.0), "4.70K");
        assert_eq!(write(Style::Decimal, None, 2.5), "3");
        assert_eq!(write(Style::General, None, f64::NEG_INFINITY), "-inf");
    }

    #[test]
    fn a_width_fills_up_with_blanks_or_zeros() {
        let base = Format { width: 5, ..Format::plain(Style::Decimal) };
        assert_eq!(base.integer(-42), "  -42");
        assert_eq!(Format { is_left: true, ..base }.integer(-42), "-42  ");
        assert_eq!(Format { is_zero_filled: true, ..base }.integer(-42), "-0042");
        assert_eq!(Format { width: 0, ..Format::plain(Style::Hexadecimal) }.integer(255), "ff");
        assert_eq!(base.text("ab"), "   ab");
        let plus = Format { sign: Some('+'), ..base };
        assert_eq!([plus.integer(42), plus.integer(-42)], ["  +42", "  -42"]);
        assert_eq!(Format { is_zero_filled: true, ..plus }.integer(42), "+0042");
    }
}
