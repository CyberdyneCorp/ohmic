//! Clocking blocks and programs, IEEE 1800-2017, chapters 14 and 24.

use ohmic_veriloga::text::Kind;
use ohmic_veriloga::{Problem, code};

use super::Parser;
use crate::problem::Checked;
use crate::tree::{
    ClockMember, Clocking, Direction, Form, Item, Skew, Special, StatementKind, Timing,
};

/// What a program cannot have, by its name.
const fn foreign(item: &Item) -> Option<&'static str> {
    Some(match item {
        Item::Always(_) => "an `always`",
        Item::Special(Special::Combinational | Special::Latch | Special::Registers, _) => {
            "an `always_comb`, an `always_ff` or an assertion outside of a procedure"
        }
        Item::Instances { .. } => "an instance",
        Item::Gates { .. } => "a gate",
        Item::Modports(_) => "a `modport`",
        Item::Path(_) => "a `specify` block",
        _ => return None,
    })
}

impl Parser {
    /// Looks whether a program has only what it can have (24.3).
    pub(super) fn check_program(&self, items: &[Item]) -> Checked<()> {
        for item in items {
            if let Some(what) = foreign(item) {
                let message = format!("a `program` cannot have {what}");
                return Err(Problem::error(code::NOT_HERE, self.last_place(), message).into());
            }
            if matches!(item, Item::Assign { .. }) {
                let what = "a continuous assignment in a `program`";
                return Err(Problem::unsupported(self.last_place(), what)
                    .with_help("a module around it can have it")
                    .into());
            }
        }
        Ok(())
    }

    /// The word that begins a module, an interface or a program, with what ends it.
    pub(super) fn form(&mut self) -> Option<(Form, &'static str)> {
        let forms = [
            ("interface", Form::Interface, "endinterface"),
            ("program", Form::Program, "endprogram"),
        ];
        if self.is_system
            && let Some((_, form, end)) =
                forms.into_iter().find(|(word, ..)| self.accept_word(word))
        {
            return Some((form, end));
        }
        (self.accept_word("module") || self.accept_word("macromodule"))
            .then_some((Form::Module, "endmodule"))
    }

    /// `clocking name @(posedge clk); ... endclocking` or `default clocking name;`
    pub(super) fn clocking(&mut self) -> Checked<Item> {
        let place = self.place();
        let is_default = self.accept_word("default");
        if is_default && !self.is_word("clocking") {
            return self.unsupported();
        }
        self.expect_word("clocking")?;
        let name = if self.is_name() { Some(self.name()?) } else { None };
        if let Some(name) = name.clone().filter(|_| is_default)
            && self.accept(";")
        {
            return Ok(Item::DefaultClocking(name));
        }
        if name.is_none() && !is_default {
            return Err(self.expected("the name of the clocking block"));
        }
        let Timing::Events(events) = self.timing()? else {
            let message = "a clocking block needs an event, such as `@(posedge clk)`";
            return Err(Problem::error(code::SYNTAX, place, message).into());
        };
        self.expect(";")?;
        let mut clocking = Clocking { name, is_default, events, members: Vec::new(), place };
        let mut usual = (None, None);
        while !self.accept_word("endclocking") {
            if self.accept_word("default") {
                let (_, input, output) = self.skews()?;
                usual = (input.or(usual.0), output.or(usual.1));
                self.expect(";")?;
            } else {
                self.clock_members(&mut clocking.members)?;
            }
        }
        for member in &mut clocking.members {
            member.input = member.input.take().or_else(|| usual.0.clone());
            member.output = member.output.take().or_else(|| usual.1.clone());
        }
        self.end_label(clocking.name.as_ref())?;
        Ok(Item::Clocking(Box::new(clocking)))
    }

    /// `input #1step output #2`, or one of them.
    fn skews(&mut self) -> Checked<(Direction, Option<Skew>, Option<Skew>)> {
        if self.accept_word("inout") {
            return Ok((Direction::Inout, None, None));
        }
        let has_input = self.accept_word("input");
        let input = if has_input { self.skew()? } else { None };
        let has_output = self.accept_word("output");
        let output = if has_output { self.skew()? } else { None };
        let direction = match (has_input, has_output) {
            (true, true) => Direction::Inout,
            (true, false) => Direction::Input,
            (false, true) => Direction::Output,
            _ => return Err(self.expected("`input`, `output` or `inout`")),
        };
        Ok((direction, input, output))
    }

    fn skew(&mut self) -> Checked<Option<Skew>> {
        if ["posedge", "negedge", "edge"].iter().any(|word| self.is_word(word)) {
            let what = "an edge as the skew of a clocking block";
            return Err(Problem::unsupported(self.place(), what).into());
        }
        if !self.is_sign("#") {
            return Ok(None);
        }
        if matches!(self.ahead(1), Kind::Number(text) if &**text == "1step") {
            self.at += 2;
            return Ok(Some(Skew::Step));
        }
        self.delay().map(|delay| Some(Skew::Delay(delay)))
    }

    /// `input #2 a, b = top.x;`
    fn clock_members(&mut self, members: &mut Vec<ClockMember>) -> Checked<()> {
        let (direction, input, output) = self.skews()?;
        let list = self.list(|parser| {
            let name = parser.name()?;
            let value = if parser.accept("=") { Some(parser.expression()?) } else { None };
            Ok(ClockMember { direction, input: input.clone(), output: output.clone(), name, value })
        })?;
        members.extend(list);
        self.expect(";")
    }

    /// `##n`: so many events of the default clocking block.
    pub(super) fn cycles(&mut self) -> Checked<Timing> {
        self.expect("##")?;
        let count = if self.accept("(") {
            let count = self.expression()?;
            self.expect(")")?;
            count
        } else {
            self.simple_value()?
        };
        Ok(Timing::Cycles(Box::new(count)))
    }

    pub(super) fn cycle_statement(&mut self) -> Checked<StatementKind> {
        let timing = self.cycles()?;
        Ok(StatementKind::Timed(timing, Box::new(self.statement()?)))
    }
}
