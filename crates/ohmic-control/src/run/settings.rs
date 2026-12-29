//! Commands about variables, text and functions: `set`, `echo`, `define`.

use std::fmt::Write;

use ohmic_session::{Dialect, Random};

use super::{Done, Interpreter};
use crate::expr::{Definition, parse};
use crate::lexer::{unquoted, words};
use crate::simulator::Switch;
use crate::variables::Setting;

/// Simulator options that `set` changes too, as in ngspice.
const OPTIONS: [&str; 14] = [
    "abstol", "chgtol", "gmin", "itl1", "itl2", "itl4", "maxord", "method", "reltol", "temp",
    "tnom", "trtol", "vntol", "itl3",
];

/// Variables that change results or output in ngspice, but nothing here.
const WITHOUT_EFFECT: [&str; 18] = [
    "modelcard",
    "no_auto_gnd",
    "nopadding",
    "noparse",
    "nosavecurrents",
    "nostepsizelimit",
    "nosubckt",
    "plainlet",
    "plainwrite",
    "measoutfile",
    "rsdiode",
    "specwindoworder",
    "strict_errorhandling",
    "subend",
    "subinvoke",
    "substart",
    "wr_onespace",
    "xtrtol",
];

/// Variables that turn something in circuits on.
const SWITCHES: [(&str, Switch); 2] =
    [("notrnoise", Switch::NoNoiseOverTime), ("enable_noisy_r", Switch::NoisyExpressions)];

fn switch(name: &str) -> Option<Switch> {
    SWITCHES.iter().find(|(known, _)| *known == name).map(|(_, switch)| *switch)
}

/// Whether `set` names a variable that only the reading of a netlist uses.
fn is_early(text: &str) -> bool {
    let name = text.split(['=', ' ']).next().unwrap_or_default();
    name.starts_with("auto_bridge") || name == "digital_delay_type"
}

