//! `specify` blocks, chapter 14 of the standard.

use std::collections::BTreeSet;

use ohmic_veriloga::text::Kind as Token;
use ohmic_veriloga::{Problem, code};

use super::Parser;
use crate::problem::Checked;
use crate::tree::{Declaration, Edge, Expr, ExprKind, Item, Path, When};

const PULSES: &str = "PATHPULSE$";

impl Parser {
    /// Reads the delays of paths. Checks of times change nothing here, which a warning says.
    pub(super) fn specify(&mut self, items: &mut Vec<Item>) -> Checked<()> {
        let place = self.place();
        self.at += 1;
        let mut ignored = BTreeSet::new();
        while !self.accept_word("endspecify") {
            match self.kind().clone() {
                Token::Word(word) if &*word == "specparam" => {
                    items.push(Item::Declaration(self.special_parameters(&mut ignored)?));
                }
                Token::Word(word) if &*word == "if" => {
                    self.at += 1;
                    self.expect("(")?;
                    let condition = self.expression()?;
                    self.expect(")")?;
                    items.push(Item::Path(self.path_delay(When::If(condition))?));
                }
                Token::Word(word) if &*word == "ifnone" => {
                    self.at += 1;
                    items.push(Item::Path(self.path_delay(When::Otherwise)?));
                }
                Token::Sign("(") => items.push(Item::Path(self.path_delay(When::Always)?)),
                Token::System(name) => self.ignore(&name, &mut ignored)?,
                Token::Word(word)
                    if word.starts_with("pulsestyle_") || word.ends_with("showcancelled") =>
                {
                    self.ignore(&word, &mut ignored)?;
                }
                _ => return Err(self.expected("a path or a check of times")),
            }
        }
        if !ignored.is_empty() {
            let names: Vec<String> = ignored.iter().map(|name| format!("`{name}`")).collect();
            let message =
                format!("this `specify` has only delays of paths: {} do nothing", names.join(", "));
            self.warnings.push(Problem::warning(code::NO_EFFECT, place, message));
        }
        Ok(())
    }

    /// `specparam`, where `PATHPULSE$` and names that begin with it are limits for short pulses.
    fn special_parameters(&mut self, ignored: &mut BTreeSet<String>) -> Checked<Declaration> {
        self.at += 1;
        let kind = self.parameter_type()?;
        let values = self.list(|parser| {
            if !matches!(parser.kind(), Token::Word(name) if name.starts_with(PULSES)) {
                return parser.parameter().map(Some);
            }
            ignored.insert(PULSES.to_owned());
            parser.name()?;
            parser.expect("=")?;
            if parser.accept("(") {
                parser.list(Self::typical)?;
                parser.expect(")")?;
            } else {
                parser.typical()?;
            }
            Ok(None)
        })?;
        self.expect(";")?;
        let values = values.into_iter().flatten().collect();
        Ok(Declaration::Parameters { is_local: true, kind, values })
    }

    fn ignore(&mut self, name: &str, ignored: &mut BTreeSet<String>) -> Checked<()> {
        ignored.insert(name.to_owned());
        while !self.accept(";") {
            if *self.kind() == Token::End || self.is_word("endspecify") {
                return Err(self.expected("`;`"));
            }
            self.at += 1;
        }
        Ok(())
    }

    /// `(a, b *> c) = 3;` or `(posedge clock => (q +: d)) = (2, 3);`
    fn path_delay(&mut self, when: When) -> Checked<Path> {
        let place = self.place();
        self.expect("(")?;
        let edge = if self.accept_word("posedge") {
            Edge::Rising
        } else if self.accept_word("negedge") {
            Edge::Falling
        } else {
            Edge::Any
        };
        let inputs = self.list(Self::terminal)?;
        let is_full = self.arrow()?;
        let outputs = if self.accept("(") {
            let outputs = self.list(Self::terminal)?;
            self.data_source()?;
            outputs
        } else {
            self.list(Self::terminal)?
        };
        self.expect(")")?;
        self.expect("=")?;
        let start = self.at;
        let mut delays = Vec::new();
        if self.accept("(") {
            delays = self.list(Self::typical)?;
            self.expect(")")?;
        }
        if !self.is_sign(";") {
            self.at = start;
            delays = vec![self.typical()?];
        }
        if !matches!(delays.len(), 1 | 2 | 3 | 6 | 12) {
            let message = "a path has 1, 2, 3, 6 or 12 delays";
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        self.expect(";")?;
        if !is_full && (inputs.len() > 1 || outputs.len() > 1) {
            let message = "`=>` connects one input with one output; `*>` connects several";
            return Err(Problem::error(code::SYNTAX, place, message).into());
        }
        Ok(Path { edge, inputs, outputs, is_full, when, delays })
    }

    fn terminal(&mut self) -> Checked<Expr> {
        let word = self.name()?;
        let terminal = self.choices(word)?;
        match &terminal.kind {
            ExprKind::Name(_, choices) if choices.len() <= 1 => Ok(terminal),
            _ => Err(self.expected("one part of a port")),
        }
    }

    /// `=>` or `*>`, perhaps with a sign that says whether the output follows or inverts. That
    /// matters only for checks. Returns whether every input reaches every output.
    fn arrow(&mut self) -> Checked<bool> {
        let start = self.at;
        let mut text = String::new();
        while let Token::Sign(sign) = self.kind()
            && !text.ends_with('>')
            && text.len() < 3
        {
            text.push_str(sign);
            self.at += 1;
        }
        match text.trim_start_matches(['+', '-']) {
            "=>" => Ok(false),
            "*>" => Ok(true),
            _ => {
                self.at = start;
                Err(self.expected("`=>` or `*>`"))
            }
        }
    }

    /// What an output gets at an edge. The delay does not depend on it.
    fn data_source(&mut self) -> Checked<()> {
        if self.range_mark().is_none() {
            return Err(self.expected("`:`, `+:` or `-:` and an expression"));
        }
        self.expression()?;
        self.expect(")")
    }
}
