//! Declarations of signals and parameters.

use ohmic_veriloga::text::Kind as Token;
use ohmic_veriloga::{Problem, code};

use super::Parser;
use super::words::{net, strength};
use crate::problem::Checked;
use crate::tree::{
    Declaration, Declared, Direction, Kind, NetKind, Preset, Range, Strength, Strengths, Type,
};

impl Parser {
    /// A declaration without its semicolon, if there is one here.
    pub(super) fn declaration(&mut self) -> Checked<Option<Declaration>> {
        if self.discipline().is_some() {
            return self.signals().map(Some);
        }
        let Token::Word(word) = self.kind().clone() else { return Ok(None) };
        Ok(Some(match &*word {
            "parameter" | "localparam" => self.parameters(&*word == "localparam")?,
            "genvar" => {
                self.at += 1;
                Declaration::Genvar(self.list(Self::name)?)
            }
            "input" | "output" | "inout" | "reg" | "integer" | "time" | "event" | "real"
            | "realtime" => self.signals()?,
            "trireg" | "uwire" | "specparam" => return self.unsupported(),
            word if net(word).is_some() => self.signals()?,
            _ => return Ok(None),
        }))
    }

    pub(super) fn direction(&mut self) -> Option<Direction> {
        let words = [
            ("input", Direction::Input),
            ("output", Direction::Output),
            ("inout", Direction::Inout),
        ];
        words.into_iter().find(|(word, _)| self.accept_word(word)).map(|(_, direction)| direction)
    }

    /// The type of a signal, or what is there of it.
    pub(super) fn signal_type(&mut self) -> Checked<Type> {
        let kind = match self.kind() {
            Token::Word(word) => match &**word {
                "reg" => Some(Kind::Reg),
                "integer" => Some(Kind::Integer),
                "time" => Some(Kind::Time),
                "event" => Some(Kind::Event),
                "real" | "realtime" => Some(Kind::Real),
                word => net(word).map(Kind::Net),
            },
            _ => None,
        };
        self.at += usize::from(kind.is_some());
        let mut discipline = None;
        if let Some(is_continuous) = self.discipline()
            && matches!(kind, None | Some(Kind::Net(_)))
        {
            discipline = Some((self.name()?.text, is_continuous));
        }
        Ok(Type { kind, signed: false, range: None, discipline })
    }

    /// `signed [7:0]`
    pub(super) fn vector(&mut self, mut kind: Type) -> Checked<Type> {
        if matches!(kind.kind, Some(Kind::Net(_)))
            && (self.is_word("vectored") || self.is_word("scalared"))
        {
            self.at += 1;
        }
        if kind.kind == Some(Kind::Real) {
            return Ok(kind);
        }
        kind.signed = self.accept_word("signed");
        if self.is_sign("[") {
            kind.range = Some(self.range()?);
        }
        Ok(kind)
    }

    fn range(&mut self) -> Checked<Range> {
        self.expect("[")?;
        let left = self.expression()?;
        self.expect(":")?;
        let right = self.expression()?;
        self.expect("]")?;
        Ok(Range { left, right })
    }

    fn signals(&mut self) -> Checked<Declaration> {
        let direction = self.direction();
        let kind = self.signal_type()?;
        let is_net = matches!(kind.kind, Some(Kind::Net(_)));
        let strengths = if is_net { self.strengths()? } else { None };
        let kind = self.vector(kind)?;
        let delays = if is_net { self.delays()? } else { Vec::new() };
        let names = self.list(Self::declared)?;
        if strengths.is_some()
            && let Some(idle) = names.iter().find(|declared| declared.value.is_none())
        {
            let message = format!("`{}` has a strength, but no value", idle.name.text);
            return Err(Problem::error(code::SYNTAX, idle.name.place, message).into());
        }
        let strengths = strengths.unwrap_or(match kind.kind {
            Some(Kind::Net(NetKind::Supply(_))) => {
                Strengths { zero: Strength::Supply, one: Strength::Supply }
            }
            _ => Strengths::STRONG,
        });
        Ok(Declaration::Signals { direction, kind, names, strengths, delays })
    }

    fn declared(&mut self) -> Checked<Declared> {
        let name = self.name()?;
        let mut array = Vec::new();
        while self.is_sign("[") {
            array.push(self.range()?);
        }
        let value = if self.accept("=") { Some(self.expression()?) } else { None };
        Ok(Declared { name, array, value })
    }

    /// `(strong0, weak1)` in either order, if it is there.
    pub(super) fn strengths(&mut self) -> Checked<Option<Strengths>> {
        let word_at = |count| match self.ahead(count) {
            Token::Word(word) => strength(word),
            _ => None,
        };
        let Some(first) = word_at(1).filter(|_| self.is_sign("(")) else { return Ok(None) };
        let second = word_at(3).filter(|_| self.is_sign_ahead(2, ","));
        let place = self.place();
        let pair = match (first, second) {
            // A `pullup` needs only the strength of its own level.
            ((one, _), None) if self.is_sign_ahead(2, ")") => {
                self.at += 3;
                return Ok(Some(Strengths { zero: one, one }));
            }
            ((zero, false), Some((one, true))) | ((one, true), Some((zero, false))) => {
                Strengths { zero, one }
            }
            _ => {
                let message = "a strength has a part for 0 and one for 1, as in `(strong0, weak1)`";
                return Err(Problem::error(code::SYNTAX, place, message).into());
            }
        };
        self.at += 4;
        self.expect(")")?;
        Ok(Some(pair))
    }

    fn parameters(&mut self, is_local: bool) -> Checked<Declaration> {
        self.at += 1;
        let kind = self.parameter_type()?;
        let values = self.list(Self::parameter)?;
        Ok(Declaration::Parameters { is_local, kind, values })
    }

    pub(super) fn parameter_type(&mut self) -> Checked<Type> {
        let kind = self.signal_type()?;
        if matches!(kind.kind, Some(Kind::Net(_) | Kind::Reg | Kind::Event)) {
            self.at -= 1;
            return Err(self.expected("a parameter"));
        }
        self.vector(kind)
    }

    pub(super) fn parameter(&mut self) -> Checked<Preset> {
        let name = self.name()?;
        self.expect("=")?;
        let value = self.typical()?;
        Ok(Preset { name, value, allowed: self.allowed_values()? })
    }
}
