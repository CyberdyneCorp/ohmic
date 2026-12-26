//! `.data` tables and the `sweep` that HSPICE lets follow an analysis.

use std::collections::HashMap;

use ohmic_base::{Dialect, Span};
use ohmic_syntax::{Arg, Command, Value, Word};

use super::step::{Spacing, check, range};
use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::request::{StepTarget, Sweep, TEMPERATURE};
use crate::scope::ScopeId;

/// What a sweep changes, and the values at each of its points.
#[derive(Clone, PartialEq)]
pub(crate) struct Rows {
    targets: Vec<StepTarget>,
    rows: Vec<Vec<f64>>,
}

/// The tables of the netlist by name. One with a mistake has no rows.
pub(crate) type Tables = HashMap<String, Option<Rows>>;

impl Rows {
    /// Every combination of two sets of points. Those of `self` vary fastest.
    fn times(self, slow: &Self) -> Self {
        let join = |outer: &Vec<f64>| {
            let outer = outer.clone();
            self.rows.iter().map(move |inner| [&inner[..], &outer].concat())
        };
        let rows = slow.rows.iter().flat_map(join).collect();
        Self { targets: [self.targets.clone(), slow.targets.clone()].concat(), rows }
    }
}

/// An analysis of HSPICE without its sweep, and the arguments of the sweep.
pub(super) fn split_sweep(command: &Command, dialect: Dialect) -> (Command, Option<Vec<Arg>>) {
    let is_sweep = |arg: &Arg| matches!(arg, Arg::Value(Value::Word(word)) if word.text == "sweep");
    let mut command = command.clone();
    let place = command.args.iter().position(is_sweep).filter(|_| dialect == Dialect::Hspice);
    let sweep = place.map(|place| {
        let sweep = command.args.split_off(place + 1);
        command.args.pop();
        sweep
    });
    (command, sweep)
}

/// The name in `data=name`, if that is what stands first.
pub(super) fn named_table(args: &[Arg]) -> Option<(&Word, &[Arg])> {
    match args {
        [Arg::Assign(key, values), rest @ ..] if key.name.text == "data" => match &values[..] {
            [Value::Word(name)] => Some((name, rest)),
            _ => None,
        },
        _ => None,
    }
}

impl Elaborator {
    /// Reads every `.data` block, so that an analysis may stand before its table.
    pub(super) fn read_tables<'a>(
        &mut self,
        commands: impl Iterator<Item = (ScopeId, &'a Command)>,
    ) {
        let mut tables = Tables::new();
        for (scope, command) in commands.filter(|(_, command)| command.name.text == "data") {
            let mut flat = Flat::new(&command.args);
            let Some(Value::Word(name)) = flat.positional.next() else {
                self.bad_command(command, "name parameter ... value ...");
                continue;
            };
            let rows = self.data_table(scope, command, flat);
            if tables.insert(name.text.clone(), rows).is_some() {
                let message = format!("there is already a table `{}`", name.text);
                self.scopes.error(code::DUPLICATE_DEFINITION, message, name.span);
            }
        }
        self.requests.tables = tables;
    }

    /// The parameters of a table and its values, which fill one row after
    /// another wherever the lines end.
    fn data_table(
        &mut self,
        scope: ScopeId,
        command: &Command,
        mut flat: Flat<'_>,
    ) -> Option<Rows> {
        if let Some("mer" | "lam") = flat.positional.word(0) {
            let message = "a `.data` table from other files is not supported; write its rows here";
            self.scopes.error(code::UNSUPPORTED, message, command.name.span);
            return None;
        }
        let mut targets = Vec::new();
        while let Some(Value::Word(name)) = flat.positional.peek(0)
            && name.text.starts_with(|first: char| first.is_alphabetic() || first == '_')
        {
            let name = name.clone();
            flat.positional.next();
            let target = self.table_target(scope, &name)?;
            if targets.contains(&target) {
                let message = format!("the table already has a column `{}`", name.text);
                self.scopes.error(code::BAD_COMMAND, message, name.span);
                return None;
            }
            targets.push(target);
        }
        let mut values = Vec::new();
        for value in flat.positional.by_ref() {
            values.push(self.scopes.number(scope, &value)?);
        }
        self.no_more(&flat)?;
        if targets.is_empty() || values.is_empty() {
            self.bad_command(command, "name parameter ... value ...")?;
        }
        if values.len() % targets.len() != 0 {
            let message = format!(
                "the table has {} parameters, but its {} values do not fill whole rows",
                targets.len(),
                values.len()
            );
            self.scopes.error(code::BAD_VALUE, message, command.name.span);
            return None;
        }
        let rows = values.chunks(targets.len()).map(<[f64]>::to_vec).collect();
        self.checked(Rows { targets, rows }, command.name.span)
    }

