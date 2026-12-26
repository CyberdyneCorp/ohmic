//! `.op`, `.dc`, `.tran`, `.ac` and `.noise`.

use std::num::NonZeroU32;

use ohmic_base::{Dialect, Span, Unknown};
use ohmic_device::{AnalysisSpec, DcSweep, FrequencySweep, SweepScale};
use ohmic_syntax::{Arg, Command, Value, Word};

use super::sweep::{named_table, split_sweep};
use crate::args::{Flat, Positional};
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

/// Most points per decade, per octave or in total.
const MAX_POINTS: f64 = 1e8;

/// Steps of a transient analysis for which `PSpice` or `LTspice` gives none.
const DEFAULT_STEPS: f64 = 1000.0;

impl Elaborator {
    pub(super) fn analysis(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let (command, mut sweep) = split_sweep(command, self.scopes.dialect);
        let command = &command;
        let is_dc = command.name.text == "dc" && self.scopes.dialect == Dialect::Hspice;
        let table = named_table(&command.args).filter(|_| is_dc);
        let analysis = match command.name.text.as_str() {
            "op" => {
                self.no_more(&Flat::new(&command.args))?;
                AnalysisSpec::Op
            }
            "dc" => match table {
                // One operating point for each row.
                Some((_, rest)) => {
                    self.no_more(&Flat::new(rest))?;
                    AnalysisSpec::Op
                }
                None => self.dc(scope, command)?,
            },
            "tran" => self.transient(scope, command)?,
            "ac" => {
                self.forbid_table(command)?;
                let mut flat = Flat::new(&command.args);
                let sweep = self.frequencies(scope, command, &mut flat.positional)?;
                self.no_more(&flat)?;
                AnalysisSpec::Ac(sweep)
            }
            _ if sweep.is_none() && self.follows_ac(command) => {
                // `.noise` runs with `.ac`, and so at the points of its sweep.
                let (frequencies, points) = self.sweep_of_ac(command)?;
                sweep = points;
                self.noise(scope, command, Some(frequencies))?
            }
            _ => self.noise(scope, command, None)?,
        };
        let is_noise = matches!(analysis, AnalysisSpec::Noise { .. }) && !self.follows_ac(command);
        let fast = match table {
            Some((name, _)) => Some(self.named_rows(name)?),
            None => None,
        };
        let slow = match sweep {
            Some(_) if is_noise || command.name.text == "op" => {
                let message = format!(
                    "`.{0}` takes no `sweep`; use `.step`, or sweep `.ac`",
                    command.name.text
                );
                self.scopes.error(code::UNSUPPORTED, message, command.name.span);
                return None;
            }
            Some(args) => Some(self.sweep(scope, command, &args)?),
            None => None,
        };
        self.requests.analyses.push(analysis);
        self.add_sweep(fast, slow, command.name.span)
    }

    /// Reports `data=` in place of the times or frequencies of an analysis.
    fn forbid_table(&mut self, command: &Command) -> Option<()> {
        let Some((name, _)) = named_table(&command.args) else { return Some(()) };
        let message = format!(
            "`.{}` cannot take its points from `data`; give them here and put `sweep` before `data`",
            command.name.text
        );
        self.scopes.error(code::UNSUPPORTED, message, name.span);
        None
    }

    /// Drops the word `lin` of `PSpice` before a sweep, or before its limits,
    /// and reports the spacings that `.dc` does not have here.
    fn sweep_spacing(&mut self, flat: &mut Flat<'_>) -> Option<()> {
        if self.scopes.dialect == Dialect::Ngspice {
            return Some(());
        }
        match flat.positional.word(0) {
            Some("lin") => {
                flat.positional.next();
            }
            Some(word @ ("dec" | "oct" | "list" | "param" | "poi" | "data")) => {
                let message = format!("`{word}` in `.dc` is not supported; use `.step` instead");
                let span = flat.positional.peek(0).map(Value::span)?;
                self.scopes.error(code::UNSUPPORTED, message, span);
                return None;
            }
            _ => {}
        }
        Some(())
    }

    /// `.dc name start stop step [name start stop step ...]`.
    fn dc(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let mut flat = Flat::new(&command.args);
        let mut sweeps = Vec::new();
        let dialect = self.scopes.dialect;
        while flat.positional.len() > 0 {
            self.sweep_spacing(&mut flat)?;
            let target = flat.positional.next()?;
            let Value::Word(target) = target else {
                self.bad_command(command, "source start stop step")?;
                return None;
            };
            let counts = dialect == Dialect::Hspice && flat.positional.word(0) == Some("lin");
            self.sweep_spacing(&mut flat)?;
            let mut limits = [0.0; 3];
            for limit in &mut limits {
                let Some(value) = flat.positional.next() else {
                    self.bad_command(command, "source start stop step")?;
                    return None;
                };
                *limit = self.scopes.number(scope, &value)?;
            }
            let [start, stop, step] =
                if counts { self.counted_sweep(limits, &target)? } else { limits };
            if start != stop && (step == 0.0 || (stop > start) != (step > 0.0)) {
                let message = format!("steps of {step} do not lead from {start} to {stop}");
                self.scopes.error(code::BAD_VALUE, message, target.span);
                return None;
            }
            self.check_sweep_target(&target)?;
            sweeps.push(DcSweep { target: target.text, start, stop, step });
        }
        self.no_more(&flat)?;
        if sweeps.is_empty() {
            self.bad_command(command, "source start stop step")?;
        }
        Some(AnalysisSpec::Dc(sweeps))
    }

