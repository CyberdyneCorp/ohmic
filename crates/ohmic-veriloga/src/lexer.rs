//! Splits the text of a file into tokens.

use ohmic_base::{SourceId, Span};

use crate::names::Names;
use crate::source::Place;
use crate::token::{Flaw, Lexeme, SIGNS, SYSTEM_SIGNS, Sign, Token};

/// Splits `text`. The text must be shorter than 4 GiB.
pub(crate) fn split(text: &str, source: SourceId, names: &mut Names) -> Vec<Lexeme> {
    split_as(false, text, source, names)
}

/// The same, perhaps with the signs and numbers that only SystemVerilog has.
pub(crate) fn split_as(
    is_system: bool,
    text: &str,
    source: SourceId,
    names: &mut Names,
) -> Vec<Lexeme> {
    let mut lexer = Lexer { text, at: 0, first: true, names, is_system };
    let mut out = Vec::new();
    loop {
        let comment = lexer.skip_blanks();
        let start = lexer.at;
        let first = lexer.first;
        let token = match comment {
            Some(open) => {
                let span = Span::new(source, open as u32, open as u32 + 2);
                out.push(Lexeme {
                    token: Token::Flawed(Flaw::OpenComment),
                    place: Place::new(span),
                    first,
                });
                return out;
            }
            None => lexer.token(),
        };
        let Some(token) = token else { return out };
        lexer.first = false;
        let span = Span::new(source, start as u32, lexer.at as u32);
        out.push(Lexeme { token, place: Place::new(span), first });
    }
}

struct Lexer<'a> {
    text: &'a str,
    at: usize,
    /// Whether no token of the present line was seen yet.
    first: bool,
    names: &'a mut Names,
    is_system: bool,
}

