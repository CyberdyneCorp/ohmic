//! Immediate assertions, and the tasks that say how bad something is, IEEE 1800-2017, chapters 16.3
//! and 20.10.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::ScopeId;
use super::statement::whole;
use crate::bits::Bits;
use crate::design::{Fill, Message, Node, Op, Piece, Say, Severity, Style};
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::tree::{
    Binary, Claim, ClaimKind, Expr, ExprKind, Moment, Statement, StatementKind, Word,
};

/// The task with this name.
const fn severity(name: &str) -> Option<Severity> {
    Some(match name.as_bytes() {
        b"$info" => Severity::Info,
        b"$warning" => Severity::Warning,
        b"$error" => Severity::Error,
        b"$fatal" => Severity::Fatal,
        _ => return None,
    })
}

impl Elaborator<'_> {
    /// `$info`, `$warning`, `$error` or `$fatal`, if this is one.
    pub(super) fn say(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Option<Expr>],
        when: Moment,
    ) -> Checked<Option<Op>> {
        let has_severities = self.around.is_system || self.around.is_mixed;
        let Some(severity) = severity(&word.text).filter(|_| has_severities) else {
            return Ok(None);
        };
        let mut arguments = arguments;
        if severity == Severity::Fatal
            && let [Some(first), rest @ ..] = arguments
            && !matches!(first.kind, ExprKind::Text(_))
        {
            // How much `$finish` should say. Only these three numbers can stand here (20.10).
            let level = self.whole_constant(scope, first)?;
            if !(0..=2).contains(&level) {
                let message = "`$fatal` begins with 0, 1 or 2, or with the text";
                return Err(Problem::error(code::BAD_ARGUMENTS, first.place, message).into());
            }
            arguments = rest;
        }
        let mut pieces = Vec::new();
        self.pieces(scope, Style::Decimal, arguments, &mut pieces)?;
        let before = self.speaker(scope, &format!("`{}` in", word.text), word.place)?;
        self.spoken(severity, before, pieces, when).map(Some)
    }

    /// The place in the text, and what speaks there in which part of the design.
    pub(super) fn speaker(&mut self, scope: ScopeId, what: &str, place: Place) -> Checked<String> {
        let around = self.around.sources.describe(place.span);
        let text = format!("{around}: {what} `{}`", self.scope(scope).path);
        self.count_text(text.len(), place)?;
        Ok(text)
    }

    #[allow(clippy::unnecessary_wraps, reason = "it ends what can fail")]
    fn spoken(
        &self,
        severity: Severity,
        before: String,
        pieces: Vec<Piece>,
        when: Moment,
    ) -> Checked<Op> {
        let message = Message { pieces, ends_line: true, waits: false, to: None };
        Ok(Op::Say(Arc::new(Say { severity, before, message, when })))
    }

    /// `$error` and its relatives as a part of a module: a message about its parameters (20.11).
    pub(super) fn early_message(&mut self, scope: ScopeId, statement: &Statement) -> Checked<()> {
        let StatementKind::System(word, arguments) = &statement.kind else { return Ok(()) };
        let Some(Op::Say(say)) = self.say(scope, word, arguments, Moment::Now)? else {
            return Ok(());
        };
        let mut is_constant = true;
        say.message.for_each_expr(&mut |id| is_constant &= self.design.reads_nothing(id));
        if !is_constant {
            let message = format!("`{}` outside of procedures takes only constants", word.text);
            return Err(Problem::error(code::BAD_CONSTANT, statement.place, message).into());
        }
        let own = self.evaluator.text(&self.design, &say.message);
        let own = own.map_err(|message| {
            Box::new(Problem::error(code::BAD_CONSTANT, statement.place, message))
        })?;
        let message = if own.is_empty() { format!("`{}` speaks here", word.text) } else { own };
        match say.severity {
            Severity::Plain | Severity::Info => {
                self.begin_process();
                self.push(Op::Say(say), statement.place)?;
                self.code.push(Op::End, statement.place);
                self.end_process();
                Ok(())
            }
            Severity::Warning => {
                self.warn(statement.place, message);
                Ok(())
            }
            _ => Err(Problem::error(code::BAD_VALUE, statement.place, message).into()),
        }
    }

    /// `assert (condition) pass; else fail;`
    pub(super) fn claim(&mut self, scope: ScopeId, claim: &Claim, place: Place) -> Checked<()> {
        let condition = self.condition(scope, &claim.condition)?;
        let has_fail = claim.kind != ClaimKind::Cover;
        let skip = self.push(Op::Unless(condition, 0), place)?;
        if claim.kind == ClaimKind::Cover {
            self.hit(scope, claim.name.as_ref(), place)?;
        }
        if let Some(pass) = &claim.pass {
            self.outcome(scope, pass, claim.when)?;
        }
        if !has_fail {
            self.code.land(skip);
            return Ok(());
        }
        let end = self.push(Op::Jump(0), place)?;
        self.code.land(skip);
        match &claim.fail {
            Some(fail) => self.outcome(scope, fail, claim.when)?,
            None => {
                let what = match &claim.name {
                    Some(name) => format!("the {} `{}` of", claim.kind.name(), name.text),
                    None => format!("the {} in", claim.kind.name()),
                };
                let before = self.speaker(scope, &what, place)? + " failed";
                let op = self.spoken(Severity::Error, before, Vec::new(), claim.when)?;
                self.push(op, place)?;
            }
        }
        self.code.land(end);
        Ok(())
    }

    /// What an assertion does. One that waits until all signals have settled can only call a task
    /// that writes a text, whose values are those of now (16.4).
    fn outcome(&mut self, scope: ScopeId, action: &Statement, when: Moment) -> Checked<()> {
        if when == Moment::Now {
            return self.statement(scope, action);
        }
        let op = match &action.kind {
            StatementKind::Empty => return Ok(()),
            StatementKind::System(word, arguments) if &*word.text == "$display" => {
                let mut pieces = Vec::new();
                self.pieces(scope, Style::Decimal, arguments, &mut pieces)?;
                Some(self.spoken(Severity::Plain, String::new(), pieces, when)?)
            }
            StatementKind::System(word, arguments) => self.say(scope, word, arguments, when)?,
            _ => None,
        };
        let Some(op) = op else {
            let what = "an action of a deferred assertion other than `$display`, `$info`, \
                        `$warning`, `$error` or `$fatal`";
            return Err(Problem::unsupported(action.place, what).into());
        };
        self.push(op, action.place).map(drop)
    }

    /// Counts how often a `cover` was true. The end of the simulation shows the number.
    pub(super) fn hit(&mut self, scope: ScopeId, name: Option<&Word>, place: Place) -> Checked<()> {
        let what = match name {
            Some(name) => format!("the cover `{}` of", name.text),
            None => "the cover in".to_owned(),
        };
        let text = self.speaker(scope, &what, place)?;
        let count = self.signal(u64::from(INTEGER), Fill::Zero, None, place)?;
        self.state.private.insert(count);
        self.design.covers.push((text, count));
        let old = self.node(Node::Signal(count), INTEGER, false, place)?;
        let one = self.constant(Bits::number(INTEGER, 1), false, place)?;
        let more = self.binary(Binary::Add, old, one, false, place)?;
        self.push(Op::Assign(Box::new(whole(count, INTEGER)), more), place).map(drop)
    }
}
