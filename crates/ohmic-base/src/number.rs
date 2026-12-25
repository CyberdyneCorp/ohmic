//! SPICE numeric literals with engineering suffixes.

/// Suffixes and their powers of ten, longest first so `meg` wins over `m`.
const SUFFIXES: [(&str, i32); 12] = [
    ("meg", 6),
    ("t", 12),
    ("g", 9),
    ("k", 3),
    ("m", -3),
    ("u", -6),
    ("\u{b5}", -6),
    ("\u{3bc}", -6),
    ("n", -9),
    ("p", -12),
    ("f", -15),
    ("a", -18),
];

/// A mil, a thousandth of an inch, in metres.
const MIL: f64 = 25.4e-6;

/// Parses a SPICE number such as `4.7k`, `10MEG`, `1e-12`, `100nF` or `5V`.
///
/// Suffixes ignore case. `m` is milli and `meg` is mega. Letters after the
/// suffix are units and are ignored. Returns `None` for anything else,
/// including a trailing digit or symbol, so that typing errors are reported.
///
/// ```
/// use ohmic_base::parse_number;
/// assert_eq!(parse_number("4.7k"), Some(4700.0));
/// assert_eq!(parse_number("10MegOhm"), Some(10e6));
/// assert_eq!(parse_number("1k5"), None);
/// ```
#[must_use]
pub fn parse_number(text: &str) -> Option<f64> {
    let (mantissa_end, exponent_end) = scan_literal(text.as_bytes())?;
    let unit = &text[exponent_end..];
    if !unit.chars().all(|c| c.is_alphabetic() || c == '%') {
        return None;
    }
    let unit = unit.to_lowercase();
    let literal = &text[..exponent_end];
    let value = if unit.starts_with("mil") {
        literal.parse::<f64>().ok()? * MIL
    } else if let Some((_, power)) = SUFFIXES.iter().find(|(name, _)| unit.starts_with(name)) {
        // Folding the suffix into the exponent rounds once: 100n is exactly 1e-7.
        let written = match text[mantissa_end..exponent_end].get(1..) {
            Some(digits) => digits.parse::<i32>().ok()?,
            None => 0,
        };
        let exponent = written.checked_add(*power)?;
        format!("{}e{exponent}", &text[..mantissa_end]).parse().ok()?
    } else {
        literal.parse().ok()?
    };
    value.is_finite().then_some(value)
}

/// Finds the ends of the mantissa and of the optional exponent.
fn scan_literal(bytes: &[u8]) -> Option<(usize, usize)> {
    let digits = |from: usize| bytes[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let sign = |at: usize| usize::from(matches!(bytes.get(at), Some(b'+' | b'-')));

    let start = sign(0);
    let whole = digits(start);
    let mut mantissa_end = start + whole;
    let mut fraction = 0;
    if bytes.get(mantissa_end) == Some(&b'.') {
        fraction = digits(mantissa_end + 1);
        mantissa_end += 1 + fraction;
    }
    if whole + fraction == 0 {
        return None;
    }
    if matches!(bytes.get(mantissa_end), Some(b'e' | b'E')) {
        let first = mantissa_end + 1 + sign(mantissa_end + 1);
        let count = digits(first.min(bytes.len()));
        if count > 0 {
            return Some((mantissa_end, first + count));
        }
    }
    Some((mantissa_end, mantissa_end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes_round_once() {
        for (text, expected) in [
            ("1", 1.0),
            ("-.5", -0.5),
            ("+3.", 3.0),
            ("100n", 100e-9),
            ("0.1u", 0.1e-6),
            ("3.3p", 3.3e-12),
            ("1T", 1e12),
            ("2g", 2e9),
            ("5f", 5e-15),
            ("7a", 7e-18),
            ("1e3k", 1e6),
            ("1.5E-3", 1.5e-3),
        ] {
            assert_eq!(parse_number(text), Some(expected), "{text}");
        }
    }

    #[test]
    fn m_is_milli_and_meg_is_mega() {
        assert_eq!(parse_number("1M"), Some(1e-3));
        assert_eq!(parse_number("1MEG"), Some(1e6));
        assert_eq!(parse_number("1mil"), Some(25.4e-6));
    }

    #[test]
    fn units_are_ignored() {
        assert_eq!(parse_number("5V"), Some(5.0));
        assert_eq!(parse_number("10uF"), Some(10e-6));
        // The micro sign and the Greek letter mu.
        assert_eq!(parse_number("10\u{b5}F"), Some(10e-6));
        assert_eq!(parse_number("10\u{3bc}F"), Some(10e-6));
        assert_eq!(parse_number("2Hz"), Some(2.0));
        // `e` without digits is a unit, not an exponent.
        assert_eq!(parse_number("1e"), Some(1.0));
    }

    #[test]
    fn malformed_numbers_are_rejected() {
        for text in ["", "k", ".", "-", "1k5", "1..2", "1_000", "nan", "inf", "1e999", "1 2"] {
            assert_eq!(parse_number(text), None, "{text}");
        }
    }
}
