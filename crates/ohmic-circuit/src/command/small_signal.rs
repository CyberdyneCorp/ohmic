//! `.tf`, `.sens`, `.pz`, `.sp`, `.disto` and `.stb`.

use ohmic_base::{Diagnostic, Unknown};
use ohmic_device::{AnalysisSpec, Drive, Probe};
use ohmic_syntax::{Arg, Command, Value, Word};

use crate::args::{Flat, Positional};
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

const TF_USAGE: &str = "v(out[,reference])|i(source) source";
const SENS_USAGE: &str = "v(out[,reference])|i(source) [dc | ac dec|oct|lin points start stop]";
const STB_USAGE: &str = "source dec|oct|lin points start stop";
const PZ_USAGE: &str = "in in_reference out out_reference cur|vol pol|zer|pz";

impl Elaborator {
    pub(super) fn small_signal(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let analysis = match command.name.text.as_str() {
            "tf" => self.transfer_function(scope, command)?,
            "sens" => self.sensitivity(scope, command)?,
            "pz" => self.pole_zero(scope, command)?,
            "disto" => self.distortion(scope, command)?,
            "stb" => self.loop_gain(scope, command)?,
            _ => self.scattering(scope, command)?,
        };
        self.requests.analyses.push(analysis);
        Some(())
    }

    /// `.tf v(out[,reference]) source` or `.tf i(source) source`.
    fn transfer_function(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let (output, rest) = self.probe(scope, command, TF_USAGE)?;
        let mut flat = Flat::new(rest);
        let Some(Value::Word(source)) = flat.positional.next() else {
            self.bad_command(command, TF_USAGE)?;
            return None;
        };
        self.no_more(&flat)?;
        let found = self.elements.get(&source.text);
        if !found.is_some_and(|element| matches!(element.letter, 'v' | 'i')) && !self.incomplete {
            let message = format!("there is no independent source `{}`", source.text);
            self.scopes.error(code::BAD_REFERENCE, message, source.span);
            return None;
        }
        Some(AnalysisSpec::TransferFunction { output, source: source.text })
    }

    /// `.sens output`, `.sens output dc` or `.sens output ac dec points start stop`.
    fn sensitivity(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let (output, rest) = self.probe(scope, command, SENS_USAGE)?;
        let mut flat = Flat::new(rest);
        let sweep = match flat.positional.next() {
            None => None,
            Some(Value::Word(word)) if word.text == "dc" => None,
            Some(Value::Word(word)) if word.text == "ac" => {
                Some(self.frequencies(scope, command, &mut flat.positional)?)
            }
            Some(filter) => {
                let message = "`.sens` always covers every parameter";
                let error = Diagnostic::error(code::BAD_COMMAND, message, filter.span())
                    .with_help("choose the results to show with `.print sens`");
                self.scopes.reports.push(error);
                return None;
            }
        };
        self.no_more(&flat)?;
        Some(AnalysisSpec::Sensitivity { output, sweep })
    }

    /// `.pz in in_reference out out_reference cur|vol pol|zer|pz`.
    fn pole_zero(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let mut flat = Flat::new(&command.args);
        let [input, output] = [
            self.node_pair(scope, command, &mut flat.positional)?,
            self.node_pair(scope, command, &mut flat.positional)?,
        ];
        let mut keyword = || match flat.positional.next() {
            Some(Value::Word(word)) => word.text,
            _ => String::new(),
        };
        let drive = match keyword().as_str() {
            "cur" => Some(Drive::Current),
            "vol" => Some(Drive::Voltage),
            _ => None,
        };
        let wanted = match keyword().as_str() {
            "pol" => Some((true, false)),
            "zer" => Some((false, true)),
            "pz" => Some((true, true)),
            _ => None,
        };
        let (Some(drive), Some((poles, zeros))) = (drive, wanted) else {
            self.bad_command(command, PZ_USAGE)?;
            return None;
        };
        self.no_more(&flat)?;
        let same = output == input || output == [input[1], input[0]];
        if same && drive == Drive::Voltage {
            let message = "with `vol` the output cannot be the input itself";
            self.scopes.error(code::BAD_VALUE, message, command.text_span);
            return None;
        }
        Some(AnalysisSpec::PoleZero { input, output, drive, poles, zeros })
    }

