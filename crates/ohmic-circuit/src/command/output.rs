//! `.save`, `.print`, `.plot` and `.four`.

use ohmic_base::{Diagnostic, Dialect, Span};
use ohmic_syntax::{Arg, Command, Expr, Group, Value, Word};

use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::request::{Derived, DerivedValue, FourierRequest, Save, device_name};
use crate::scope::ScopeId;

/// The analysis that `.print` and `.plot` name first.
const ANALYSES: [&str; 9] = ["op", "dc", "tran", "ac", "noise", "disto", "pss", "hb", "pnoise"];

/// Analyses whose results are not node voltages and branch currents. Only
/// they know their names, such as `s_2_1`.
const OWN_NAMES: [&str; 4] = ["tf", "sens", "pz", "sp"];

/// Results of `.noise` and `.pnoise`, which are neither a voltage nor a current.
/// `.pnoise` also has `onoise_r1` and so on, the part of an element.
const NOISE: [&str; 5] =
    ["onoise_spectrum", "inoise_spectrum", "onoise_total", "inoise_total", "phase_noise"];

/// Most harmonics of a `.four`. The work grows with their square.
const MAX_HARMONICS: usize = 1000;

impl Elaborator {
    /// Adds the variables of the statement to the save list.
    pub(super) fn save(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let mut args = &command.args[..];
        let mut analysis = None;
        if command.name.text != "save" {
            let Some((Arg::Value(Value::Word(word)), rest)) = args.split_first() else {
                return self.bad_command(command, "analysis variable ...");
            };
            analysis = ANALYSES.into_iter().chain(OWN_NAMES).find(|name| *name == word.text);
            if analysis.is_none() {
                return self.bad_command(command, "analysis variable ...");
            }
            args = rest;
        }
        if args.is_empty() {
            return self.bad_command(command, "variable ...");
        }
        if let Some(analysis) = analysis {
            self.requests.needs.push((analysis, command.name.span));
        }
        let signals = if analysis.is_some_and(|name| OWN_NAMES.contains(&name)) {
            self.result_names(args)
        } else {
            self.outputs(scope, args, analysis)
        };
        for signal in signals {
            let save = Save { analysis, signal };
            if !self.requests.saves.contains(&save) {
                self.requests.saves.push(save);
            }
        }
        Some(())
    }

    /// `.four frequency variable ...`. `PSpice` and `LTspice` let the number of
    /// harmonics follow the frequency, and `LTspice` then that of periods.
    pub(super) fn fourier(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let Some((Arg::Value(first), rest @ [_, ..])) = command.args.split_first() else {
            return self.bad_command(command, "frequency variable ...");
        };
        let frequency = self.scopes.number(scope, first)?;
        if !(frequency.is_finite() && frequency > 0.0) {
            let message = "the fundamental frequency must be greater than zero";
            self.scopes.error(code::BAD_VALUE, message, first.span());
            return None;
        }
        let allowed = match self.scopes.dialect {
            Dialect::Ltspice => 2,
            Dialect::Pspice => 1,
            _ => 0,
        };
        let is_count = |arg: &&Arg| match arg {
            Arg::Value(Value::Word(word)) => {
                !word.text.starts_with(|c: char| c.is_alphabetic() || c == '@')
            }
            Arg::Value(Value::Expr(_)) => true,
            _ => false,
        };
        let given = rest.iter().take(allowed).take_while(is_count).count();
        let (counts, rest) = rest.split_at(given);
        if rest.is_empty() {
            return self.bad_command(command, "frequency variable ...");
        }
        let mut numbers = [None; 2];
        for ((number, arg), what) in numbers.iter_mut().zip(counts).zip(["harmonics", "periods"]) {
            let Arg::Value(value) = arg else { continue };
            *number = Some(self.count(scope, value, &format!("the number of {what}"), 1)? as usize);
        }
        let [harmonics, periods] = numbers;
        if let Some(first) = counts.first().filter(|_| harmonics > Some(MAX_HARMONICS)) {
            let message = format!("`.four` finds at most {MAX_HARMONICS} harmonics");
            self.scopes.error(code::BAD_VALUE, message, first.span());
            return None;
        }
        self.requests.needs.push(("tran", command.name.span));
        let signals = self.outputs(scope, rest, Some("tran"));
        if !signals.is_empty() {
            let span = command.name.span;
            self.requests.fourier.push(FourierRequest {
                frequency,
                harmonics,
                periods,
                signals,
                span,
            });
        }
        Some(())
    }

    /// Warns about `.print` and `.four` statements whose analysis is missing.
    pub(super) fn check_needs(&mut self) {
        for (analysis, span) in std::mem::take(&mut self.requests.needs) {
            if !self.requests.analyses.iter().any(|spec| spec.name() == analysis) {
                let message = format!("this needs a `.{analysis}` analysis, and there is none");
                self.scopes.warn(code::UNKNOWN_OUTPUT, message, span);
            }
        }
    }

