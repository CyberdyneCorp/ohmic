//! Numbers as text, in the formats that ngspice prints.

/// `digits` decimals and an exponent, such as `-1.50000e+00`.
pub(crate) fn scientific(value: f64, digits: usize) -> String {
    if !value.is_finite() {
        return special(value);
    }
    let text = format!("{value:.digits$e}");
    let Some((mantissa, exponent)) = text.split_once('e') else { return text };
    let (sign, size) = match exponent.strip_prefix('-') {
        Some(size) => ('-', size),
        None => ('+', exponent),
    };
    format!("{mantissa}e{sign}{size:0>2}")
}

/// A value in the results of `print`. The sign takes the place of a decimal,
/// so that columns line up.
pub(crate) fn printed(value: f64, digits: usize) -> String {
    scientific(value, if value < 0.0 { digits.saturating_sub(1) } else { digits })
}

/// At most `digits` significant digits, with an exponent only for very large
/// and very small numbers: `0.3`, `1e+20`.
pub(crate) fn general(value: f64, digits: usize) -> String {
    if !value.is_finite() {
        return special(value);
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let digits = digits.max(1);
    let rounded = scientific(value, digits - 1);
    let Some((mantissa, exponent)) = rounded.split_once('e') else { return rounded };
    let power: i32 = exponent.parse().unwrap_or(0);
    if power < -4 || power >= digits as i32 {
        return format!("{}e{exponent}", trim(mantissa));
    }
    let decimals = (digits as i32 - 1 - power).max(0) as usize;
    trim(&format!("{value:.decimals$}")).to_owned()
}

/// Like [`general`], in the capitals of `echo $&x`.
pub(crate) fn echoed(value: f64, digits: usize) -> String {
    general(value, digits).to_uppercase()
}

fn trim(number: &str) -> &str {
    if number.contains('.') { number.trim_end_matches('0').trim_end_matches('.') } else { number }
}

fn special(value: f64) -> String {
    let name = if value.is_nan() { "nan" } else { "inf" };
    if value.is_sign_negative() { format!("-{name}") } else { name.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_as_in_ngspice() {
        assert_eq!(printed(1.0, 6), "1.000000e+00");
        assert_eq!(printed(-1.5, 6), "-1.50000e+00");
        assert_eq!(printed(-0.0, 6), "-0.000000e+00");
        assert_eq!(printed(1.25e-123, 6), "1.250000e-123");
        assert_eq!(printed(f64::NEG_INFINITY, 6), "-inf");
        let echo = |value| echoed(value, 6);
        assert_eq!(echo(0.1 + 0.2), "0.3");
        assert_eq!(echo(1e20), "1E+20");
        assert_eq!(echo(1.234_567_8e-9), "1.23457E-09");
        assert_eq!(echo(std::f64::consts::PI), "3.14159");
        assert_eq!(echo(-0.0001), "-0.0001");
        assert_eq!(echo(999_999.5), "1E+06");
        assert_eq!(echo(100.0), "100");
        assert_eq!(echoed(12_345_678.0, 10), "12345678");
    }
}
