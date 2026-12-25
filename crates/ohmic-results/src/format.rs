//! Numbers with engineering suffixes, for people to read.

/// Suffixes for powers of a thousand from 1e-18 to 1e12, as SPICE writes them.
const SPICE: [&str; 11] = ["a", "f", "p", "n", "u", "m", "", "k", "Meg", "G", "T"];
/// The same powers as SI prefixes in front of a unit.
const SI: [&str; 11] = ["a", "f", "p", "n", "\u{b5}", "m", "", "k", "M", "G", "T"];
/// Power of ten of the first suffix.
const LOWEST: i32 = -18;

/// Writes `value` with at most `digits` significant digits and a SPICE suffix,
/// such as `4.7k`, `100n` or `10Meg`. Values outside the range of the suffixes
/// use an exponent, so a nonzero value never prints as 0. Reading the text
/// back with [`ohmic_base::parse_number`] gives the rounded value.
///
/// ```
/// use ohmic_results::engineering;
/// assert_eq!(engineering(4700.0, 4), "4.7k");
/// assert_eq!(engineering(1e-7, 4), "100n");
/// assert_eq!(engineering(2.5e-30, 4), "2.5e-30");
/// ```
#[must_use]
pub fn engineering(value: f64, digits: usize) -> String {
    let (number, suffix) = scaled(value, digits, &SPICE);
    number + suffix
}

/// Writes `value` with a space, an SI prefix and `unit`, such as `3.3 mV`.
/// An empty unit gives the same text as [`engineering`].
///
/// ```
/// use ohmic_results::engineering_with_unit;
/// assert_eq!(engineering_with_unit(0.0033, 4, "V"), "3.3 mV");
/// assert_eq!(engineering_with_unit(1e6, 4, "Hz"), "1 MHz");
/// ```
#[must_use]
pub fn engineering_with_unit(value: f64, digits: usize, unit: &str) -> String {
    if unit.is_empty() {
        return engineering(value, digits);
    }
    let (number, prefix) = scaled(value, digits, &SI);
    format!("{number} {prefix}{unit}")
}

/// Splits `value` into its rounded digits and a suffix.
fn scaled(value: f64, digits: usize, suffixes: &[&'static str; 11]) -> (String, &'static str) {
    if value == 0.0 {
        return ("0".to_owned(), "");
    }
    if !value.is_finite() {
        return (value.to_string(), "");
    }
    // Rounding in decimal first means 999.96 becomes 1k and never 1000.
    let digits = digits.clamp(1, 17);
    let text = format!("{:.*e}", digits - 1, value.abs());
    let sign = if value < 0.0 { "-" } else { "" };
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');

    let group = exponent.div_euclid(3);
    let suffix = usize::try_from(group - LOWEST / 3).ok().and_then(|at| suffixes.get(at));
    let Some(suffix) = suffix else {
        return (format!("{sign}{}e{exponent}", place_point(digits, 1)), "");
    };
    let whole = if exponent.rem_euclid(3) == 0 { 1 } else { exponent.rem_euclid(3) as usize + 1 };
    (format!("{sign}{}", place_point(digits, whole)), suffix)
}

/// Puts a decimal point after `whole` digits, adding zeros when there are fewer.
fn place_point(digits: &str, whole: usize) -> String {
    if digits.len() <= whole {
        return format!("{digits:0<whole$}");
    }
    let (integer, fraction) = digits.split_at(whole);
    format!("{integer}.{fraction}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ohmic_base::parse_number;
    use proptest::prelude::*;

    #[test]
    fn suffixes_cover_every_group() {
        for (value, expected) in [
            (1.0, "1"),
            (-1.0, "-1"),
            (12.0, "12"),
            (120.0, "120"),
            (4700.0, "4.7k"),
            (1e6, "1Meg"),
            (2.2e9, "2.2G"),
            (1e12, "1T"),
            (999e12, "999T"),
            (1e15, "1e15"),
            (0.1, "100m"),
            (1e-5, "10u"),
            (1e-7, "100n"),
            (3.3e-12, "3.3p"),
            (1e-15, "1f"),
            (1e-18, "1a"),
            (1e-19, "1e-19"),
            (f64::from_bits(1), "4.941e-324"),
            (f64::MAX, "1.798e308"),
            (-0.0, "0"),
            (f64::INFINITY, "inf"),
            (f64::NAN, "NaN"),
        ] {
            assert_eq!(engineering(value, 4), expected, "{value:e}");
        }
    }

    #[test]
    fn rounding_carries_into_the_next_suffix() {
        assert_eq!(engineering(999.96, 4), "1k");
        assert_eq!(engineering(999.94, 4), "999.9");
        assert_eq!(engineering(1234.5, 2), "1.2k");
        assert_eq!(engineering(123_456.0, 1), "100k");
        assert_eq!(engineering(9.99e14, 1), "1e15");
    }

    #[test]
    fn units_take_si_prefixes() {
        assert_eq!(engineering_with_unit(0.0, 4, "V"), "0 V");
        assert_eq!(engineering_with_unit(1e-6, 4, "A"), "1 \u{b5}A");
        assert_eq!(engineering_with_unit(1e-21, 4, "A"), "1e-21 A");
        assert_eq!(engineering_with_unit(5e6, 4, ""), "5Meg");
    }

    proptest! {
        #[test]
        fn text_reads_back_as_the_rounded_value(value in any::<f64>(), digits in 1usize..=17) {
            prop_assume!(value.is_finite());
            let rounded: f64 = format!("{value:.*e}", digits - 1).parse().unwrap();
            prop_assume!(rounded.is_finite());
            let text = engineering(value, digits);
            prop_assert_eq!(parse_number(&text), Some(rounded), "{}", &text);
            prop_assert_eq!(text == "0", value == 0.0);
        }
    }
}
