//! `SETUP_HOLD`, `WIDTH`, `FREQ` and `GENERAL`.

use ohmic_event::{Check, CheckKind};
use ohmic_syntax::Word;
use ohmic_syntax::behavior::{Formula, Limit};

use super::Compiler;
use crate::code;

/// The values that a limit gives, by name.
struct Given<'a> {
    section: &'a Word,
    values: Vec<(&'a str, f64)>,
}

impl Given<'_> {
    fn get(&self, name: &str) -> Option<f64> {
        self.values.iter().find(|(known, _)| *known == name).map(|(_, value)| *value)
    }

    /// The values for two cases. The name without an ending means both. Zero
    /// stands for no limit.
    fn pair(&self, name: &str, endings: [&str; 2]) -> [f64; 2] {
        endings.map(|ending| {
            self.get(&format!("{name}{ending}")).or_else(|| self.get(name)).unwrap_or(0.0)
        })
    }
}

/// The words that a section can have before a `=`, besides `errorlimit`.
fn names(section: &str) -> &'static [&'static str] {
    match section {
        "setup_hold" => &[
            "setuptime",
            "setuptime_lo",
            "setuptime_hi",
            "holdtime",
            "holdtime_lo",
            "holdtime_hi",
            "releasetime",
            "releasetime_lh",
            "releasetime_hl",
        ],
        "width" => &["min_lo", "min_hi"],
        "freq" => &["minfreq", "maxfreq"],
        _ => &[],
    }
}

impl Compiler<'_> {
    pub(super) fn limit(&mut self, section: &Word, limit: &Limit) -> Option<()> {
        let names = names(&section.text);
        let mut values = Vec::with_capacity(limit.values.len());
        for (word, value) in &limit.values {
            let name = word.text.as_str();
            if name != "errorlimit" && !names.contains(&name) {
                let message = format!("`{}:` has no value `{name}`", section.text);
                return self.error(code::UNKNOWN_PARAMETER, message, word.span);
            }
            let amount = self.amount(value)?;
            if name == "errorlimit" && amount.fract() != 0.0 {
                let message = format!("`errorlimit` is a whole number, not {amount}");
                return self.error(code::BAD_VALUE, message, value.span());
            }
            values.push((name, amount));
        }
        let given = Given { section, values };
        if !names.is_empty() && !given.values.iter().any(|(name, _)| names.contains(name)) {
            let message =
                format!("`{}:` needs at least one of `{}`", section.text, names.join("`, `"));
            return self.error(code::INCOMPLETE_ELEMENT, message, section.span);
        }
        let kind = self.kind(&given, limit)?;
        let when = match &limit.when {
            Some(formula) => Some(self.condition_of_limit(formula)?),
            None => None,
        };
        let is_general = kind == CheckKind::General;
        if is_general && (when.is_none() || limit.message.is_none()) {
            let message = "`general:` needs `WHEN {condition}` and `MESSAGE = \"text\"`";
            return self.error(code::INCOMPLETE_ELEMENT, message, section.span);
        }
        self.affects(limit)?;
        let most = given.get("errorlimit").map(|most| most as usize).filter(|most| *most > 0);
        let usual = self.elaborator.primitives.options.shared.violations;
        let most = if given.get("errorlimit").is_some() { most } else { usual };
        let message = limit.message.clone().unwrap_or_default();
        self.behavior.checks.push(Check { kind, when, message, most });
        Some(())
    }

    fn kind(&mut self, given: &Given<'_>, limit: &Limit) -> Option<CheckKind> {
        if let (Some((_, clock)), true) = (&limit.clock, given.section.text != "setup_hold") {
            let message = format!("`{}:` has no clock", given.section.text);
            return self.error(code::UNKNOWN_PARAMETER, message, clock.span);
        }
        match given.section.text.as_str() {
            "setup_hold" => {
                let data = self.nodes(given, limit, "data")?;
                let Some((rising, clock)) = &limit.clock else {
                    let message = "`setup_hold:` needs `CLOCK LH = node` or `CLOCK HL = node`";
                    return self.error(code::INCOMPLETE_ELEMENT, message, given.section.span);
                };
                Some(CheckKind::SetupHold {
                    clock: self.needed_input(clock)?,
                    rising: *rising,
                    data,
                    setup: given.pair("setuptime", ["_lo", "_hi"]),
                    hold: given.pair("holdtime", ["_lo", "_hi"]),
                    release: given.pair("releasetime", ["_hl", "_lh"]),
                })
            }
            "width" => {
                let node = self.nodes(given, limit, "node")?[0];
                Some(CheckKind::Width { node, least: given.pair("min", ["_lo", "_hi"]) })
            }
            "freq" => {
                let node = self.nodes(given, limit, "node")?[0];
                let most = given.get("maxfreq").filter(|most| *most > 0.0);
                let least = most.map_or(0.0, |most| 1.0 / most);
                let most = given.get("minfreq").map_or(f64::INFINITY, |least| 1.0 / least);
                Some(CheckKind::Period { node, least, most })
            }
            _ => {
                if let Some((word, _)) = &limit.nodes {
                    let message = format!("`general:` has no `{}`", word.text);
                    return self.error(code::UNKNOWN_PARAMETER, message, word.span);
                }
                Some(CheckKind::General)
            }
        }
    }

    /// The nodes after the word `needed`, of which the parser wants at least one.
    fn nodes(&mut self, given: &Given<'_>, limit: &Limit, needed: &str) -> Option<Vec<usize>> {
        match &limit.nodes {
            Some((word, nodes)) if word.text == needed => {
                nodes.iter().map(|node| self.needed_input(node)).collect()
            }
            _ => {
                let form = if needed == "data" { "DATA(n) = nodes" } else { "NODE = node" };
                let message = format!("`{}:` needs `{form}`", given.section.text);
                self.error(code::INCOMPLETE_ELEMENT, message, given.section.span)
            }
        }
    }

    fn condition_of_limit(&mut self, formula: &Formula) -> Option<usize> {
        let test = self.condition(formula)?;
        if !self.of_output[test] {
            return Some(test);
        }
        let message = "a limit is not about the change of an output, so `trn_` means nothing here";
        let span = formula.terms.last()?.1;
        self.error(code::BAD_VALUE, message, span)
    }

    /// Checks `AFFECTS`, which only says how an error spreads.
    fn affects(&mut self, limit: &Limit) -> Option<()> {
        let Some((word, outputs)) = &limit.affects else { return Some(()) };
        if self.outputs.is_empty() {
            let message = format!("only a `pindly` can have `{}`", word.text);
            return self.error(code::UNKNOWN_PARAMETER, message, word.span);
        }
        for output in outputs {
            if !self.outputs.contains(&output.text) {
                let message = format!("`{}` is no output of this device", output.text);
                return self.error(code::WRONG_PORTS, message, output.span);
            }
        }
        if word.text != "affects_none" {
            let message = format!(
                "`{}` has no effect: a violation is reported where it happens, but not followed \
                 to other devices",
                word.text
            );
            self.elaborator.scopes.warn(code::INFORMATION_IGNORED, message, word.span);
        }
        Some(())
    }
}
