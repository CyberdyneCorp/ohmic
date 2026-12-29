//! Texts with values. Where the standard says little, the texts are those of Icarus Verilog.

use super::State;
use crate::bits::{Bit, Bits, Limb};
use crate::design::{Design, Format, Message, Piece, Shown, Style, TimeFormat};
use crate::open;

impl State {
    pub(super) fn text(&mut self, design: &Design, message: &Message) -> String {
        let mut text = String::new();
        for piece in &message.pieces {
            match piece {
                Piece::Text(part) => text.push_str(part),
                Piece::Value(shown, format) => {
                    let part = match shown.clone() {
                        Shown::Text(id) => {
                            let text = Self::readable(&self.characters(design, id));
                            pad(&text, format.width.unwrap_or(0), *format, ' ')
                        }
                        Shown::Pattern(id, data) => {
                            let bits = self.eval(design, id);
                            let text = self.as_pattern(design, &data, &bits);
                            pad(&text, format.width.unwrap_or(0), *format, ' ')
                        }
                        Shown::Vector(id) => {
                            let bits = self.eval(design, id);
                            self.shown(&bits, design.precision, design.expr(id).signed, *format)
                        }
                        Shown::Strength(signal, bit) => {
                            let text = self.seen(design, signal, bit).to_string();
                            pad(&text, format.width.unwrap_or(0), *format, ' ')
                        }
                        Shown::Real(id) => {
                            let value = self.eval(design, id).to_real();
                            match (format.style, &self.time_format) {
                                (Style::Time(unit), Some(shape)) => {
                                    let steps = (value * unit as f64).round().max(0.0);
                                    in_unit(steps as u128, design.precision, shape, *format)
                                }
                                _ => real(value, *format),
                            }
                        }
                    };
                    text.push_str(&part);
                }
            }
        }
        text
    }

    fn shown(&self, bits: &Bits, precision: i32, signed: bool, format: Format) -> String {
        let (Style::Time(unit), Some(shape)) = (format.style, &self.time_format) else {
            return vector(bits, signed, format);
        };
        match bits.to_u64() {
            Some(value) => in_unit(u128::from(value) * u128::from(unit), precision, shape, format),
            None => pad("x", format.width.unwrap_or(shape.width), format, ' '),
        }
    }
}

/// A number of steps of the precision as `$timeformat` wants it.
fn in_unit(steps: u128, precision: i32, shape: &TimeFormat, format: Format) -> String {
    let power = shape.unit - precision - shape.digits as i32;
    let mut text = if power > 0 {
        let step = 10_u128.pow(power.unsigned_abs().min(38));
        ((steps + step / 2) / step).to_string()
    } else {
        let zeros = if steps == 0 { 0 } else { power.unsigned_abs() as usize };
        format!("{steps}{}", "0".repeat(zeros))
    };
    if shape.digits > 0 {
        text = format!("{text:0>width$}", width = shape.digits + 1);
        text.insert(text.len() - shape.digits, '.');
    }
    pad(&format!("{text}{}", shape.suffix), format.width.unwrap_or(shape.width), format, ' ')
}

fn vector(bits: &Bits, signed: bool, format: Format) -> String {
    let digits =
        |each: u32| (0..bits.width().div_ceil(each)).rev().map(move |at| digit(bits, at, each));
    let text: String = match format.style {
        Style::Binary => digits(1).collect(),
        Style::Octal => digits(3).collect(),
        Style::Hexadecimal => digits(4).collect(),
        Style::Decimal => decimal(bits, signed),
        Style::Time(unit) => return time(bits, unit, format),
        Style::Character => {
            let code = bits.extract(0, 8).to_u64().unwrap_or(0);
            return char::from(code as u8).to_string();
        }
        Style::Text => return characters(bits, format),
        Style::Real(_) => return real(bits.to_f64(signed).unwrap_or(0.0), format),
    };
    let width = format.width.unwrap_or(if format.style == Style::Decimal {
        decimal_width(bits.width(), signed)
    } else {
        0
    });
    if format.width == Some(0) && format.style != Style::Decimal {
        let short = text.trim_start_matches('0');
        return if short.is_empty() { "0".to_owned() } else { short.to_owned() };
    }
    pad(&text, width, format, if format.fills_with_zeros { '0' } else { ' ' })
}

fn pad(text: &str, width: usize, format: Format, fill: char) -> String {
    let missing = width.saturating_sub(text.chars().count());
    if format.is_left {
        return format!("{text}{}", " ".repeat(missing));
    }
    let fill: String = std::iter::repeat_n(fill, missing).collect();
    match text.strip_prefix('-').filter(|_| fill.starts_with('0')) {
        Some(digits) => format!("-{fill}{digits}"),
        None => format!("{fill}{text}"),
    }
}

/// A whole number without blanks.
pub(super) fn plain(bits: &Bits, signed: bool) -> String {
    decimal(bits, signed)
}

pub(super) fn plain_real(value: f64) -> String {
    real(value, Format::plain(Style::Real(' ')))
}

/// The digits of a word in a file for `$readmemh`.
pub(super) fn digits(bits: &Bits, style: Style) -> String {
    vector(bits, false, Format::plain(style))
}