    fn table_target(&mut self, scope: ScopeId, name: &Word) -> Option<StepTarget> {
        match name.text.as_str() {
            "temp" | TEMPERATURE => Some(StepTarget::Parameter(TEMPERATURE.to_owned())),
            _ => self.step_parameter(scope, name),
        }
    }

    /// The points that follow the word `sweep`.
    pub(super) fn sweep(
        &mut self,
        scope: ScopeId,
        command: &Command,
        args: &[Arg],
    ) -> Option<Rows> {
        if let Some((name, rest)) = named_table(args) {
            self.no_more(&Flat::new(rest))?;
            return self.named_rows(name);
        }
        let usage = "... sweep data=table` or `... sweep name start stop step` or `... sweep name \
                     lin|dec|oct points start stop` or `... sweep name poi count value ...";
        let (name, rest) = match args {
            [Arg::Assign(key, _), ..] => {
                let message = format!("`sweep {}=` is not supported", key.name.text);
                self.scopes.error(code::UNSUPPORTED, message, key.name.span);
                return None;
            }
            [Arg::Value(Value::Word(name)), rest @ ..] => (name, rest),
            _ => {
                self.bad_command(command, usage)?;
                return None;
            }
        };
        let target = self.sweep_target(scope, name)?;
        let (spacing, rest) = match rest {
            [Arg::Value(Value::Word(word)), after @ ..]
                if matches!(word.text.as_str(), "lin" | "dec" | "oct" | "poi") =>
            {
                (word.text.as_str(), after)
            }
            _ => ("", rest),
        };
        let mut numbers = Vec::new();
        for arg in rest {
            let Some(value) = limit(arg) else {
                self.bad_command(command, usage)?;
                return None;
            };
            numbers.push(self.scopes.number(scope, value)?);
        }
        let values = match (spacing, &numbers[..]) {
            ("", &[start, stop, step]) => range(start, stop, step, Spacing::Increment),
            ("lin", &[points, start, stop]) => evenly(points, start, stop),
            ("dec", &[points, start, stop]) => range(start, stop, points, Spacing::Factor(10.0)),
            ("oct", &[points, start, stop]) => range(start, stop, points, Spacing::Factor(2.0)),
            ("poi", [count, values @ ..]) if *count == values.len() as f64 && *count > 0.0 => {
                Ok(values.to_vec())
            }
            _ => {
                self.bad_command(command, usage)?;
                return None;
            }
        };
        match values {
            Ok(values) => {
                let rows = values.into_iter().map(|value| vec![value]).collect();
                self.checked(Rows { targets: vec![target], rows }, name.span)
            }
            Err(message) => {
                self.scopes.error(code::BAD_VALUE, message, name.span);
                None
            }
        }
    }

    /// The rows of the table `name`. `None` means that an error was reported.
    pub(super) fn named_rows(&mut self, name: &Word) -> Option<Rows> {
        let table = self.requests.tables.get(&name.text);
        if table.is_none() {
            let message = format!("there is no `.data` table `{}`", name.text);
            self.scopes.error(code::BAD_REFERENCE, message, name.span);
        }
        table?.clone()
    }

