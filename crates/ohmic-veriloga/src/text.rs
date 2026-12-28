//! Tokens for a compiler of digital Verilog, which shares the preprocessor.
//!
//! Numbers stay as they are written, because digital ones have more forms than those of
//! a model: any width, and bits that are `x` or `z`.

use std::sync::Arc;

use crate::names::Names;
use crate::preprocess::{Language, Preprocessor};
use crate::problem::{Checked, Problem, code};
use crate::source::{Place, SourceFiles, Sources};
use crate::token::{Flaw, Lexeme, Token as Inner};
use crate::{Failure, Options};

/// What a token is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An identifier or keyword.
    Word(Arc<str>),
    /// An identifier written with a backslash, which is never a keyword.
    Escaped(Arc<str>),
    /// A name with its dollar sign.
    System(Arc<str>),
    /// A directive that is left to the compiler, without its accent grave. What belongs to it follows,
    /// up to [`Kind::LineEnd`].
    Directive(Arc<str>),
    /// The end of a directive.
    LineEnd,
    /// A number as it is written.
    Number(String),
    /// A string without its quotes.
    Text(Arc<str>),
    /// Punctuation or an operator.
    Sign(&'static str),
    /// Nothing more follows.
    End,
}

/// A word, number or sign.
#[derive(Clone, Debug)]
pub struct Token {
    /// What it is.
    pub kind: Kind,
    /// Where it stands.
    pub place: Place,
}

/// The tokens of a file, with [`Kind::End`] at the end.
#[derive(Clone, Debug)]
pub struct Text {
    /// The tokens after the preprocessor.
    pub tokens: Vec<Token>,
    /// The texts that they come from.
    pub sources: Sources,
    /// What the preprocessor warns about.
    pub warnings: Vec<Problem>,
}

/// Reads a file with digital Verilog and everything that it includes.
pub fn read(
    name: &str,
    text: &str,
    files: &dyn SourceFiles,
    options: &Options,
) -> Result<Text, Box<Failure>> {
    read_as(Language::Digital, (name, text), files, options)
}

/// The same for Verilog-AMS, with analog and digital parts.
pub fn read_mixed(
    name: &str,
    text: &str,
    files: &dyn SourceFiles,
    options: &Options,
) -> Result<Text, Box<Failure>> {
    read_as(Language::Mixed, (name, text), files, options)
}

/// The same for SystemVerilog.
pub fn read_system(
    name: &str,
    text: &str,
    files: &dyn SourceFiles,
    options: &Options,
) -> Result<Text, Box<Failure>> {
    read_as(Language::System, (name, text), files, options)
}

fn read_as(
    language: Language,
    (name, text): (&str, &str),
    files: &dyn SourceFiles,
    options: &Options,
) -> Result<Text, Box<Failure>> {
    let mut names = Names::new();
    let mut sources = Sources::default();
    let mut warnings = Vec::new();
    let preprocessor = Preprocessor::new(files, options, &mut names, &mut sources, &mut warnings)
        .reading(language);
    let tokens = preprocessor.run(name, text, &options.defines).and_then(|lexemes| {
        let tokens = lexemes.iter().map(|lexeme| token(lexeme, &names, &sources));
        tokens.collect::<Checked<Vec<Token>>>()
    });
    match tokens {
        Ok(tokens) => Ok(Text { tokens, sources, warnings }),
        Err(problem) => {
            warnings.push(*problem);
            Err(Box::new(Failure { problems: warnings, sources }))
        }
    }
}

fn token(lexeme: &Lexeme, names: &Names, sources: &Sources) -> Checked<Token> {
    let place = lexeme.place;
    let written = || {
        let (start, end) = (place.span.start as usize, place.span.end as usize);
        sources.file(place.span).and_then(|file| file.text.get(start..end)).unwrap_or("")
    };
    let kind = match lexeme.token {
        Inner::Word(name) if written().starts_with('\\') => Kind::Escaped(names.shared(name)),
        Inner::Word(name) => Kind::Word(names.shared(name)),
        Inner::System(name) => Kind::System(names.shared(name)),
        Inner::Directive(name) => Kind::Directive(names.shared(name)),
        Inner::LineEnd => Kind::LineEnd,
        Inner::Text(name) => Kind::Text(names.shared(name)),
        Inner::Sign(sign) => Kind::Sign(sign.text()),
        Inner::Flawed(
            flaw @ (Flaw::Character | Flaw::OpenComment | Flaw::OpenString | Flaw::Stringify),
        ) => {
            let (message, help) = flaw.explain();
            let problem = Problem::error(code::BAD_TEXT, place, message);
            return Err(Box::new(match help {
                Some(help) => problem.with_help(help),
                None => problem,
            }));
        }
        // `__LINE__ stands for a number that is not in the text.
        Inner::Integer(value) if written().starts_with('`') => Kind::Number(value.to_string()),
        Inner::Integer(_) | Inner::Real(_) | Inner::Flawed(_) => Kind::Number(written().to_owned()),
        Inner::End => Kind::End,
    };
    Ok(Token { kind, place })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoFiles;

    fn kinds(text: &str) -> Vec<Kind> {
        let text = read("a.v", text, &NoFiles, &Options::default()).unwrap();
        text.tokens.into_iter().map(|token| token.kind).collect()
    }

    #[test]
    fn numbers_keep_their_form() {
        let numbers = ["8'hx?", "4 'b10z1", "'d7", "12345678901", "1.5e3", "128'hffff_ffff_ffff"];
        for number in numbers {
            assert_eq!(kinds(number), [Kind::Number(number.to_owned()), Kind::End]);
        }
    }

    #[test]
    fn directives_for_the_compiler_have_an_end() {
        let word = |text: &str| Kind::Word(text.into());
        assert_eq!(
            kinds("`define M a\n`timescale 1ns / 1ps\n`M \\begin "),
            [
                Kind::Directive("timescale".into()),
                Kind::Number("1ns".to_owned()),
                Kind::Sign("/"),
                Kind::Number("1ps".to_owned()),
                Kind::LineEnd,
                word("a"),
                Kind::Escaped("begin".into()),
                Kind::End
            ]
        );
    }

    #[test]
    fn macros_of_systemverilog_join_words_and_have_usual_arguments() {
        let text = "`define REG(name, w = 8) logic [w-1:0] name``_q, name``2;\n`REG(a)\n`REG(b, 4)";
        let text = read_system("a.sv", text, &NoFiles, &Options::default()).unwrap();
        let words = text.tokens.iter().filter_map(|token| match &token.kind {
            Kind::Word(text) => Some(text.to_string()),
            Kind::Number(text) => Some(text.clone()),
            _ => None,
        });
        let words: Vec<String> = words.collect();
        assert_eq!(words.join(" "), "logic 8 1 0 a_q a2 logic 4 1 0 b_q b2");
    }

    #[test]
    fn a_macro_of_the_analog_standard_does_not_exist() {
        let text = "`ifdef __VAMS_ENABLE__\na\n`endif\n`ifdef __OHMIC__\nb\n`endif";
        assert_eq!(kinds(text), [Kind::Word("b".into()), Kind::End]);
    }

    #[test]
    fn a_flawed_text_is_an_error() {
        let failure = read("a.v", "a \"open", &NoFiles, &Options::default()).unwrap_err();
        assert!(failure.to_string().contains("this text is not closed on its line"));
    }
}
