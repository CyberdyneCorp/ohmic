//! Statements of analog blocks and functions.

use super::Parser;
use crate::names::keyword;
use crate::problem::Checked;
use crate::source::Place;
use crate::token::{Sign, Token};
use crate::tree::{Arm, Block, NodeId, NodeKind, Statement, StatementKind};

impl Parser<'_> {
    pub(super) fn statement(&mut self) -> Checked<Statement> {
        self.nested(|parser| {
            parser.attributes()?;
            let place = parser.place();
            let kind = parser.statement_kind()?;
            Ok(Statement { kind, place: place.to(parser.last_place()) })
        })
    }

    fn statement_kind(&mut self) -> Checked<StatementKind> {
        match self.token() {
            Token::Sign(Sign::Semicolon) => {
                self.advance();
                Ok(StatementKind::Empty)
            }
            Token::Sign(Sign::At) => self.event(),
            Token::System(_) => {
                let task = self.expression()?;
                self.expect(Sign::Semicolon)?;
                Ok(StatementKind::Task(task))
            }
            Token::Word(keyword::BEGIN) => self.block(),
            Token::Word(keyword::IF) => self.conditional(),
            Token::Word(keyword::CASE) => self.case(),
            Token::Word(keyword::WHILE) => {
                self.advance();
                let condition = self.in_parentheses()?;
                Ok(StatementKind::While(condition, Box::new(self.statement()?)))
            }
            Token::Word(keyword::REPEAT) => {
                self.advance();
                let count = self.in_parentheses()?;
                Ok(StatementKind::Repeat(count, Box::new(self.statement()?)))
            }
            Token::Word(keyword::FOR) => self.for_loop(),
            Token::Word(
                name @ (keyword::CASEX
                | keyword::CASEZ
                | keyword::DISABLE
                | keyword::FOREVER
                | keyword::GENERATE),
            ) => self.unsupported(&format!("`{}`", self.names.text(name))),
            _ => {
                let kind = self.assignment()?;
                self.expect(Sign::Semicolon)?;
                Ok(kind)
            }
        }
    }

    fn in_parentheses(&mut self) -> Checked<NodeId> {
        self.expect(Sign::OpenParen)?;
        let inner = self.expression()?;
        self.expect(Sign::CloseParen)?;
        Ok(inner)
    }

    /// `x = ...`, `I(a) <+ ...` or `V(a) : ... == ...` without the semicolon.
    fn assignment(&mut self) -> Checked<StatementKind> {
        if !matches!(self.token(), Token::Word(_)) {
            return Err(self.expected("a statement"));
        }
        let target = self.operand()?;
        let is_access =
            matches!(self.tree.node(target).kind, NodeKind::Call(..) | NodeKind::PortFlow(..));
        if is_access && self.accept(Sign::Contribute) {
            return Ok(StatementKind::Contribute(target, self.expression()?));
        }
        if is_access && self.accept(Sign::Colon) {
            return Ok(StatementKind::Indirect(target, self.expression()?));
        }
        if is_access {
            return Err(self.expected("`<+`"));
        }
        self.expect(Sign::Assign)?;
        Ok(StatementKind::Assign(target, self.expression()?))
    }

    fn block(&mut self) -> Checked<StatementKind> {
        self.expect_word(keyword::BEGIN)?;
        let name = if self.accept(Sign::Colon) { Some(self.word()?) } else { None };
        let items = self.local_items()?;
        let mut body = Vec::new();
        while !self.accept_word(keyword::END) {
            if self.token() == Token::End {
                return Err(self.expected("`end`"));
            }
            body.push(self.statement()?);
        }
        Ok(StatementKind::Block(Block { name, items, body }))
    }

    fn conditional(&mut self) -> Checked<StatementKind> {
        self.expect_word(keyword::IF)?;
        let condition = self.in_parentheses()?;
        let yes = Box::new(self.statement()?);
        let no =
            if self.accept_word(keyword::ELSE) { Some(Box::new(self.statement()?)) } else { None };
        Ok(StatementKind::If(condition, yes, no))
    }

    fn case(&mut self) -> Checked<StatementKind> {
        self.expect_word(keyword::CASE)?;
        let selector = self.in_parentheses()?;
        let mut arms = Vec::new();
        while !self.accept_word(keyword::ENDCASE) {
            let place: Place = self.place();
            let labels = if self.accept_word(keyword::DEFAULT) {
                self.accept(Sign::Colon);
                Vec::new()
            } else {
                let labels = self.list(Self::expression)?;
                self.expect(Sign::Colon)?;
                labels
            };
            arms.push(Arm { labels, place, body: self.statement()? });
        }
        Ok(StatementKind::Case(selector, arms))
    }

    fn for_loop(&mut self) -> Checked<StatementKind> {
        self.expect_word(keyword::FOR)?;
        self.expect(Sign::OpenParen)?;
        let start = self.part_of_for()?;
        self.expect(Sign::Semicolon)?;
        let condition = self.expression()?;
        self.expect(Sign::Semicolon)?;
        let step = self.part_of_for()?;
        self.expect(Sign::CloseParen)?;
        let body = Box::new(self.statement()?);
        Ok(StatementKind::For(start, condition, step, body))
    }

    fn part_of_for(&mut self) -> Checked<Box<Statement>> {
        let place = self.place();
        let kind = self.assignment()?;
        Ok(Box::new(Statement { kind, place: place.to(self.last_place()) }))
    }

    /// `@(event or event) statement`
    fn event(&mut self) -> Checked<StatementKind> {
        self.expect(Sign::At)?;
        self.expect(Sign::OpenParen)?;
        let mut events = vec![self.expression()?];
        while self.accept_word(keyword::OR) || self.accept(Sign::Comma) {
            events.push(self.expression()?);
        }
        self.expect(Sign::CloseParen)?;
        Ok(StatementKind::Event(events, Box::new(self.statement()?)))
    }
}
