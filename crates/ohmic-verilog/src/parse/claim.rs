//! Immediate assertions, IEEE 1800-2017, chapter 16.3 and 16.4.

use ohmic_veriloga::Problem;
use ohmic_veriloga::text::Kind;

use super::Parser;
use crate::problem::Checked;
use crate::tree::{Claim, ClaimKind, Moment, Statement, StatementKind, Word};

impl Parser {
    /// Whether an assertion begins here.
    pub(super) fn claim_kind(&self) -> Option<ClaimKind> {
        let Kind::Word(word) = self.kind() else { return None };
        match &**word {
            "assert" => Some(ClaimKind::Assert),
            "assume" => Some(ClaimKind::Assume),
            "cover" => Some(ClaimKind::Cover),
            _ => None,
        }
    }

    /// `assert #0 (condition) pass; else fail;`
    pub(super) fn claim(&mut self, kind: ClaimKind, name: Option<Word>) -> Checked<StatementKind> {
        self.at += 1;
        if self.is_word("property") || self.is_word("sequence") {
            let what = "an assertion about a sequence in time";
            return Err(Problem::unsupported(self.place(), what).into());
        }
        let when = if self.accept_word("final") {
            Moment::AtEnd
        } else if self.is_sign("#") {
            self.at += 1;
            if !matches!(self.kind(), Kind::Number(text) if &**text == "0") {
                return Err(self.expected("`0`, because an assertion has no other delay"));
            }
            self.at += 1;
            Moment::Settled
        } else {
            Moment::Now
        };
        self.expect("(")?;
        let condition = self.expression()?;
        self.expect(")")?;
        let (pass, fail) = self.outcomes(kind)?;
        Ok(StatementKind::Claim(Box::new(Claim { kind, when, name, condition, pass, fail })))
    }

    /// What follows the condition: a statement, `else` with one, or both.
    fn outcomes(&mut self, kind: ClaimKind) -> Checked<(Option<Statement>, Option<Statement>)> {
        let mut pass = None;
        if !self.is_word("else") {
            if self.accept(";") {
                return Ok((None, None));
            }
            pass = Some(self.statement()?);
        }
        if kind == ClaimKind::Cover && self.is_word("else") {
            return Err(self.expected("no `else`, which a `cover` does not have"));
        }
        let fail = if self.accept_word("else") { Some(self.statement()?) } else { None };
        Ok((pass, fail))
    }
}