const fn is_letter(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

const fn continues_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn peek(&self, ahead: usize) -> u8 {
        self.text.as_bytes().get(self.at + ahead).copied().unwrap_or(0)
    }

    /// Skips spaces, line ends and comments. Returns the start of a comment that
    /// is never closed.
    fn skip_blanks(&mut self) -> Option<usize> {
        loop {
            match self.peek(0) {
                b'\n' => {
                    self.first = true;
                    self.at += 1;
                }
                b' ' | b'\t' | b'\r' | 0x0c => self.at += 1,
                b'\\' if self.continuation().is_some() => {
                    self.at += self.continuation().unwrap_or(1);
                }
                b'/' if self.peek(1) == b'/' => self.skip_line_comment(),
                b'/' if self.peek(1) == b'*' => {
                    let Some(length) = self.rest()[2..].find("*/") else { return Some(self.at) };
                    self.at += length + 4;
                }
                _ => return None,
            }
        }
    }

    /// The bytes of a backslash with the line end after it, which joins two lines.
    /// Blanks in between are easily overlooked, so they are allowed.
    fn continuation(&self) -> Option<usize> {
        let after = self.rest().strip_prefix('\\')?;
        let blanks = after.len() - after.trim_start_matches([' ', '\t', '\r']).len();
        after[blanks..].starts_with('\n').then_some(blanks + 2)
    }

    /// Skips to the end of the line, but not over a backslash at its end: the next
    /// line then still belongs to the text of a macro.
    fn skip_line_comment(&mut self) {
        let rest = self.rest();
        let line = rest.find('\n').map_or(rest, |end| &rest[..end]);
        let visible = line.trim_end();
        let joined = visible.ends_with('\\') && line.len() < rest.len();
        self.at += if joined { visible.len() - 1 } else { line.len() };
    }

    fn token(&mut self) -> Option<Token> {
        let byte = *self.text.as_bytes().get(self.at)?;
        Some(match byte {
            _ if is_letter(byte) => Token::Word(self.word(0)),
            b'$' if is_letter(self.peek(1)) => Token::System(self.word(0)),
            b'`' if is_letter(self.peek(1)) => {
                self.at += 1;
                Token::Directive(self.word(0))
            }
            b'`' if self.is_system && self.peek(1) == b'"' => {
                self.at += 2;
                Token::Flawed(Flaw::Stringify)
            }
            b'\\' if self.peek(1).is_ascii_graphic() => self.escaped_word(),
            b'"' => self.string(),
            b'0'..=b'9' => self.number(),
            b'.' if self.peek(1).is_ascii_digit() => self.number(),
            b'\'' if self.base(0).is_some() => self.based_number(None),
            b'\'' if self.is_system && self.is_fill() => {
                self.at += 2;
                Token::Flawed(Flaw::UnknownBits)
            }
            _ => self.sign(),
        })
    }

    fn word(&mut self, skipped: usize) -> crate::names::Name {
        let start = self.at + skipped;
        self.at = start + 1;
        while continues_word(self.peek(0)) {
            self.at += 1;
        }
        self.names.enter(&self.text[start..self.at])
    }

    /// `\name` up to the next blank, with any characters.
    fn escaped_word(&mut self) -> Token {
        let rest = &self.rest()[1..];
        let length = rest.find(|c: char| !c.is_ascii_graphic()).unwrap_or(rest.len());
        self.at += 1 + length;
        Token::Word(self.names.enter(&rest[..length]))
    }

    /// Whether `'0`, `'1`, `'x` or `'z` stands here, which fills all bits.
    fn is_fill(&self) -> bool {
        matches!(self.peek(1), b'0' | b'1' | b'x' | b'X' | b'z' | b'Z')
            && !continues_word(self.peek(2))
    }

    fn sign(&mut self) -> Token {
        let rest = self.rest();
        if self.is_system
            && let Some(at) = SYSTEM_SIGNS.iter().position(|text| rest.starts_with(text))
        {
            self.at += SYSTEM_SIGNS[at].len();
            return Token::Sign(Sign::System(at as u8));
        }
        if let Some((text, sign)) = SIGNS.iter().find(|(text, _)| rest.starts_with(text)) {
            self.at += text.len();
            return Token::Sign(*sign);
        }
        self.at += rest.chars().next().map_or(1, char::len_utf8);
        Token::Flawed(Flaw::Character)
    }

    fn string(&mut self) -> Token {
        let mut text = String::new();
        let mut rest = self.rest()[1..].chars();
        loop {
            match rest.next() {
                Some('"') => break,
                Some('\\') => match rest.next() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some('\n') => {}
                    Some(digit @ '0'..='7') => {
                        let mut code = u32::from(digit) - 48;
                        for _ in 0..2 {
                            let next = rest.clone().next().and_then(|c| c.to_digit(8));
                            let Some(digit) = next else { break };
                            code = code * 8 + digit;
                            rest.next();
                        }
                        text.push(char::from_u32(code).unwrap_or(' '));
                    }
                    Some(other) => text.push(other),
                    None => {}
                },
                Some('\n') | None => {
                    // The rest of the line is lost, but the next one may be fine.
                    let rest = self.rest();
                    self.at += rest.find('\n').unwrap_or(rest.len());
                    return Token::Flawed(Flaw::OpenString);
                }
                Some(other) => text.push(other),
            }
        }
        self.at = self.text.len() - rest.as_str().len();
        Token::Text(self.names.enter(&text))
    }

    /// Skips digits and underscores.
    fn digits(&mut self) {
        while matches!(self.peek(0), b'0'..=b'9' | b'_') {
            self.at += 1;
        }
    }

    fn number(&mut self) -> Token {
        let start = self.at;
        self.digits();
        if self.peek(0) == b'.' {
            self.at += 1;
            self.digits();
        }
        let whole = self.at;
        let is_whole = !self.text[start..whole].contains('.');
        let mut scale = 1.0;
        if matches!(self.peek(0), b'e' | b'E') {
            self.at += 1 + usize::from(matches!(self.peek(1), b'+' | b'-'));
            if !self.peek(0).is_ascii_digit() {
                return Token::Flawed(Flaw::Exponent);
            }
            self.digits();
        } else if let Some(factor) =
            scale_factor(self.peek(0)).filter(|_| !continues_word(self.peek(1)))
        {
            scale = factor;
            self.at += 1;
        }
        if continues_word(self.peek(0)) {
            self.word(0);
            return Token::Flawed(Flaw::NumberSuffix);
        }
        if is_whole && self.at == whole {
            return self.whole_number(start);
        }
        let mantissa = if scale == 1.0 { self.at } else { whole };
        let text = self.text[start..mantissa].replace('_', "");
        // Rust reads `1.`, `.5` and `1.e3` as well. Nothing else can be left here.
        text.parse().map_or(Token::Flawed(Flaw::Digits), |value: f64| scaled(value, &text, scale))
    }

    /// A number without point, or the size in front of a based number.
    fn whole_number(&mut self, start: usize) -> Token {
        let value: Option<u32> = self.text[start..self.at].replace('_', "").parse().ok();
        let rest = self.rest();
        let blanks = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        if self.base(blanks).is_some() {
            self.at += blanks;
            return self.based_number(value.filter(|size| *size > 0).or(Some(0)));
        }
        match value.and_then(|value| i32::try_from(value).ok()) {
            Some(value) => Token::Integer(value),
            None => Token::Flawed(Flaw::IntegerRange),
        }
    }

    /// Whether `'h` or the like stands `ahead` bytes from here: its length and radix.
    fn base(&self, ahead: usize) -> Option<(usize, u32)> {
        let is_signed = matches!(self.peek(ahead + 1), b's' | b'S');
        let letter = ahead + 1 + usize::from(is_signed);
        let radix = match self.peek(letter) {
            b'b' | b'B' => 2,
            b'o' | b'O' => 8,
            b'd' | b'D' => 10,
            b'h' | b'H' => 16,
            _ => return None,
        };
        (self.peek(ahead) == b'\'').then_some((letter + 1 - ahead, radix))
    }

    /// `'hff`, with a number of bits in front if `size` is given.
    fn based_number(&mut self, size: Option<u32>) -> Token {
        let Some((length, radix)) = self.base(0) else { return self.sign() };
        let is_signed = length == 3;
        self.at += length;
        while matches!(self.peek(0), b' ' | b'\t') {
            self.at += 1;
        }
        let start = self.at;
        while self.peek(0).is_ascii_alphanumeric() || matches!(self.peek(0), b'_' | b'?') {
            self.at += 1;
        }
        let digits = self.text[start..self.at].replace('_', "");
        let Ok(value) = u64::from_str_radix(&digits, radix) else {
            let unknown = digits.contains(['x', 'X', 'z', 'Z', '?']);
            return Token::Flawed(if unknown { Flaw::UnknownBits } else { Flaw::Digits });
        };
        let bits = match size {
            Some(bits @ 1..=32) => bits,
            Some(_) => return Token::Flawed(Flaw::IntegerRange),
            None => 32,
        };
        let value = if size.is_some() { value & ((1 << bits) - 1) } else { value };
        let Ok(value) = u32::try_from(value) else { return Token::Flawed(Flaw::IntegerRange) };
        if is_signed {
            // The highest bit of the given size is the sign.
            let unused = 32 - bits;
            return Token::Integer((value << unused).cast_signed() >> unused);
        }
        i32::try_from(value).map_or(Token::Flawed(Flaw::IntegerRange), Token::Integer)
    }
}