    /// The variables in `args`. Those that do not exist are warnings.
    fn outputs(
        &mut self,
        scope: ScopeId,
        args: &[Arg],
        analysis: Option<&'static str>,
    ) -> Vec<String> {
        let mut found = Vec::new();
        for arg in args {
            let name = match arg {
                Arg::Output(expr, text) => self.expression_output(scope, expr, text, analysis),
                Arg::Value(Value::Word(word)) if word.text.starts_with('@') => {
                    self.quantity_output(word, analysis)
                }
                Arg::Value(Value::Word(word)) => self.plain_output(scope, word),
                Arg::Group(group) => self.output(scope, group),
                other => Err(unsupported("expressions are", other.span())),
            };
            match name {
                Ok(name) => found.push(name),
                Err(warning) => self.missing(warning),
            }
        }
        found
    }

    /// The names in `args`, which are checked when the results exist.
    fn result_names(&mut self, args: &[Arg]) -> Vec<String> {
        let mut found = Vec::new();
        for arg in args {
            match result_name(arg) {
                Some(name) => found.push(name),
                None => self.missing(unsupported("expressions are", arg.span())),
            }
        }
        found
    }

    /// A word on its own: `all`, `v1#branch`, a noise result or a node.
    fn plain_output(&self, scope: ScopeId, word: &Word) -> Result<String, Diagnostic> {
        let text = word.text.as_str();
        let part = text.strip_prefix("onoise_");
        let is_noise = NOISE.contains(&text)
            || part.is_some_and(|element| self.elements.contains_key(element));
        if text == "all" || (is_noise && self.locate(scope, text).is_err()) {
            return Ok(text.to_owned());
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
    /// `d(a)` of `PSpice` is the level of a digital node, which `v(a)` is here.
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
            ("d", [node]) if self.scopes.dialect == Dialect::Pspice => {
                let name = self.voltage(scope, "v", &names, group.span)?;
                if self.locate(scope, node).is_ok_and(|node| self.connected.contains(&node)) {
                    let message = format!("the node `{node}` is analog, so this is left out");
                    return Err(Diagnostic::warning(code::UNKNOWN_OUTPUT, message, group.span)
                        .with_help(format!("write `{name}`")));
                }
                Ok(name)
            }
            ("i" | "im" | "idb" | "ip" | "ir" | "ii", [element]) => {
                self.current(scope, &name.text, element, group.span)
            }
            _ => Err(unsupported("this kind of variable is", group.span)),
        }
    }

    /// `@m1[gm]`. Whether the device has it is known once it is built.
    fn quantity_output(
        &mut self,
        word: &Word,
        analysis: Option<&'static str>,
    ) -> Result<String, Diagnostic> {
        let parts = word.text[1..].strip_suffix(']').and_then(|text| text.split_once('['));
        let Some((device, quantity)) = parts else {
            return Err(unsupported("expressions with device quantities are", word.span));
        };
        let (device, quantity) = (device_name(device).to_owned(), quantity.to_owned());
        let value = DerivedValue::Quantity { device, quantity };
        self.derive(&word.text, value, word.span, analysis)
    }

    /// `v(a)-v(b)` and the like.
    fn expression_output(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        text: &str,
        analysis: Option<&'static str>,
    ) -> Result<String, Diagnostic> {
        match self.compile(scope, expr) {
            Ok(Some(bound)) => {
                self.derive(text, DerivedValue::Expression(bound), expr.span(), analysis)
            }
            // The error is reported already.
            Ok(None) => Err(unsupported("expressions without a value are", expr.span())),
            Err(error) => {
                let message = format!("{}, so this is left out", error.message);
                Err(Diagnostic::warning(code::UNKNOWN_OUTPUT, message, error.span))
            }
        }
    }

    /// Takes note of an output to compute. Returns its name.
    fn derive(
        &mut self,
        text: &str,
        value: DerivedValue,
        span: Span,
        analysis: Option<&'static str>,
    ) -> Result<String, Diagnostic> {
        if analysis.is_some_and(|name| !matches!(name, "op" | "dc" | "tran")) {
            let what = "expressions and device quantities in small-signal results are";
            return Err(unsupported(what, span));
        }
        let name: String = text.chars().filter(|letter| !letter.is_whitespace()).collect();
        if !self.requests.derived.iter().any(|known| known.name == name) {
            self.requests.derived.push(Derived { name: name.clone(), value, span });
        }
        Ok(name)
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
                let message = format!("there is no node `{node}`, so this is left out");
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
                let message = format!("{message}, so this is left out");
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
    let message = format!("{what} not supported here, so this is left out");
    Diagnostic::warning(code::UNKNOWN_OUTPUT, message, span)
}
