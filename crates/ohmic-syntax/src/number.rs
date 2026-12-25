//! Numbers as they appear in netlists.

/// Parses a SPICE number like [`ohmic_base::parse_number`], and also reads the
/// micro sign as the suffix `u`.
///
/// Without this, `10µF` would count `µF` as a unit and be off by a factor of
/// a million.
///
/// ```
/// assert_eq!(ohmic_syntax::parse_number("10µF"), Some(10e-6));
/// ```
#[must_use]
pub fn parse_number(text: &str) -> Option<f64> {
    if text.is_ascii() {
        return ohmic_base::parse_number(text);
    }
    // U+00B5 is the micro sign and U+03BC the Greek letter; editors type both.
    ohmic_base::parse_number(&text.replace(['\u{b5}', '\u{3bc}'], "u"))
}
