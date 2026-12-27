//! Natures and disciplines.

use super::Parser;
use crate::names::keyword;
use crate::problem::Checked;
use crate::token::{Sign, Token};
use crate::tree::{Discipline, Nature};

impl Parser<'_> {
    /// `nature Name; units = "V"; ... endnature`. Old models leave out the first
    /// semicolon.
    pub(super) fn nature(&mut self) -> Checked<()> {
        self.expect_word(keyword::NATURE)?;
        let name = self.word()?;
        let base = if self.accept(Sign::Colon) { Some(self.word()?) } else { None };
        self.accept(Sign::Semicolon);
        let mut entries = Vec::new();
        while !self.accept_word(keyword::ENDNATURE) {
            let entry = self.word()?;
            self.expect(Sign::Assign)?;
            entries.push((entry, self.expression()?));
            self.expect(Sign::Semicolon)?;
        }
        self.tree.natures.push(Nature { name, base, entries });
        Ok(())
    }

    /// `discipline name; potential Voltage; ... enddiscipline`
    pub(super) fn discipline(&mut self) -> Checked<()> {
        self.expect_word(keyword::DISCIPLINE)?;
        let name = self.word()?;
        self.accept(Sign::Semicolon);
        let mut made = Discipline { name, potential: None, flow: None, is_discrete: false };
        while !self.accept_word(keyword::ENDDISCIPLINE) {
            let entry = self.token();
            if self.second() == Token::Sign(Sign::Dot) {
                return self.unsupported("changing a nature inside a discipline");
            }
            self.advance();
            match entry {
                Token::Word(keyword::POTENTIAL) => made.potential = Some(self.word()?),
                Token::Word(keyword::FLOW) => made.flow = Some(self.word()?),
                Token::Word(keyword::DOMAIN) => {
                    made.is_discrete = self.accept_word(keyword::DISCRETE);
                    if !made.is_discrete {
                        self.expect_word(keyword::CONTINUOUS)?;
                    }
                }
                _ => {
                    self.at -= 1;
                    return Err(self.expected("`potential`, `flow` or `domain`"));
                }
            }
            self.expect(Sign::Semicolon)?;
        }
        self.tree.disciplines.push(made);
        Ok(())
    }
}