    fn node_pair(
        &mut self,
        scope: ScopeId,
        command: &Command,
        args: &mut Positional,
    ) -> Option<[Unknown; 2]> {
        let mut nodes = [Unknown::GROUND; 2];
        for node in &mut nodes {
            let Some(Value::Word(word)) = args.next() else {
                self.bad_command(command, PZ_USAGE)?;
                return None;
            };
            *node = self.output_node(scope, &word.text, word.span)?;
        }
        if nodes[0] == nodes[1] {
            let message = "input and output each need two different nodes";
            self.scopes.error(code::BAD_VALUE, message, command.text_span);
            return None;
        }
        Some(nodes)
    }

    /// `.sp dec points start stop [1]`; the last number asks for noise.
    fn scattering(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let mut flat = Flat::new(&command.args);
        let sweep = self.frequencies(scope, command, &mut flat.positional)?;
        let noise = match flat.positional.next() {
            Some(value) => self.scopes.number(scope, &value)? != 0.0,
            None => false,
        };
        self.no_more(&flat)?;
        Some(AnalysisSpec::Scattering { sweep, noise })
    }

    /// `.disto dec points start stop [f2/f1]`.
    fn distortion(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let mut flat = Flat::new(&command.args);
        let sweep = self.frequencies(scope, command, &mut flat.positional)?;
        let ratio = match flat.positional.next() {
            Some(value) => {
                let ratio = self.scopes.number(scope, &value)?;
                if !(ratio > 0.0 && ratio < 1.0) {
                    let message = "the ratio of the frequencies must lie between 0 and 1";
                    self.scopes.error(code::BAD_VALUE, message, value.span());
                    return None;
                }
                Some(ratio)
            }
            None => None,
        };
        self.no_more(&flat)?;
        Some(AnalysisSpec::Distortion { sweep, ratio })
    }

    /// `.stb source dec points start stop`.
    fn loop_gain(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let mut flat = Flat::new(&command.args);
        let Some(Value::Word(source)) = flat.positional.next() else {
            self.bad_command(command, STB_USAGE)?;
            return None;
        };
        let sweep = self.frequencies(scope, command, &mut flat.positional)?;
        self.no_more(&flat)?;
        let is_voltage = self.elements.get(&source.text).is_some_and(|found| found.letter == 'v');
        if !is_voltage && !self.incomplete {
            let message = format!("there is no voltage source `{}`", source.text);
            let error = Diagnostic::error(code::BAD_REFERENCE, message, source.span);
            let help = "put a source of 0 V into the wire that carries the signal of the loop, \
                        such as `Vloop a b 0`";
            self.scopes.reports.push(error.with_help(help));
            return None;
        }
        Some(AnalysisSpec::Stability { source: source.text, sweep })
    }

    /// Reads `v(a)`, `v(a,b)` or `i(source)` and returns what follows.
    fn probe<'a>(
        &mut self,
        scope: ScopeId,
        command: &'a Command,
        usage: &str,
    ) -> Option<(Probe, &'a [Arg])> {
        let Some((Arg::Group(output), rest)) = command.args.split_first() else {
            self.bad_command(command, usage)?;
            return None;
        };
        let names = Flat::new(&output.args).positional;
        let function = output.name.as_ref().map_or("", |name: &Word| name.text.as_str());
        let probe = match (function, names.len(), names.word(0)) {
            ("v", 1 | 2, Some(first)) => {
                let plus = self.output_node(scope, first, output.span)?;
                let minus = self.output_node(scope, names.word(1).unwrap_or("0"), output.span)?;
                if plus == minus {
                    let message = "this voltage is always zero";
                    self.scopes.error(code::BAD_VALUE, message, output.span);
                    return None;
                }
                Probe::Voltage([plus, minus])
            }
            ("i", 1, Some(element)) => match self.measured(scope, element, output.span) {
                Ok((branch, _)) => Probe::Current(branch),
                Err(error) => {
                    self.missing(error);
                    return None;
                }
            },
            _ => {
                self.bad_command(command, usage)?;
                return None;
            }
        };
        Some((probe, rest))
    }
}
