//! Declarations of signals and parameters.

use ohmic_veriloga::text::Kind as Token;
use ohmic_veriloga::{Place, Problem, code};

use super::Parser;
use super::words::{net, strength};
use crate::problem::Checked;
use crate::tree::{
    Declaration, Declared, Direction, Kind, NetKind, Preset, Range, RangeForm, Shape, Strength,
    Strengths, Type,
};

impl Parser {
    /// A declaration without its semicolon, if there is one here.
    pub(super) fn declaration(&mut self) -> Checked<Option<Declaration>> {
        if self.is_system {
            return self.system_declaration();
        }
        if self.discipline().is_some() {
            return self.signals().map(Some);
        }
        let Token::Word(word) = self.kind().clone() else { return Ok(None) };
        Ok(Some(match &*word {
            "parameter" | "localparam" | "specparam" => self.parameters(&*word != "parameter")?,
            "genvar" => {
                self.at += 1;
                Declaration::Genvar(self.list(Self::name)?)
            }
            "input" | "output" | "inout" | "reg" | "integer" | "time" | "event" | "real"
            | "realtime" => self.signals()?,
            word if net(word).is_some() || self.net_types.contains(word) => self.signals()?,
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
                word if self.net_types.contains(word) => Some(Kind::Net(NetKind::Real)),
                word => net(word).map(Kind::Net),
            },
            _ => None,
        };
        self.at += usize::from(kind.is_some());
        let kind = self.real_net(kind)?;
        let mut discipline = None;
        if let Some(is_continuous) = self.discipline()
            && matches!(kind, None | Some(Kind::Net(_)))
        {
            if is_continuous && kind == Some(Kind::Net(NetKind::Real)) {
                let message = "a `wreal` net is digital, and this discipline is continuous";
                return Err(Problem::error(code::WRONG_TYPE, self.place(), message).into());
            }
            discipline = Some((self.name()?.text, is_continuous));
        }
        Ok(Type { kind, discipline, ..Type::default() })
    }

    /// `wire real`, which SystemVerilog has for `wreal`.
    fn real_net(&mut self, kind: Option<Kind>) -> Checked<Option<Kind>> {
        if !matches!(kind, Some(Kind::Net(_))) || !self.is_word("real") {
            return Ok(kind);
        }
        if kind != Some(Kind::Net(NetKind::Wire)) {
            return Err(Problem::unsupported(self.place(), "a real number on this kind of net")
                .with_help("`wire real` and `wreal` have one driver")
                .into());
        }
        self.at += 1;
        Ok(Some(Kind::Net(NetKind::Real)))
    }

    /// `nettype real name;`, if it is here. Returns whether that is so.
    pub(super) fn net_type(&mut self) -> Checked<bool> {
        // A module may have this name.
        let is_list = matches!(self.ahead(2), Token::Sign(";" | ","));
        if self.is_word("interconnect") && (is_list || matches!(self.ahead(1), Token::Sign("["))) {
            return Err(Problem::unsupported(self.place(), "`interconnect`")
                .with_help("a `wire` takes the kind of the ports that it connects")
                .into());
        }
        if !self.is_word("nettype") || !matches!(self.ahead(1), Token::Word(_)) {
            return Ok(false);
        }
        self.at += 1;
        if !self.accept_word("real") {
            return Err(Problem::unsupported(self.place(), "a `nettype` that is not `real`").into());
        }
        let name = self.name()?;
        if self.is_word("with") {
            return Err(Problem::unsupported(self.place(), "a `nettype` with its own function")
                .with_help("without `with` its nets have one driver, as those of `wreal`")
                .into());
        }
        self.expect(";")?;
        self.net_types.insert(name.text);
        Ok(true)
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
        if kind.kind == Some(Kind::Net(NetKind::Real)) && self.is_word("signed") {
            return Err(self.expected("the names of nets with real numbers, which have a sign"));
        }
        kind.signed = self.accept_word("signed");
        if self.is_sign("[") {
            kind.range = Some(self.range()?);
        }
        if self.is_system && self.is_sign("[") {
            let mut ranges: Vec<Range> = kind.range.take().into_iter().collect();
            while self.is_sign("[") {
                ranges.push(self.range()?);
            }
            kind.shape = Some((Shape::Bits { width: None, is_two_state: false }, ranges));
        }
        Ok(kind)
    }

    pub(super) fn range(&mut self) -> Checked<Range> {
        self.expect("[")?;
        let left = self.expression()?;
        self.expect(":")?;
        let right = self.expression()?;
        self.expect("]")?;
        Ok(Range { left, right, form: RangeForm::Ends })
    }

    pub(super) fn signals(&mut self) -> Checked<Declaration> {
        let direction = self.direction();
        let mut kind = self.signal_type()?;
        if let Some(Kind::Net(NetKind::Stored(charge))) = &mut kind.kind {
            *charge = self.charge()?.unwrap_or(*charge);
        }
        let is_net = matches!(kind.kind, Some(Kind::Net(_)));
        let place = self.place();
        let strengths = if is_net { self.strengths()? } else { None };
        if strengths.is_some() && kind.kind == Some(Kind::Net(NetKind::Real)) {
            return Err(Self::no_strength(place));
        }
        let kind = self.vector(kind)?;
        let delays = if is_net { self.delays()? } else { Vec::new() };
        if let (Some(Kind::Net(NetKind::Stored(_))), Some(decay)) = (kind.kind, delays.get(2)) {
            return Err(
                Problem::unsupported(decay.place, "the time after which a charge is lost").into()
            );
        }
        let names = self.list(Self::declared)?;
        if strengths.is_some()
            && let Some(idle) = names.iter().find(|declared| declared.value.is_none())
        {
            let message = format!("`{}` has a strength, but no value", idle.name.text);
            return Err(Problem::error(code::SYNTAX, idle.name.place, message).into());
        }
        let strengths = strengths.unwrap_or(match kind.kind {
            Some(Kind::Net(NetKind::Supply(_))) => Strengths::SUPPLY,
            _ => Strengths::STRONG,
        });
        Ok(Declaration::Signals { direction, kind, names, strengths, delays })
    }

    /// `(large)` after `trireg`, if it is there.
    fn charge(&mut self) -> Checked<Option<Strength>> {
        let Token::Word(word) = self.ahead(1) else { return Ok(None) };
        let charge = match &**word {
            "small" => Strength::Small,
            "medium" => Strength::Medium,
            "large" => Strength::Large,
            _ => return Ok(None),
        };
        if !self.is_sign("(") {
            return Ok(None);
        }
        self.at += 2;
        self.expect(")")?;
        Ok(Some(charge))
    }

    pub(crate) fn no_strength(place: Place) -> Box<Problem> {
        let message = "the driver of a net with a real number has no strength";
        Problem::error(code::WRONG_TYPE, place, message).into()
    }

    fn declared(&mut self) -> Checked<Declared> {
        if self.is_system {
            return self.variable();
        }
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

    pub(super) fn parameters(&mut self, is_local: bool) -> Checked<Declaration> {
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
