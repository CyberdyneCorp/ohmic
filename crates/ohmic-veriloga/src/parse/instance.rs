//! Modules that a module places inside itself.

use super::Parser;
use crate::names::keyword;
use crate::problem::Checked;
use crate::token::{Sign, Token};
use crate::tree::{Instance, Instances, Item, Links, NodeId, Word};

impl Parser<'_> {
    /// `#(parameters) name (ports), ...;` after the name of the module.
    pub(super) fn instances(&mut self, module: Word) -> Checked<Instances> {
        let parameters = if self.accept(Sign::Hash) {
            self.expect(Sign::OpenParen)?;
            self.links(Self::expression)?
        } else {
            Links::Ordered(Vec::new())
        };
        let list = self.list(|parser| {
            let name = parser.word()?;
            if parser.is_sign(Sign::OpenBracket) {
                return parser.unsupported("an array of modules");
            }
            parser.expect(Sign::OpenParen)?;
            Ok(Instance { name, ports: parser.links(Self::connection)? })
        })?;
        self.expect(Sign::Semicolon)?;
        Ok(Instances { module, parameters, list })
    }

    /// Whether `name [3:0] (` follows, which no declaration has.
    pub(super) fn is_array_of_modules(&self) -> bool {
        let rest = self.tokens.get(self.at + 1..).unwrap_or_default().iter();
        let mut signs = rest.map(|lexeme| lexeme.token).skip_while(|token| {
            !matches!(token, Token::Sign(Sign::CloseBracket | Sign::Semicolon) | Token::End)
        });
        self.second() == Token::Sign(Sign::OpenBracket)
            && signs.next() == Some(Token::Sign(Sign::CloseBracket))
            && signs.next() == Some(Token::Sign(Sign::OpenParen))
    }

    /// The name of a node that a port is connected to.
    fn connection(&mut self) -> Checked<Word> {
        if self.is_sign(Sign::OpenBrace) {
            return self.unsupported("a vector of nodes");
        }
        let word = self.word()?;
        self.no_vector()?;
        Ok(word)
    }

    /// `a, , b)` or `.x(a), .y())` up to the closing parenthesis.
    fn links<T>(&mut self, mut value: impl FnMut(&mut Self) -> Checked<T>) -> Checked<Links<T>> {
        if self.accept(Sign::CloseParen) {
            return Ok(Links::Ordered(Vec::new()));
        }
        let links = if self.is_sign(Sign::Dot) {
            Links::Named(self.list(|parser| {
                parser.expect(Sign::Dot)?;
                if let Token::System(name) = parser.token() {
                    let what = format!("`{}` of a module inside a module", parser.names.text(name));
                    return parser.unsupported(&what);
                }
                let name = parser.word()?;
                parser.expect(Sign::OpenParen)?;
                let given =
                    if parser.is_sign(Sign::CloseParen) { None } else { Some(value(parser)?) };
                parser.expect(Sign::CloseParen)?;
                Ok((name, given))
            })?)
        } else {
            Links::Ordered(self.list(|parser| {
                if parser.is_sign(Sign::Comma) || parser.is_sign(Sign::CloseParen) {
                    return Ok(None);
                }
                value(parser).map(Some)
            })?)
        };
        self.expect(Sign::CloseParen)?;
        Ok(links)
    }

    /// `defparam a.b = 1, a.c.d = 2;`
    pub(super) fn overrides(&mut self) -> Checked<Item> {
        self.expect_word(keyword::DEFPARAM)?;
        let list: Vec<(Vec<Word>, NodeId)> = self.list(|parser| {
            let mut path = vec![parser.word()?];
            parser.expect(Sign::Dot)?;
            path.push(parser.word()?);
            while parser.accept(Sign::Dot) {
                path.push(parser.word()?);
            }
            parser.expect(Sign::Assign)?;
            Ok((path, parser.expression()?))
        })?;
        self.expect(Sign::Semicolon)?;
        Ok(Item::Overrides(list))
    }
}
