//! `.save`, `.print` and `.plot`.

use ohmic_base::{Diagnostic, Span};
use ohmic_syntax::{Arg, Command, Group, Value, Word};

use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

/// The analysis that `.print` and `.plot` name first.
const ANALYSES: [&str; 6] = ["op", "dc", "tran", "ac", "noise", "disto"];

/// Analyses whose results are not node voltages and branch currents. Only
/// they know their names, such as `s_2_1`.
const OWN_NAMES: [&str; 4] = ["tf", "sens", "pz", "sp"];

impl Elaborator {
    /// Adds the variables of the statement to the save list. The list serves
    /// every analysis, so the analysis that `.print` names is not kept.
    pub(super) fn save(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let mut args = &command.args[..];
        if command.name.text != "save" {
            let Some((Arg::Value(Value::Word(word)), rest)) = args.split_first() else {
                return self.bad_command(command, "analysis variable ...");
            };
            if OWN_NAMES.contains(&word.text.as_str()) {
                return self.save_results(command, rest);
            }
            if !ANALYSES.contains(&word.text.as_str()) {
                return self.bad_command(command, "analysis variable ...");
            }
            args = rest;
        }
        if args.is_empty() {
            return self.bad_command(command, "variable ...");
        }
        for arg in args {
            let name = match arg {
                Arg::Value(Value::Word(word)) => self.plain_output(scope, word),
                Arg::Group(group) => self.output(scope, group),
                other => Err(unsupported("expressions are", other.span())),
            };
            match name {
                Ok(name) if self.requests.saves.contains(&name) => {}
                Ok(name) => self.requests.saves.push(name),
                Err(warning) => self.missing(warning),
            }
        }
        Some(())
    }

    /// Adds names that are checked when the results exist.
    fn save_results(&mut self, command: &Command, args: &[Arg]) -> Option<()> {
        if args.is_empty() {
            return self.bad_command(command, "analysis variable ...");
        }
        for arg in args {
            match result_name(arg) {
                Some(name) if self.requests.saves.contains(&name) => {}
                Some(name) => self.requests.saves.push(name),
                None => self.missing(unsupported("expressions are", arg.span())),
            }
        }
        Some(())
    }

    /// A word on its own: `all`, `v1#branch` or a node.
    fn plain_output(&self, scope: ScopeId, word: &Word) -> Result<String, Diagnostic> {
        let text = word.text.as_str();
        if text == "all" {
            return Ok(text.to_owned());
        }
        if text.starts_with('@') {
            return Err(unsupported("device quantities such as `@m1[gm]` are", word.span));
        }
        if let Some(element) = text.strip_suffix("#branch") {
            return self.current(scope, "i", element, word.span);
        }
        if text.starts_with(['*', '/', '+', '-']) {
            return Err(unsupported("expressions are", word.span));
        }
        self.voltage(scope, "v", &[text], word.span)
    }

    /// `v(a)`, `v(a,b)`, `vdb(a)`, `i(v1)` or a function around one of them.
    fn output(&self, scope: ScopeId, group: &Group) -> Result<String, Diagnostic> {
        let Some(name) = &group.name else {
            return Err(unsupported("plot limits are", group.span));
        };
        if let [Arg::Group(inner)] = &group.args[..]
            && matches!(name.text.as_str(), "mag" | "db" | "ph" | "re" | "real" | "im" | "imag")
        {
            return Ok(format!("{}({})", name.text, self.output(scope, inner)?));
        }
        let flat = Flat::new(&group.args);
        let names: Vec<&str> =
            (0..flat.positional.len()).filter_map(|index| flat.positional.word(index)).collect();
        match (name.text.as_str(), &names[..]) {
            ("v" | "vm" | "vdb" | "vp" | "vr" | "vi", [_] | [_, _]) => {
                self.voltage(scope, &name.text, &names, group.span)
            }
            ("i" | "im" | "idb" | "ip" | "ir" | "ii", [element]) => {
                self.current(scope, &name.text, element, group.span)
            }
            _ => Err(unsupported("this kind of variable is", group.span)),
        }
    }

    fn voltage(
        &self,
        scope: ScopeId,
        function: &str,
        nodes: &[&str],
        span: Span,
    ) -> Result<String, Diagnostic> {
        for node in nodes {
            if self.locate(scope, node).is_err() {
                let message = format!("there is no node `{node}`, so this is not saved");
                return Err(Diagnostic::warning(code::UNKNOWN_OUTPUT, message, span));
            }
        }
        Ok(format!("{function}({})", nodes.join(",")))
    }

    fn current(
        &self,
        scope: ScopeId,
        function: &str,
        element: &str,
        span: Span,
    ) -> Result<String, Diagnostic> {
        match self.branch(scope, element, span) {
            Ok(_) => Ok(format!("{function}({element})")),
            Err(Diagnostic { message, help, .. }) => {
                let message = format!("{message}, so this is not saved");
                let warning = Diagnostic::warning(code::UNKNOWN_OUTPUT, message, span);
                Err(Diagnostic { help, ..warning })
            }
        }
    }
}

/// The text of `name` or `function(argument,...)`.
fn result_name(arg: &Arg) -> Option<String> {
    match arg {
        Arg::Value(Value::Word(word)) => Some(word.text.clone()),
        Arg::Group(Group { name: Some(name), args, .. }) => {
            let args: Option<Vec<String>> = args.iter().map(result_name).collect();
            Some(format!("{}({})", name.text, args?.join(",")))
        }
        _ => None,
    }
}

fn unsupported(what: &str, span: Span) -> Diagnostic {
    let message = format!("{what} not supported in a save list, so this is not saved");
    Diagnostic::warning(code::UNKNOWN_OUTPUT, message, span)
}