    /// Start, stop and step of `lin points start stop`, which HSPICE writes
    /// after the name of the source.
    fn counted_sweep(&mut self, limits: [f64; 3], target: &Word) -> Option<[f64; 3]> {
        let [points, start, stop] = limits;
        if !(2.0..=MAX_POINTS).contains(&points) || points.fract() != 0.0 {
            let message = "`lin` needs the number of points, from 2, before the start and the stop";
            self.scopes.error(code::BAD_VALUE, message, target.span);
            return None;
        }
        Some([start, stop, (stop - start) / (points - 1.0)])
    }

    fn check_sweep_target(&mut self, target: &Word) -> Option<()> {
        let message = match self.elements.get(&target.text) {
            Some(element) if matches!(element.letter, 'v' | 'i' | 'r') => return Some(()),
            None if target.text == "temp" => return Some(()),
            None if self.incomplete => return Some(()),
            Some(_) => {
                format!("`{}` cannot be swept; use a source, a resistor or `temp`", target.text)
            }
            None => format!("there is no source or resistor `{}` to sweep", target.text),
        };
        self.scopes.error(code::BAD_REFERENCE, message, target.span);
        None
    }

    /// `.tran step stop [start [largest step]] [uic]`.
    pub(super) fn transient(&mut self, scope: ScopeId, command: &Command) -> Option<AnalysisSpec> {
        let (command, _) = split_sweep(command, self.scopes.dialect);
        let command = &command;
        self.forbid_table(command)?;
        let mut flat = Flat::new(&command.args);
        let dialect = self.scopes.dialect;
        let is_uic = |value: &Value| {
            matches!(value, Value::Word(word) if word.text == "uic"
                || word.text == "skipbp" && dialect == Dialect::Pspice)
        };
        let uic = flat.positional.iter().any(is_uic);
        flat.positional.retain(|value| !is_uic(value));
        // `LTspice` can do without the step.
        let is_short = dialect == Dialect::Ltspice && flat.positional.len() == 1;
        if dialect == Dialect::Hspice && flat.positional.len() > 2 {
            let message = "in HSPICE, values after the stop time are the step and stop of another \
                           part of the analysis, which is not supported";
            self.scopes.error(code::UNSUPPORTED, message, command.text_span);
            return None;
        }
        if !is_short && !(2..=4).contains(&flat.positional.len()) {
            self.bad_command(command, "step stop [start [max_step]] [uic]")?;
        }
        let mut times = Vec::new();
        for value in flat.positional.by_ref() {
            times.push(self.scopes.number(scope, &value));
        }
        self.no_more(&flat)?;
        let times = times.into_iter().collect::<Option<Vec<f64>>>()?;
        let (mut step, stop) = if is_short { (0.0, times[0]) } else { (times[0], times[1]) };
        let start = times.get(2).copied().unwrap_or(0.0);
        // Zero stands for the default, as when it is only there to fill a gap.
        let max_step = times.get(3).copied().filter(|step| *step != 0.0);
        if step == 0.0 && dialect.reads_pspice_models() {
            step = max_step.filter(|step| *step > 0.0).unwrap_or(stop / DEFAULT_STEPS);
        }
        let problem = if step <= 0.0 {
            "the step must be greater than zero"
        } else if stop <= 0.0 {
            "the stop time must be greater than zero"
        } else if start < 0.0 || start >= stop {
            "the start time must lie between zero and the stop time"
        } else if max_step.is_some_and(|step| step < 0.0) {
            "the largest step cannot be negative"
        } else {
            return Some(AnalysisSpec::Tran { step, stop, start, max_step, uic });
        };
        self.scopes.error(code::BAD_VALUE, problem, command.text_span);
        None
    }

    /// `dec points start stop`, or the same with `oct` or `lin`.
    pub(super) fn frequencies(
        &mut self,
        scope: ScopeId,
        command: &Command,
        args: &mut Positional,
    ) -> Option<FrequencySweep> {
        let scale = match args.next() {
            Some(Value::Word(word)) => match word.text.as_str() {
                "dec" => Some(SweepScale::Decade),
                "oct" => Some(SweepScale::Octave),
                "lin" => Some(SweepScale::Linear),
                _ => None,
            },
            _ => None,
        };
        let (Some(scale), true) = (scale, args.len() >= 3) else {
            let before = match command.name.text.as_str() {
                "noise" => "v(out) source ",
                "pnoise" => "v(out) [source] ",
                "sens" => "v(out) ac ",
                _ => "",
            };
            self.bad_command(command, &format!("{before}dec|oct|lin points start stop"))?;
            return None;
        };
        let mut numbers = [0.0; 3];
        for (number, value) in numbers.iter_mut().zip(args) {
            *number = self.scopes.number(scope, &value)?;
        }
        let [points, start, stop] = numbers;
        let problem = if !(1.0..=MAX_POINTS).contains(&points) || points.fract() != 0.0 {
            "the number of points must be a whole number from 1"
        } else if start < 0.0 || (start == 0.0 && scale != SweepScale::Linear) {
            "the first frequency must be greater than zero"
        } else if stop < start {
            "the last frequency is below the first"
        } else {
            return Some(FrequencySweep { scale, points: points as u32, start, stop });
        };
        self.scopes.error(code::BAD_VALUE, problem, command.text_span);
        None
    }