const fn scale_factor(letter: u8) -> Option<f64> {
    Some(match letter {
        b'T' => 1e12,
        b'G' => 1e9,
        b'M' => 1e6,
        b'K' | b'k' => 1e3,
        b'm' => 1e-3,
        b'u' => 1e-6,
        b'n' => 1e-9,
        b'p' => 1e-12,
        b'f' => 1e-15,
        b'a' => 1e-18,
        _ => return None,
    })
}

/// Applies a scale factor so that `1.5u` is the same number as `1.5e-6`.
fn scaled(value: f64, text: &str, scale: f64) -> Token {
    let exponent = scale.log10().round() as i32;
    let joined = if exponent == 0 { None } else { format!("{text}e{exponent}").parse().ok() };
    Token::Real(joined.unwrap_or(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> (Vec<Token>, Names) {
        let mut names = Names::new();
        let lexemes = split(text, SourceId(0), &mut names);
        (lexemes.into_iter().map(|lexeme| lexeme.token).collect(), names)
    }

    #[test]
    fn numbers_have_the_values_of_the_standard() {
        let cases = [
            ("0.1e-0", 0.1),
            ("236.123_763_e-12", 236.123_763e-12),
            ("1.3u", 1.3e-6),
            ("7k", 7e3),
            ("2T", 2e12),
            ("23E10", 23e10),
            ("1.", 1.0),
            (".5", 0.5),
            ("1.e-3", 1e-3),
        ];
        for (text, value) in cases {
            assert_eq!(tokens(text).0, [Token::Real(value)], "{text}");
        }
        let cases = [
            ("27_195_000", 27_195_000),
            ("'h 837FF", 0x837ff),
            ("'o7460", 0o7460),
            ("4'b1001", 9),
            ("4 'shf", -1),
            ("16'b0011_0101_0001_1111", 0x351f),
            ("4'hff", 15),
        ];
        for (text, value) in cases {
            assert_eq!(tokens(text).0, [Token::Integer(value)], "{text}");
        }
    }

    #[test]
    fn flawed_text_is_kept_as_such() {
        let cases = [
            ("4af", Flaw::NumberSuffix),
            ("1e+", Flaw::Exponent),
            ("3000000000", Flaw::IntegerRange),
            ("3'b01x", Flaw::UnknownBits),
            ("'b12", Flaw::Digits),
            ("\"open", Flaw::OpenString),
            ("é", Flaw::Character),
            ("/* a", Flaw::OpenComment),
        ];
        for (text, flaw) in cases {
            assert_eq!(tokens(text).0[0], Token::Flawed(flaw), "{text}");
        }
    }

    #[test]
    fn signs_take_as_many_characters_as_they_can() {
        let signs = |text: &str| -> Vec<Token> {
            tokens(text).0.into_iter().filter(|token| !matches!(token, Token::Word(_))).collect()
        };
        assert_eq!(
            signs("<+<<<~^ (*x*) '{"),
            [
                Sign::Contribute,
                Sign::ShiftLeftSigned,
                Sign::Xnor,
                Sign::OpenAttribute,
                Sign::CloseAttribute,
                Sign::OpenList
            ]
            .map(Token::Sign)
        );
        assert!(SIGNS.iter().all(|(text, sign)| *sign == Sign::Xnor || sign.text() == *text));
    }

    #[test]
    fn systemverilog_has_more_signs() {
        let texts = |is_system: bool, text: &str| -> Vec<String> {
            let mut names = Names::new();
            let lexemes = split_as(is_system, text, SourceId(0), &mut names);
            let text = |lexeme: &Lexeme| match lexeme.token {
                Token::Sign(sign) => sign.text().to_owned(),
                other => format!("{other:?}"),
            };
            lexemes.iter().map(text).collect()
        };
        assert_eq!(
            texts(true, "<<<= ->> -> ++ ::* .*) '( '{ (*) =="),
            ["<<<=", "->>", "->", "++", "::", "*", ".*", ")", "'(", "'{", "(*", ")", "=="]
        );
        assert_eq!(texts(false, "-> ++ +="), ["-", ">", "+", "+", "+", "="]);
        assert_eq!(texts(true, "'x"), ["Flawed(UnknownBits)"]);
        assert_eq!(texts(false, "'x")[0], "Flawed(Character)");
    }

    #[test]
    fn strings_and_escaped_words_lose_their_marks() {
        let (found, names) = tokens(r#""a\"\n\101%d" \a+b c"#);
        let texts: Vec<_> = found
            .iter()
            .map(|token| match token {
                Token::Text(name) | Token::Word(name) => names.text(*name),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(texts, ["a\"\nA%d", "a+b", "c"]);
    }

    #[test]
    fn a_backslash_joins_lines_even_after_a_comment() {
        let mut names = Names::new();
        let text = "a \\  \nb // c \\\nd\ne";
        let firsts: Vec<_> =
            split(text, SourceId(0), &mut names).iter().map(|lexeme| lexeme.first).collect();
        assert_eq!(firsts, [true, false, false, true]);
    }
}
