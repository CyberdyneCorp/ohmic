//! Numbers as they are written.

use crate::bits::{Bit, Bits};
use crate::limits::WIDEST;

/// The value of a number in the text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Literal {
    Vector {
        bits: Bits,
        signed: bool,
        /// Whether its width was written.
        sized: bool,
    },
    Real(f64),
}

/// The width of a number that has none.
pub(crate) const INTEGER: u32 = 32;

/// Reads a number. The error says what is wrong with it.
pub(crate) fn parse(text: &str) -> Result<Literal, String> {
    let text: String = text.chars().filter(|letter| *letter != '_').collect();
    match text.split_once('\'') {
        Some((size, digits)) => based(size.trim(), digits),
        None if text.contains(['.', 'e', 'E']) => real(&text),
        None => {
            let bits = decimal(&text)?;
            // A large one gets room to calculate with it, as in Icarus Verilog.
            let width = if bits.width() <= INTEGER { INTEGER } else { bits.width().max(64) };
            let bits = bits.resized(width, false);
            Ok(Literal::Vector { bits, signed: true, sized: false })
        }
    }
}

fn real(text: &str) -> Result<Literal, String> {
    let value = text.parse().ok().filter(|value: &f64| value.is_finite());
    value.map(Literal::Real).ok_or_else(|| format!("`{text}` is not a number"))
}

/// The bits of a decimal number, with a 0 before the first 1.
fn decimal(text: &str) -> Result<Bits, String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("`{text}` is not a number"));
    }
    // A digit needs less than 4 bits.
    if text.len() > 1000 {
        return Err("this number has more than 1000 digits".to_owned());
    }
    let width = text.len() as u32 * 4 + 1;
    let ten = Bits::number(width, 10);
    let value = text.bytes().fold(Bits::zero(width), |value, byte| {
        value.times(&ten).plus(&Bits::number(width, u64::from(byte - b'0')), false)
    });
    let used = (0..width).rev().find(|&index| value.bit(index) == Bit::One).unwrap_or(0);
    Ok(value.resized(used + 2, false))
}

fn based(size: &str, digits: &str) -> Result<Literal, String> {
    let width = match size {
        "" => None,
        size => Some(
            size.parse()
                .ok()
                .filter(|width| (1..=WIDEST).contains(width))
                .ok_or_else(|| format!("a number has 1 to {WIDEST} bits, not `{size}`"))?,
        ),
    };
    let (signed, digits) = match digits.strip_prefix(['s', 'S']) {
        Some(digits) => (true, digits),
        None => (false, digits),
    };
    let mut letters = digits.chars();
    let base = letters.next().map(|base| base.to_ascii_lowercase());
    let digits = letters.as_str().trim();
    let each = match base {
        Some('b') => 1,
        Some('o') => 3,
        Some('h') => 4,
        Some('d') => return based_decimal(width, signed, digits),
        _ => return Err("the base of a number is `b`, `o`, `d` or `h`".to_owned()),
    };
    if digits.is_empty() || digits.len() > WIDEST as usize {
        return Err("the digits do not fit the base of this number".to_owned());
    }
    let own = digits.len() as u32 * each;
    let mut bits = Bits::zero(own);
    let mut highest = Bit::Zero;
    for (index, letter) in digits.chars().rev().enumerate() {
        let start = index as u32 * each;
        let special = special(letter);
        let digit = letter.to_digit(1 << each);
        if special.is_none() && digit.is_none() {
            return Err("the digits do not fit the base of this number".to_owned());
        }
        for bit in 0..each {
            let is_one = digit.is_some_and(|digit| digit >> bit & 1 == 1);
            let own = if is_one { Bit::One } else { Bit::Zero };
            bits.set_bit(start + bit, special.unwrap_or(own));
        }
        highest = special.unwrap_or(Bit::Zero);
    }
    Ok(Literal::Vector { bits: fitted(&bits, highest, width), signed, sized: width.is_some() })
}

const fn special(letter: char) -> Option<Bit> {
    match letter {
        'x' | 'X' => Some(Bit::Unknown),
        'z' | 'Z' | '?' => Some(Bit::Open),
        _ => None,
    }
}

/// A number whose highest digit is `x` or `z` goes on with it.
fn fitted(bits: &Bits, highest: Bit, width: Option<u32>) -> Bits {
    let width = width.unwrap_or(bits.width().max(INTEGER));
    bits.resized(width, matches!(highest, Bit::Unknown | Bit::Open))
}

fn based_decimal(width: Option<u32>, signed: bool, digits: &str) -> Result<Literal, String> {
    let mut letters = digits.chars();
    let bits = match (letters.next().and_then(special), letters.next()) {
        (Some(bit), None) => {
            let mut bits = Bits::zero(1);
            bits.set_bit(0, bit);
            fitted(&bits, bit, width)
        }
        _ => fitted(&decimal(digits)?, Bit::Zero, width),
    };
    Ok(Literal::Vector { bits, signed, sized: width.is_some() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The width and the bits of a number, the lowest 8 of them.
    fn show(text: &str) -> String {
        match parse(text) {
            Ok(Literal::Vector { bits, signed, sized }) => {
                let letter = |index| match bits.bit(index) {
                    Bit::Zero => '0',
                    Bit::One => '1',
                    Bit::Unknown => 'x',
                    Bit::Open => 'z',
                };
                let low: String = (0..bits.width().min(8)).rev().map(letter).collect();
                let mark = |is: bool, mark| if is { mark } else { "" };
                format!("{}{}{} {low}", bits.width(), mark(signed, "s"), mark(sized, "!"))
            }
            Ok(Literal::Real(value)) => value.to_string(),
            Err(message) => message,
        }
    }

    #[test]
    fn numbers_have_a_width_a_sign_and_four_states() {
        for (text, expected) in [
            ("27_195", "32s 00111011"),
            ("4'b1x0z", "4! 1x0z"),
            ("8'hx", "8! xxxxxxxx"),
            ("8 'hzf", "8! zzzz1111"),
            ("8'h?", "8! zzzzzzzz"),
            ("6'o7", "6! 000111"),
            ("4'hff", "4! 1111"),
            ("'d 9", "32 00001001"),
            ("4'sd15", "4s! 1111"),
            ("5'dx", "5! xxxxx"),
            ("4294967296", "64s 00000000"),
            ("1.5e3", "1500"),
        ] {
            assert_eq!(show(text), expected, "{text}");
        }
        for text in ["0'b1", "4'b12", "4'h", "5'd1x", "1n", "8'q1", "1.5u", "99999999'b1"] {
            assert!(parse(text).is_err(), "{text}");
        }
    }
}
