//! The analog half of a module with analog and digital parts, which another compiler has
//! written out as tokens. `ohmic-verilog/MIXED.md` describes how the halves work together.

use std::collections::HashSet;
use std::sync::Arc;

use ohmic_base::{Severity, SourceId};

use crate::lexer::split;
use crate::names::Names;
use crate::problem::Problem;
use crate::source::Sources;
use crate::text::{Kind, Token as Outer};
use crate::token::{Lexeme, SIGNS, Token};
use crate::{Failure, Library, Limits, check, parse};

/// The event that a number from the digital half has changed: this and the number in
/// parentheses. No text can have a name with a blank.
pub const CHANGE: &str = "a change of";

/// The same for `absdelta`, which is for digital code only, so that no analog block can have it.
pub const MOVED: &str = "a move of";

/// A module inside of the module begins: this, its name and a semicolon. Statements up to the
/// next one of these have unnamed branches of their own. `%m` in a text writes the name after
/// that of the element, up to ` #`, behind which a number may keep equal names apart.
pub const PART: &str = "a part";

/// The variables that both halves use.
#[derive(Clone, Debug, Default)]
pub struct Border {
    /// Those that the digital half sets.
    pub outside: HashSet<String>,
    /// Those that it reads. They keep their value from point to point.
    pub shared: HashSet<String>,
    /// Those that count events for it. They begin anew at each point of a sweep, as it does.
    pub counters: HashSet<String>,
}

/// Stands for a number with unknown bits in a variable from [`Border::outside`].
pub const UNKNOWN: f64 = f64::MAX;

/// Compiles tokens that end with [`Kind::End`]. `sources` has the texts that they come from.
pub fn compile_tokens(
    tokens: &[Outer],
    border: &Border,
    limits: &Limits,
    sources: Sources,
) -> Result<Library, Box<Failure>> {
    let mut names = Names::new();
    let mut problems: Vec<Problem> = Vec::new();
    let lexemes: Vec<Lexeme> = tokens.iter().map(|token| lexeme(token, &mut names)).collect();
    let mut modules = match parse::parse(&lexemes, &names) {
        Ok(tree) => check::check(tree, &mut names, limits, border, &mut problems),
        Err(problem) => {
            problems.push(*problem);
            Vec::new()
        }
    };
    if problems.iter().any(|problem| problem.severity == Severity::Error) {
        return Err(Box::new(Failure { problems, sources }));
    }
    let shared = Arc::new(sources.clone());
    modules.iter_mut().for_each(|module| module.sources = Some(Arc::clone(&shared)));
    Ok(Library { modules, warnings: problems, sources })
}

fn lexeme(token: &Outer, names: &mut Names) -> Lexeme {
    let known = |text: &str| SIGNS.iter().find(|(sign, _)| *sign == text).map(|(_, sign)| *sign);
    let kind = match &token.kind {
        Kind::Word(text) | Kind::Escaped(text) => Token::Word(names.enter(text)),
        Kind::System(text) => Token::System(names.enter(text)),
        Kind::Directive(text) => Token::Directive(names.enter(text)),
        Kind::LineEnd => Token::LineEnd,
        Kind::Text(text) => Token::Text(names.enter(text)),
        Kind::Number(text) => {
            split(text, SourceId(0), names).first().map_or(Token::End, |first| first.token)
        }
        Kind::Sign(text) => known(text).map_or(Token::End, Token::Sign),
        Kind::End => Token::End,
    };
    Lexeme { token: kind, place: token.place, first: false }
}