    /// A parameter goes before an element of the same name.
    fn sweep_target(&mut self, scope: ScopeId, name: &Word) -> Option<StepTarget> {
        let is_temperature = matches!(name.text.as_str(), "temp" | TEMPERATURE);
        if is_temperature || self.scopes.defines(scope, &name.text) {
            return self.table_target(scope, name);
        }
        self.step_device(name)
    }

    /// Reports too many points and impossible temperatures.
    fn checked(&mut self, rows: Rows, span: Span) -> Option<Rows> {
        let limit = self.scopes.context.limits.step_values;
        let count = rows.rows.len() * rows.targets.len();
        let problem = if count > limit {
            Some(format!("this sweep gives more than {limit} values"))
        } else {
            let column = |at: usize| rows.rows.iter().map(|row| row[at]).collect();
            let mut targets = rows.targets.iter().enumerate();
            targets.find_map(|(at, target)| check(target, column(at)).err())
        };
        let Some(message) = problem else { return Some(rows) };
        self.scopes.error(code::BAD_VALUE, message, span);
        None
    }

    /// Notes that the last analysis runs at these points. Analyses with the
    /// same sweep share its points.
    pub(super) fn add_sweep(
        &mut self,
        fast: Option<Rows>,
        slow: Option<Rows>,
        span: Span,
    ) -> Option<()> {
        let count = |rows: &Option<Rows>| rows.as_ref().map_or(1, |rows| rows.rows.len());
        let limit = self.scopes.context.limits.step_values;
        let used: usize = self.requests.sweeps.iter().map(|sweep| sweep.rows.len()).sum();
        if used.saturating_add(count(&fast).saturating_mul(count(&slow))) > limit {
            let message = format!("the sweeps give more than {limit} points");
            self.scopes.error(code::BAD_VALUE, message, span);
            return None;
        }
        let Rows { targets, rows } = match (fast, slow) {
            (Some(fast), Some(slow)) => fast.times(&slow),
            (Some(rows), None) | (None, Some(rows)) => rows,
            (None, None) => return Some(()),
        };
        if let Some(twice) = targets.iter().enumerate().find(|(at, t)| targets[..*at].contains(t)) {
            let message = format!("this analysis sweeps `{}` twice", twice.1);
            self.scopes.error(code::BAD_COMMAND, message, span);
            return None;
        }
        let analysis = self.requests.analyses.len() - 1;
        let mut known = self.requests.sweeps.iter_mut();
        match known.find(|known| known.targets == targets && known.rows == rows) {
            Some(known) => known.analyses.push(analysis),
            None => {
                self.requests.sweeps.push(Sweep { targets, rows, analyses: vec![analysis], span })
            }
        }
        Some(())
    }

    /// Reports what both a sweep and a statement for every analysis change.
    pub(super) fn check_sweeps(&mut self) {
        let stepped: Vec<_> = self.requests.steps.iter().map(|step| step.target.clone()).collect();
        for sweep in &self.requests.sweeps {
            if let Some(target) = sweep.targets.iter().find(|target| stepped.contains(target)) {
                let message = format!("`{target}` is already stepped for every analysis");
                self.scopes.error(code::BAD_COMMAND, message, sweep.span);
            }
        }
    }
}

/// A number of a sweep, which HSPICE lets one write as `start=0`.
fn limit(arg: &Arg) -> Option<&Value> {
    match arg {
        Arg::Value(value) => Some(value),
        Arg::Assign(key, values) => match (key.name.text.as_str(), &values[..]) {
            ("start" | "stop" | "step", [value]) => Some(value),
            _ => None,
        },
        _ => None,
    }
}

/// `points` values from `start` to `stop`.
fn evenly(points: f64, start: f64, stop: f64) -> Result<Vec<f64>, String> {
    if points < 2.0 || points.fract() != 0.0 {
        return Err("`lin` needs the number of points, from 2, before the start and stop".into());
    }
    range(start, stop, (stop - start) / (points - 1.0), Spacing::Increment)
}
