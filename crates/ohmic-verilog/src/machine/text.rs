//! Texts of SystemVerilog, IEEE 1800-2017, 6.16.

use std::sync::Arc;

use super::State;
use super::files::text_of;
use crate::bits::Bits;
use crate::design::{Design, ExprId, Target};
use crate::limits::TEXT;
use crate::number::INTEGER;
use crate::pooled::{NUMBER_WIDTH, Pooled};

impl State {
    /// The characters of a value: a text, or a vector.
    pub(super) fn characters(&mut self, design: &Design, id: ExprId) -> Arc<[u8]> {
        let bits = self.eval(design, id);
        if design.expr(id).is_text {
            return self.pool.text(design, bits.to_u64().unwrap_or(0));
        }
        text_of(&bits).into()
    }

    /// A value as part of what `design` writes, where other bytes than UTF-8 are one character each.
    pub(super) fn readable(bytes: &[u8]) -> String {
        std::str::from_utf8(bytes).map_or_else(
            |_| bytes.iter().copied().map(char::from).collect(),
            std::borrow::ToOwned::to_owned,
        )
    }

    pub(super) fn new_text(&mut self, design: &Design, text: &[u8]) -> Bits {
        self.work += text.len() as u64 / 16;
        if text.len() > TEXT {
            self.fail("a text has at most 1048576 characters", ohmic_veriloga::Place::START);
            return Bits::zero(NUMBER_WIDTH);
        }
        Bits::number(NUMBER_WIDTH, self.pool.enter_text(design, text))
    }

    /// Writes characters into a text or a vector.
    pub(super) fn assign_text(&mut self, design: &Design, target: &Target, text: &[u8]) {
        let bits = if target.is_text {
            self.new_text(design, text)
        } else {
            super::files::bits_of(text, target.width)
        };
        self.assign(design, target, &bits);
    }

    /// The operations whose first operand is a text, or whose result is one.
    pub(super) fn with_texts(
        &mut self,
        design: &Design,
        op: &Pooled,
        operands: &[ExprId],
    ) -> Option<Bits> {
        let number = |state: &mut Self, at: usize| {
            operands.get(at).and_then(|id| {
                let signed = design.expr(*id).signed;
                state.eval(design, *id).to_i64(signed)
            })
        };
        let text = |state: &mut Self, at: usize| {
            operands.get(at).map_or_else(Arc::default, |id| state.characters(design, *id))
        };
        let found = match op {
            Pooled::Characters => text(self, 0).to_vec(),
            Pooled::Join => {
                let mut all = Vec::new();
                for at in 0..operands.len() {
                    all.extend_from_slice(&text(self, at));
                    if all.len() > TEXT {
                        break;
                    }
                }
                all
            }
            Pooled::Repeat => {
                let (part, times) = (text(self, 0), number(self, 1).unwrap_or(0).max(0));
                // One character too many is enough for the message.
                let most = TEXT / part.len().max(1) + 1;
                part.repeat(usize::try_from(times).unwrap_or(most).min(most))
            }
            Pooled::Order(is_same_case) => {
                let (a, b) = (text(self, 0), text(self, 1));
                let order = if *is_same_case {
                    a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
                } else {
                    a.cmp(&b)
                };
                return Some(Bits::number(64, order as i64 as u64).resized(INTEGER, true));
            }
            Pooled::Length => return Some(Bits::number(INTEGER, text(self, 0).len() as u64)),
            Pooled::Between => {
                let own = text(self, 0);
                match (number(self, 1), number(self, 2)) {
                    (Some(from), Some(to)) if 0 <= from && from <= to => own
                        .get(from as usize..usize::try_from(to).ok()?.saturating_add(1))
                        .unwrap_or_default()
                        .to_vec(),
                    _ => Vec::new(),
                }
            }
            Pooled::Upper => text(self, 0).to_ascii_uppercase(),
            Pooled::Lower => text(self, 0).to_ascii_lowercase(),
            Pooled::Whole(base) => {
                let value = whole(&text(self, 0), *base);
                return Some(Bits::number(64, value as u64).resized(INTEGER, true));
            }
            Pooled::Real => return Some(Bits::real(real(&text(self, 0)))),
            Pooled::Format(message) => {
                let text = self.text(design, message);
                return Some(self.new_text(design, text.as_bytes()));
            }
            _ => return None,
        };
        Some(self.new_text(design, &found))
    }
}

/// The number at the start of a text. Underscores do not count.
fn whole(text: &[u8], base: u32) -> i64 {
    let (is_negative, digits) = match text {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, text),
    };
    let mut value = 0_i64;
    for code in digits.iter().filter(|code| **code != b'_') {
        let Some(digit) = char::from(*code).to_digit(base) else { break };
        value = value.wrapping_mul(i64::from(base)).wrapping_add(i64::from(digit));
    }
    if is_negative { value.wrapping_neg() } else { value }
}

fn real(text: &[u8]) -> f64 {
    let text: String =
        text.iter().map(|code| char::from(*code)).filter(|code| *code != '_').collect();
    let fits = |c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E');
    let end = text.find(|c: char| !fits(c)).unwrap_or(text.len());
    // The longest beginning that is a number.
    (1..=end.min(400)).rev().find_map(|end| text[..end].parse().ok()).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_end_at_the_first_other_character() {
        assert_eq!(whole(b"-12_3ns", 10), -123);
        assert_eq!((whole(b"ffg", 16), whole(b"102", 2), whole(b"x", 10)), (255, 2, 0));
        assert_eq!(
            (real(b"1.5e3V"), real(b"-.5"), real(b"2e+"), real(b"volt")),
            (1500.0, -0.5, 2.0, 0.0)
        );
    }
}
