//! Expressions.

use super::Parser;
use crate::names::{Names, keyword};
use crate::problem::Checked;
use crate::token::{Sign, Token};
use crate::tree::{Attribute, NodeId, NodeKind, Word};

/// How strongly an operator binds, from table 4-3 of the standard. A larger number
/// binds more strongly.
const fn strength(sign: Sign) -> Option<u8> {
    Some(match sign {
        Sign::OrOr => 1,
        Sign::AndAnd => 2,
        Sign::Or => 3,
        Sign::Xor | Sign::Xnor => 4,
        Sign::And => 5,
        Sign::Equal | Sign::NotEqual | Sign::Same | Sign::NotSame => 6,
        Sign::Less | Sign::LessEqual | Sign::Greater | Sign::GreaterEqual => 7,
        Sign::ShiftLeft | Sign::ShiftRight | Sign::ShiftLeftSigned | Sign::ShiftRightSigned => 8,
        Sign::Plus | Sign::Minus => 9,
        Sign::Star | Sign::Slash | Sign::Percent => 10,
        Sign::Power => 11,
        _ => return None,
    })
}

impl Parser<'_> {
    /// An expression, `a ? b : c` included.
    pub(super) fn expression(&mut self) -> Checked<NodeId> {
        self.nested(|parser| {
            let condition = parser.operation(1)?;
            if !parser.accept(Sign::Question) {
                return Ok(condition);
            }
            let yes = parser.expression()?;
            parser.expect(Sign::Colon)?;
            let no = parser.expression()?;
            let place = parser.tree.node(condition).place.to(parser.last_place());
            parser.node(NodeKind::Choice(condition, yes, no), place, &[condition, yes, no])
        })
    }

    /// Operators that bind at least as strongly as `weakest`. All group from left
    /// to right.
    fn operation(&mut self, weakest: u8) -> Checked<NodeId> {
        let mut left = self.unary()?;
        while let Token::Sign(sign) = self.token() {
            let Some(strength) = strength(sign).filter(|strength| *strength >= weakest) else {
                break;
            };
            self.advance();
            let right = self.operation(strength + 1)?;
            let place = self.tree.node(left).place.to(self.last_place());
            left = self.node(NodeKind::Binary(sign, left, right), place, &[left, right])?;
        }
        Ok(left)
    }

    fn unary(&mut self) -> Checked<NodeId> {
        let Token::Sign(sign) = self.token() else { return self.operand() };
        match sign {
            Sign::Plus | Sign::Minus | Sign::Not | Sign::Tilde => {
                let place = self.place();
                self.advance();
                let value = self.nested(Self::unary)?;
                self.node(NodeKind::Unary(sign, value), place.to(self.last_place()), &[value])
            }
            Sign::And | Sign::Nand | Sign::Or | Sign::Nor | Sign::Xor | Sign::Xnor => {
                self.unsupported(&format!("`{}` as an operator on all bits", sign.text()))
            }
            _ => self.operand(),
        }
    }

    pub(super) fn operand(&mut self) -> Checked<NodeId> {
        let place = self.place();
        let leaf = match self.token() {
            Token::Integer(value) => NodeKind::Integer(value),
            Token::Real(value) => NodeKind::Real(value),
            Token::Text(text) => NodeKind::Text(text),
            Token::System(name) => {
                self.advance();
                return self.system(Word { name, place });
            }
            Token::Word(name) if !Names::is_reserved(name) => return self.named(),
            Token::Sign(Sign::OpenParen) => {
                self.advance();
                let inner = self.expression()?;
                self.expect(Sign::CloseParen)?;
                return Ok(inner);
            }
            Token::Sign(Sign::OpenList | Sign::OpenBrace) => {
                self.advance();
                let list = self.list(Self::expression)?;
                self.expect(Sign::CloseBrace)?;
                let place = place.to(self.last_place());
                return self.node(NodeKind::List(list.clone()), place, &list);
            }
            _ => return Err(self.expected("an expression")),
        };
        self.advance();
        self.node(leaf, place, &[])
    }

    fn system(&mut self, name: Word) -> Checked<NodeId> {
        let arguments = if self.accept(Sign::OpenParen) { self.arguments()? } else { Vec::new() };
        let operands: Vec<_> = arguments.iter().flatten().copied().collect();
        let place = name.place.to(self.last_place());
        self.node(NodeKind::System(name, arguments), place, &operands)
    }

    /// A name, and what makes more of it: `a.b`, `a[b]`, `a(b)` or `a(<b>)`.
    fn named(&mut self) -> Checked<NodeId> {
        let word = self.word()?;
        if self.accept(Sign::Dot) {
            let member = self.word()?;
            let place = word.place.to(member.place);
            return self.node(NodeKind::Member, place, &[]);
        }
        if self.accept(Sign::OpenBracket) {
            let index = self.expression()?;
            self.expect(Sign::CloseBracket)?;
            if self.is_sign(Sign::OpenBracket) {
                return self.unsupported("an array with several dimensions");
            }
            let place = word.place.to(self.last_place());
            return self.node(NodeKind::Item(word, index), place, &[index]);
        }
        if !self.accept(Sign::OpenParen) {
            return self.node(NodeKind::Name(word.name), word.place, &[]);
        }
        if self.accept(Sign::Less) {
            let port = self.word()?;
            self.expect(Sign::Greater)?;
            self.expect(Sign::CloseParen)?;
            let place = word.place.to(self.last_place());
            return self.node(NodeKind::PortFlow(word, port), place, &[]);
        }
        let arguments = self.arguments()?;
        let operands: Vec<_> = arguments.iter().flatten().copied().collect();
        let place = word.place.to(self.last_place());
        self.node(NodeKind::Call(word, arguments), place, &operands)
    }

    /// Arguments up to the closing parenthesis. The opening one was read.
    fn arguments(&mut self) -> Checked<Vec<Option<NodeId>>> {
        if self.accept(Sign::CloseParen) {
            return Ok(Vec::new());
        }
        let list = self.list(|parser| {
            if parser.is_sign(Sign::Comma) || parser.is_sign(Sign::CloseParen) {
                Ok(None)
            } else {
                parser.expression().map(Some)
            }
        })?;
        self.expect(Sign::CloseParen)?;
        Ok(list)
    }

    /// Any number of `(* name = value, ... *)`.
    pub(super) fn attributes(&mut self) -> Checked<Vec<Attribute>> {
        let mut all = Vec::new();
        while self.accept(Sign::OpenAttribute) {
            all.append(&mut self.list(|parser| {
                let name = match parser.token() {
                    // Attributes have a name space of their own.
                    Token::Word(name) => Word { name, place: parser.place() },
                    _ => return Err(parser.expected("the name of an attribute")),
                };
                parser.advance();
                let value =
                    if parser.accept(Sign::Assign) { Some(parser.expression()?) } else { None };
                Ok(Attribute { name, value })
            })?);
            self.expect(Sign::CloseAttribute)?;
        }
        Ok(all)
    }

    /// `[a:b]` if there is one.
    pub(super) fn range(&mut self) -> Checked<Option<(NodeId, NodeId)>> {
        if !self.accept(Sign::OpenBracket) {
            return Ok(None);
        }
        let first = self.expression()?;
        self.expect(Sign::Colon)?;
        let last = self.expression()?;
        self.expect(Sign::CloseBracket)?;
        if self.is_sign(Sign::OpenBracket) {
            return self.unsupported("an array with several dimensions");
        }
        Ok(Some((first, last)))
    }

    /// Whether `inf` or a sign and `inf` follow, which is skipped then.
    pub(super) fn infinity(&mut self) -> Option<bool> {
        let is_negative = self.is_sign(Sign::Minus);
        let has_sign = is_negative || self.is_sign(Sign::Plus);
        let word = if has_sign { self.second() } else { self.token() };
        if word != Token::Word(keyword::INF) {
            return None;
        }
        self.at += 1 + usize::from(has_sign);
        Some(is_negative)
    }
}