/// One digit of a base of `each` bits: small letters when all its bits are unknown, capital ones
/// when only some are.
fn digit(bits: &Bits, at: u32, each: u32) -> char {
    let count = each.min(bits.width() - at * each);
    let part = bits.extract(at * each, count);
    if let Some(value) = part.to_u64() {
        return char::from_digit(value as u32, 16).unwrap_or('?');
    }
    unknown_letter(&part)
}

fn unknown_letter(bits: &Bits) -> char {
    let count = |bit: Bit| (0..bits.width()).filter(|at| bits.bit(*at) == bit).count();
    let (unknown, open) = (count(Bit::Unknown), count(Bit::Open));
    let width = bits.width() as usize;
    match (unknown, open) {
        (all, _) if all == width => 'x',
        (_, all) if all == width => 'z',
        (0, _) => 'Z',
        _ => 'X',
    }
}

fn decimal(bits: &Bits, signed: bool) -> String {
    if !bits.is_known() {
        return unknown_letter(bits).to_string();
    }
    if signed && bits.is_negative() {
        return format!("-{}", decimal(&bits.negated(), false));
    }
    if let Some(value) = bits.to_u64() {
        return value.to_string();
    }
    // Nine digits at a time, from the lowest.
    let mut limbs: Vec<u64> = bits.iter().map(|limb: Limb| limb.value).collect();
    let mut parts = Vec::new();
    while limbs.iter().any(|limb| *limb != 0) {
        let mut rest = 0_u128;
        for limb in limbs.iter_mut().rev() {
            let value = rest << 64 | u128::from(*limb);
            *limb = (value / 1_000_000_000) as u64;
            rest = value % 1_000_000_000;
        }
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        parts.push(rest);
    }
    let mut text = parts.pop().unwrap_or(0).to_string();
    for part in parts.iter().rev() {
        text.push_str(&format!("{part:09}"));
    }
    text
}

/// The characters of the greatest number of so many bits.
fn decimal_width(width: u32, signed: bool) -> usize {
    if width == 1 {
        return 1;
    }
    let bits = if signed { width - 1 } else { width };
    let digits = (f64::from(bits) * 2_f64.log10()).floor() as usize + 1;
    digits + usize::from(signed)
}

fn characters(bits: &Bits, format: Format) -> String {
    let count = bits.width().div_ceil(8);
    let codes = (0..count).rev().map(|at| bits.extract(at * 8, 8).to_u64().unwrap_or(0) as u8);
    let mut bytes = Vec::new();
    for code in codes {
        match code {
            0 if !bytes.trim_ascii_start().is_empty() || format.width != Some(0) => {
                bytes.push(b' ')
            }
            0 => {}
            code => bytes.push(code),
        }
    }
    // The texts of the source are in UTF-8. Other bytes stand for one character each.
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|other| other.as_bytes().iter().copied().map(char::from).collect());
    pad(&text, format.width.unwrap_or(0), format, ' ')
}

/// `%t` shows the time in steps of the precision.
fn time(bits: &Bits, unit: u64, format: Format) -> String {
    let wide = bits.resized(bits.width().max(64) + 64, false);
    let steps = wide.times(&Bits::number(wide.width(), unit));
    pad(&decimal(&steps, false), format.width.unwrap_or(20), format, ' ')
}

fn real(value: f64, format: Format) -> String {
    let digits = format.digits.unwrap_or(6);
    let text = match format.style {
        _ if open::is_open(value) => "z".to_owned(),
        _ if open::is_unknown(value) => "x".to_owned(),
        Style::Real('e') => exponential(value, digits),
        Style::Real('f') => format!("{value:.digits$}"),
        Style::Real('g') => general(value, digits.max(1), true),
        // Without a format.
        Style::Real(_) => general(value, 6, false),
        Style::Time(unit) => {
            let steps = format!("{:.0}", (value * unit as f64).round());
            return pad(&steps, format.width.unwrap_or(20), format, ' ');
        }
        // Other formats show the nearest whole number.
        _ => format!("{:.0}", value.round()),
    };
    let fills = format.fills_with_zeros && value.is_finite();
    pad(&text, format.width.unwrap_or(0), format, if fills { '0' } else { ' ' })
}

/// Like C: the exponent has a sign and two digits at least.
fn exponential(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$e}");
    let Some((mantissa, exponent)) = text.split_once('e') else { return text };
    let (sign, exponent) = exponent.strip_prefix('-').map_or(('+', exponent), |rest| ('-', rest));
    format!("{mantissa}e{sign}{exponent:0>2}")
}

/// `%g`: whichever form is shorter, perhaps without zeros at the end.
fn general(value: f64, digits: usize, is_short: bool) -> String {
    let text = exponential(value, digits - 1);
    let exponent = text.split_once('e').and_then(|(_, exponent)| exponent.parse::<i32>().ok());
    let short = |text: &str| {
        if is_short && text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text.to_owned()
        }
    };
    match exponent {
        Some(exponent) if (-4..digits as i32).contains(&exponent) => {
            short(&format!("{value:.*}", (digits as i32 - 1 - exponent) as usize))
        }
        _ => match text.split_once('e') {
            Some((mantissa, exponent)) => format!("{}e{exponent}", short(mantissa)),
            None => text,
        },
    }
}