impl Interpreter<'_> {
    pub(super) fn setting_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "echo" => self.echo(text),
            // What `pre_set` changes while a netlist is read was obeyed there.
            "set" | "setcs" if is_early(text) => {
                self.warn("this variable counts only with `pre_set`, before the netlist is read");
                self.set(text)
            }
            "set" | "setcs" | "pre_set" => self.set(text),
            "unset" => self.unset(text),
            "setseed" => self.seed(text),
            "option" | "options" => self.option(text),
            "define" => self.define(text),
            "undefine" => self.undefine(text),
            "version" => {
                self.print(concat!("ohmic ", env!("CARGO_PKG_VERSION"), "\n"));
                Ok(())
            }
            _ => return None,
        })
    }

    /// `setseed number`: for the functions of scripts and those of netlists.
    fn seed(&mut self, text: &str) -> Done {
        let seed = self.number(text)?;
        if !(0.0..=9e15).contains(&seed) || seed.fract() != 0.0 {
            return Err(format!(
                "the seed must be a whole number that is not negative, not {seed}"
            ));
        }
        self.random = Random::new(seed as u64);
        self.simulator.set_seed(seed as u64);
        Ok(())
    }

    fn echo(&mut self, text: &str) -> Done {
        if text.contains('`') {
            return Err("text in backquotes would start a program, which is not supported".into());
        }
        let mut words = words(text);
        let same_line = words.first().is_some_and(|word| word == "-n");
        if same_line {
            words.remove(0);
        }
        let line = words.join(" ").replace('"', "");
        self.print(&line);
        if !same_line {
            self.print("\n");
        }
        Ok(())
    }

    fn set(&mut self, text: &str) -> Done {
        if text.is_empty() {
            let mut list = String::new();
            for (name, value) in &self.variables {
                let _ = writeln!(list, "{name}\t{}", value.words().join(" "));
            }
            self.print(&list);
            return Ok(());
        }
        let mut rest = text;
        while !rest.is_empty() {
            let (name, value, after) = assignment(rest)?;
            self.assign(&name.to_ascii_lowercase(), value)?;
            rest = after;
        }
        Ok(())
    }

    fn assign(&mut self, name: &str, value: Setting) -> Done {
        let text = value.words().join(" ");
        match name {
            "curplot" => return self.choose_plot(&text),
            "curplottitle" | "curplotname" | "curplotdate" => {
                if let Some(plot) = self.plots.current_mut() {
                    match name {
                        "curplottitle" => plot.title = text,
                        "curplotname" => plot.kind = text,
                        _ => plot.date = text,
                    }
                }
                return Ok(());
            }
            "plots" => return Err("`plots` cannot be changed".to_owned()),
            "ngbehavior" => match Dialect::from_behavior(&text) {
                Some(dialect) => self.simulator.set_dialect(dialect),
                None => self.warn(&format!("`ngbehavior={text}` has no effect")),
            },
            _ => {}
        }
        if let Some(switch) = switch(name) {
            self.simulator.switch(switch, true);
        }
        if WITHOUT_EFFECT.contains(&name) {
            self.warn(&format!("`set {name}` has no effect"));
        }
        if OPTIONS.contains(&name) {
            let value = (value != Setting::Flag).then(|| exact(&value));
            self.simulator_option(name, value.as_deref())?;
        }
        self.variables.insert(name.to_owned(), value);
        Ok(())
    }

    fn unset(&mut self, text: &str) -> Done {
        if text.is_empty() {
            return Err("name the variables to remove".to_owned());
        }
        if text == "*" {
            self.variables.clear();
            SWITCHES.iter().for_each(|(_, switch)| self.simulator.switch(*switch, false));
            return Ok(());
        }
        for name in words(text) {
            if OPTIONS.contains(&name.as_str()) && self.is_set(&name) {
                self.warn(&format!("the option `{name}` keeps its value"));
            }
            if let Some(switch) = switch(&name) {
                self.simulator.switch(switch, false);
            }
            // Removing what is not there is harmless, and scripts do it.
            self.variables.remove(&name);
        }
        Ok(())
    }

    fn option(&mut self, text: &str) -> Done {
        if text.is_empty() {
            return Err("name an option, as in `option reltol=1e-4`".to_owned());
        }
        let mut rest = text;
        while !rest.is_empty() {
            let (name, value, after) = assignment(rest)?;
            let given = (value != Setting::Flag).then(|| exact(&value));
            self.simulator_option(name, given.as_deref())?;
            self.variables.insert(name.to_owned(), value);
            rest = after;
        }
        Ok(())
    }

    fn simulator_option(&mut self, name: &str, value: Option<&str>) -> Done {
        if let Some(warning) = self.simulator.set_option(name, value)? {
            self.warn(&warning);
        }
        Ok(())
    }

    /// `define f(x,y) expression`, or a list of all functions.
    fn define(&mut self, text: &str) -> Done {
        if text.is_empty() {
            let mut list = String::new();
            for ((name, _), definition) in &self.definitions {
                let parameters = definition.parameters.join(", ");
                let _ = writeln!(list, "{name} ({parameters}) = {}", definition.text);
            }
            self.print(&list);
            return Ok(());
        }
        let usage = || "expected `define name(argument, ...) expression`".to_owned();
        let (name, rest) = text.split_once('(').ok_or_else(usage)?;
        let (parameters, body) = rest.split_once(')').ok_or_else(usage)?;
        let parameters: Vec<String> =
            parameters.split(',').map(|name| name.trim().to_owned()).collect();
        let parameters = if parameters == [""] { Vec::new() } else { parameters };
        let is_name =
            |name: &str| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        let name = name.trim();
        if !is_name(name) || !parameters.iter().all(|name| is_name(name)) {
            return Err(usage());
        }
        let expression = parse(body)?;
        let definition = Definition { parameters, body: expression, text: body.trim().to_owned() };
        self.definitions.insert((name.to_owned(), definition.parameters.len()), definition);
        Ok(())
    }

    fn undefine(&mut self, text: &str) -> Done {
        for name in words(text) {
            let before = self.definitions.len();
            self.definitions.retain(|(known, _), _| name != "*" && *known != name);
            if self.definitions.len() == before && name != "*" {
                return Err(format!("there is no function `{name}` to remove"));
            }
        }
        Ok(())
    }
}

/// A value for the simulator, which needs every digit.
fn exact(value: &Setting) -> String {
    match value {
        Setting::Number(value) => value.to_string(),
        other => other.words().join(" "),
    }
}

/// Reads `name`, `name = value` or `name = ( a b c )` at the start of `text`.
/// Returns what follows too.
fn assignment(text: &str) -> Result<(&str, Setting, &str), String> {
    let end = text.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    if name.is_empty() {
        return Err(format!("expected a name before `{text}`"));
    }
    let Some(value) = rest.trim_start().strip_prefix('=') else {
        return Ok((name, Setting::Flag, rest.trim_start()));
    };
    let value = value.trim_start();
    if let Some(inside) = value.strip_prefix('(') {
        let (list, after) =
            inside.split_once(')').ok_or_else(|| format!("the list of `{name}` has no `)`"))?;
        let list = words(list).iter().map(|word| unquoted(word).to_owned()).collect();
        return Ok((name, Setting::List(list), after.trim_start()));
    }
    for quote in ['"', '\''] {
        if let Some((inside, after)) =
            value.strip_prefix(quote).and_then(|rest| rest.split_once(quote))
        {
            return Ok((name, Setting::Text(inside.to_owned()), after.trim_start()));
        }
    }
    let end = value.find(char::is_whitespace).unwrap_or(value.len());
    if end == 0 {
        return Err(format!("`{name} =` needs a value"));
    }
    Ok((name, Setting::from_text(&value[..end]), value[end..].trim_start()))
}
