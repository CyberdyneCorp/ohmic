//! Engineering notation for people.

/// Prefixes from atto to tera, one for every three powers of ten.
const PREFIXES: [&str; 11] = ["a", "f", "p", "n", "µ", "m", "", "k", "M", "G", "T"];

/// The power of ten of the first entry of [`PREFIXES`].
const FIRST_POWER: i32 = -18;

/// A unit and whether prefixes such as `m` go in front of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    /// Takes prefixes, such as volts.
    Scaled(&'static str),
    /// Written out in full, such as decibels.
    Plain(&'static str),
}

/// The prefix for a power of ten that is a multiple of three.
pub(crate) fn prefix(power: i32) -> Option<&'static str> {
    let index = usize::try_from((power - FIRST_POWER).div_euclid(3)).ok()?;
    PREFIXES.get(index).copied()
}

/// The power of ten of the leading digit once `value` is rounded to `digits`
/// significant digits. It is 0 for zero.
fn power(value: f64, digits: usize) -> i32 {
    let text = format!("{value:.*e}", digits.saturating_sub(1));
    text.split_once('e').and_then(|(_, power)| power.parse().ok()).unwrap_or(0)
}

/// The largest multiple of three not above the power of ten of `value`.
pub(crate) fn engineering_power(value: f64) -> i32 {
    power(value, 12).div_euclid(3) * 3
}

/// Writes `value` with `digits` significant digits and a prefix: `4.70k`.
/// Values outside the prefixes use an exponent.
pub(crate) fn engineering(value: f64, digits: usize) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    let leading = power(value, digits);
    let group = leading.div_euclid(3) * 3;
    let Some(prefix) = prefix(group) else {
        return format!("{value:.*e}", digits.saturating_sub(1));
    };
    let decimals = (digits as i32 - 1 - (leading - group)).max(0) as usize;
    format!("{:.decimals$}{prefix}", scale(value, group))
}

/// `value / 10^power`, avoiding an inexact reciprocal power.
pub(crate) fn scale(value: f64, power: i32) -> f64 {
    if power < 0 { value * 10f64.powi(-power) } else { value / 10f64.powi(power) }
}

/// Writes `value` with its unit: `4.70 kHz`, `-3.01 dB`.
pub(crate) fn with_unit(value: f64, digits: usize, unit: Unit) -> String {
    match unit {
        Unit::Plain(name) if value.is_finite() => {
            let decimals = (digits as i32 - 1 - power(value, digits)).clamp(0, 6) as usize;
            format!("{value:.decimals$} {name}")
        }
        Unit::Plain(name) | Unit::Scaled(name) => {
            let text = engineering(value, digits);
            match text.find(|c: char| c.is_alphabetic() && c != 'e') {
                Some(at) if value.is_finite() => {
                    format!("{} {}{name}", &text[..at], &text[at..])
                }
                _ if name.is_empty() => text,
                _ => format!("{text} {name}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engineering_picks_the_prefix_after_rounding() {
        for (value, expected) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1.00"),
            (999.6, "1.00k"),
            (999.4, "999"),
            (-0.012_34, "-12.3m"),
            (4.7e3, "4.70k"),
            (1e6, "1.00M"),
            (3.3e-12, "3.30p"),
            (2e-15, "2.00f"),
            (1e-18, "1.00a"),
            (1e12, "1.00T"),
            (1e-21, "1.00e-21"),
            (1e15, "1.00e15"),
            (f64::NAN, "NaN"),
            (f64::NEG_INFINITY, "-inf"),
        ] {
            assert_eq!(engineering(value, 3), expected, "{value}");
        }
    }

    #[test]
    fn units_follow_the_prefix() {
        assert_eq!(with_unit(1.5e-3, 4, Unit::Scaled("V")), "1.500 mV");
        assert_eq!(with_unit(5.0, 3, Unit::Scaled("V")), "5.00 V");
        assert_eq!(with_unit(0.0, 3, Unit::Scaled("A")), "0 A");
        assert_eq!(with_unit(1e-21, 3, Unit::Scaled("A")), "1.00e-21 A");
        assert_eq!(with_unit(4700.0, 3, Unit::Scaled("")), "4.70 k");
        assert_eq!(with_unit(-3.0103, 4, Unit::Plain("dB")), "-3.010 dB");
        assert_eq!(with_unit(-180.0, 4, Unit::Plain("°")), "-180.0 °");
        assert_eq!(with_unit(f64::NAN, 4, Unit::Scaled("V")), "NaN V");
    }
}
