//! The grammar. The first mistake ends the parser, because what follows one is
//! rarely understood.

mod expression;
mod instance;
mod module;
mod nature;
mod statement;

use crate::limits::{NESTING, TREE_DEPTH};
use crate::names::{Name, Names, keyword};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::token::{Lexeme, Sign, Token};
use crate::tree::{Node, NodeId, NodeKind, Tree, Word};

/// Reads natures, disciplines and modules. `tokens` ends with [`Token::End`].
pub(crate) fn parse(tokens: &[Lexeme], names: &Names) -> Checked<Tree> {
    let mut parser = Parser { tokens, at: 0, names, nesting: 0, tree: Tree::default() };
    while parser.token() != Token::End {
        parser.definition()?;
    }
    Ok(parser.tree)
}

struct Parser<'a> {
    tokens: &'a [Lexeme],
    at: usize,
    names: &'a Names,
    nesting: usize,
    tree: Tree,
}

impl Parser<'_> {
    /// The present token.
    fn token(&self) -> Token {
        self.tokens.get(self.at).map_or(Token::End, |lexeme| lexeme.token)
    }

    /// The token after the present one.
    fn second(&self) -> Token {
        self.tokens.get(self.at + 1).map_or(Token::End, |lexeme| lexeme.token)
    }

    fn place(&self) -> Place {
        let last = self.tokens.last().map_or(Place::START, |lexeme| lexeme.place);
        self.tokens.get(self.at).map_or(last, |lexeme| lexeme.place)
    }

    /// The place of the token before the present one.
    fn last_place(&self) -> Place {
        self.at.checked_sub(1).and_then(|at| self.tokens.get(at)).map_or(Place::START, |l| l.place)
    }

    fn advance(&mut self) {
        self.at += 1;
    }

    fn is_sign(&self, sign: Sign) -> bool {
        self.token() == Token::Sign(sign)
    }

    fn is_word(&self, name: Name) -> bool {
        self.token() == Token::Word(name)
    }

    /// Skips `sign` if it is there, and returns whether it was.
    fn accept(&mut self, sign: Sign) -> bool {
        let found = self.is_sign(sign);
        self.at += usize::from(found);
        found
    }

    /// Skips the word if it is there, and returns whether it was.
    fn accept_word(&mut self, name: Name) -> bool {
        let found = self.is_word(name);
        self.at += usize::from(found);
        found
    }

    fn expect(&mut self, sign: Sign) -> Checked<()> {
        if self.accept(sign) { Ok(()) } else { Err(self.expected(&format!("`{}`", sign.text()))) }
    }

    fn expect_word(&mut self, name: Name) -> Checked<()> {
        if self.accept_word(name) {
            Ok(())
        } else {
            Err(self.expected(&format!("`{}`", self.names.text(name))))
        }
    }

    /// An error at the present token.
    fn expected(&self, what: &str) -> Box<Problem> {
        if let Token::Flawed(flaw) = self.token() {
            let (message, help) = flaw.explain();
            let problem = Problem::error(code::BAD_TEXT, self.place(), message);
            return Box::new(match help {
                Some(help) => problem.with_help(help),
                None => problem,
            });
        }
        let found = match self.token() {
            Token::Word(name) | Token::System(name) => format!("`{}`", self.names.text(name)),
            Token::Directive(name) => format!("``{}`", self.names.text(name)),
            Token::Sign(sign) => format!("`{}`", sign.text()),
            Token::Text(_) => "a text".to_owned(),
            Token::Integer(_) | Token::Real(_) => "a number".to_owned(),
            Token::Flawed(_) | Token::LineEnd | Token::End => "the end of the file".to_owned(),
        };
        let message = format!("expected {what}, found {found}");
        Problem::error(code::SYNTAX, self.place(), message).into()
    }

    /// Reads a name that is not reserved.
    fn word(&mut self) -> Checked<Word> {
        match self.token() {
            Token::Word(name) if !Names::is_reserved(name) => {
                let word = Word { name, place: self.place() };
                self.advance();
                Ok(word)
            }
            Token::Word(name) => {
                let message = format!("`{}` is a reserved word", self.names.text(name));
                Err(Problem::error(code::SYNTAX, self.place(), message).into())
            }
            _ => Err(self.expected("a name")),
        }
    }

    /// Reads one or more items with commas in between.
    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Checked<T>) -> Checked<Vec<T>> {
        let mut list = vec![item(self)?];
        while self.accept(Sign::Comma) {
            list.push(item(self)?);
        }
        Ok(list)
    }

    /// Runs `read` one level deeper, and fails if that is too deep.
    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Checked<T>) -> Checked<T> {
        if self.nesting >= NESTING {
            let message = format!("this is nested more than {NESTING} deep");
            return Err(Problem::error(code::TOO_LARGE, self.place(), message).into());
        }
        self.nesting += 1;
        let result = read(self);
        self.nesting -= 1;
        result
    }

    /// Adds an expression whose operands are there already.
    fn node(&mut self, kind: NodeKind, place: Place, operands: &[NodeId]) -> Checked<NodeId> {
        let deepest = operands.iter().map(|id| self.tree.node(*id).depth).max().unwrap_or(0);
        if deepest >= TREE_DEPTH {
            let message = format!("this expression has more than {TREE_DEPTH} operators in a row");
            return Err(Problem::error(code::TOO_LARGE, place, message)
                .with_help("split it with the help of a variable")
                .into());
        }
        self.tree.exprs.push(Node { kind, place, depth: deepest + 1 });
        Ok(NodeId(self.tree.exprs.len() as u32 - 1))
    }

    /// Refuses a part of the language by its name, at the present token.
    fn unsupported<T>(&self, what: &str) -> Checked<T> {
        Err(Problem::unsupported(self.place(), what).into())
    }

    /// One nature, discipline or module.
    fn definition(&mut self) -> Checked<()> {
        self.attributes()?;
        match self.token() {
            Token::Word(keyword::NATURE) => self.nature(),
            Token::Word(keyword::DISCIPLINE) => self.discipline(),
            Token::Word(keyword::MODULE | keyword::MACROMODULE) => self.module(),
            Token::Word(
                name @ (keyword::PARAMSET
                | keyword::PRIMITIVE
                | keyword::CONNECTMODULE
                | keyword::CONNECTRULES),
            ) => self.unsupported(&format!("`{}`", self.names.text(name))),
            _ => Err(self.expected("`module`, `nature` or `discipline`")),
        }
    }
}