    /// Whether a `.noise` leaves its frequencies to `.ac`, as in `PSpice` and
    /// HSPICE: `.noise v(out) source [points per summary]`.
    fn follows_ac(&self, command: &Command) -> bool {
        let words = Flat::new(command.args.get(1..).unwrap_or_default()).positional;
        matches!(self.scopes.dialect, Dialect::Pspice | Dialect::Hspice)
            && !matches!(words.word(1), Some("dec" | "oct" | "lin"))
    }

    /// The frequencies of `.ac` and the arguments of its `sweep`.
    fn sweep_of_ac(&mut self, noise: &Command) -> Option<(FrequencySweep, Option<Vec<Arg>>)> {
        let Some((scope, command)) = self.requests.ac.clone() else {
            let message = "this takes the frequencies of `.ac`, and there is none";
            self.scopes.error(code::BAD_COMMAND, message, noise.name.span);
            return None;
        };
        let (command, sweep) = split_sweep(&command, self.scopes.dialect);
        self.forbid_table(&command)?;
        let mut args = Flat::new(&command.args).positional;
        Some((self.frequencies(scope, &command, &mut args)?, sweep))
    }

    /// `.noise v(out[,reference]) source dec points start stop`, or without
    /// the frequencies if those of `.ac` are `given`.
    fn noise(
        &mut self,
        scope: ScopeId,
        command: &Command,
        given: Option<FrequencySweep>,
    ) -> Option<AnalysisSpec> {
        let usage = "v(out) source dec|oct|lin points start stop";
        let (nodes, rest) = self.noise_output(scope, command, usage)?;
        let mut flat = Flat::new(rest);
        let Some(Value::Word(source)) = flat.positional.next() else {
            self.bad_command(command, usage)?;
            return None;
        };
        self.check_noise_source(&source)?;
        let sweep = match given {
            Some(sweep) => sweep,
            None => self.frequencies(scope, command, &mut flat.positional)?,
        };
        let summary = match flat.positional.next() {
            Some(points) => self.count(scope, &points, "the number of points per summary", 0)?,
            None => 0,
        };
        // PSpice and HSPICE only thin out a listing, and the results are complete.
        let is_listing = matches!(self.scopes.dialect, Dialect::Pspice | Dialect::Hspice);
        let summary = if is_listing { summary.min(1) } else { summary };
        self.no_more(&flat)?;
        let summary = NonZeroU32::new(summary);
        Some(AnalysisSpec::Noise { output: nodes, source: source.text, sweep, summary })
    }

    /// The `v(out[,reference])` that `.noise` and `.pnoise` begin with, and the
    /// arguments after it.
    pub(super) fn noise_output<'a>(
        &mut self,
        scope: ScopeId,
        command: &'a Command,
        usage: &str,
    ) -> Option<([Unknown; 2], &'a [Arg])> {
        let Some((Arg::Group(output), rest)) = command.args.split_first() else {
            self.bad_command(command, usage)?;
            return None;
        };
        let names = Flat::new(&output.args).positional;
        let is_voltage = output.name.as_ref().is_some_and(|name| name.text == "v");
        let (Some(first), true) = (names.word(0), is_voltage && names.len() <= 2) else {
            self.bad_command(command, usage)?;
            return None;
        };
        let second = names.word(1).unwrap_or("0");
        let mut nodes = [Unknown::GROUND; 2];
        for (node, name) in nodes.iter_mut().zip([first, second]) {
            *node = self.output_node(scope, name, output.span)?;
        }
        Some((nodes, rest))
    }

    /// Reports a source that input noise cannot refer to.
    pub(super) fn check_noise_source(&mut self, source: &Word) -> Option<()> {
        let is_source = |letter: char| matches!(letter, 'v' | 'i');
        let found = self.elements.get(&source.text);
        if !found.is_some_and(|element| is_source(element.letter)) && !self.incomplete {
            let message = format!("there is no independent source `{}`", source.text);
            self.scopes.error(code::BAD_REFERENCE, message, source.span);
            return None;
        }
        Some(())
    }

    pub(super) fn output_node(
        &mut self,
        scope: ScopeId,
        name: &str,
        span: Span,
    ) -> Option<ohmic_base::Unknown> {
        match self.locate(scope, name) {
            Ok(node) => Some(node),
            Err(_) => {
                let message = format!("there is no node `{name}`");
                self.missing(ohmic_base::Diagnostic::error(code::UNKNOWN_NODE, message, span));
                None
            }
        }
    }
}
