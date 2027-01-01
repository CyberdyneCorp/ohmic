//! `.options`, `.temp` and `.global`.

use ohmic_base::Span;
use ohmic_device::{GateChargeModel, Integration, Options};
use ohmic_syntax::{Arg, Command, Dialect, Statement, Value, Word, parse_number};

use super::additions;
use crate::CELSIUS;
use crate::args::Flat;
use crate::code;
use crate::draws::Seed;
use crate::elaborate::Elaborator;
use crate::request::{StepTarget, TEMPERATURE};
use crate::scope::ScopeId;
use crate::shrink;

/// Options of ngspice that have no counterpart here.
const IGNORED: [&str; 34] = [
    "badmos3",
    "chgtol2",
    "convlimit",
    "cptime",
    "defm",
    "dpolydegree",
    "gminsteps",
    "gshunt",
    "indverbosity",
    "itl3",
    "itl5",
    "itl6",
    "keepopinfo",
    "klu",
    "limpts",
    "limtim",
    "list",
    "lvlcod",
    "lvltim",
    "minbreak",
    "mu",
    "newtrunc",
    "noacct",
    "node",
    "noinit",
    "nomod",
    "nopage",
    "noopiter",
    "numdgt",
    "opts",
    "pivrel",
    "pivtol",
    "sparse",
    "srcsteps",
];

impl Elaborator {
    /// Applies the settings among the statements of the main circuit.
    pub(crate) fn settings(&mut self, scope: ScopeId, active: &[&Statement]) {
        self.set_seed(active);
        for statement in active {
            let Statement::Command(command) = statement else { continue };
            match command.name.text.as_str() {
                "options" | "option" | "opt" => self.set_options(scope, command),
                "temp" => self.set_temperature(scope, command),
                "global" => self.set_globals(command),
                "losses" => self.set_losses(scope, command),
                "ratings" => self.set_ratings(scope, command),
                _ => {}
            }
        }
    }

    fn set_options(&mut self, scope: ScopeId, command: &Command) {
        self.scopes.arguments(&command.args);
        for arg in &command.args {
            match arg {
                Arg::Assign(key, values) if key.arguments.is_empty() => {
                    self.set_option(scope, &key.name, values);
                }
                Arg::Value(Value::Word(word)) => self.set_option(scope, word, &[]),
                other => {
                    let message = "an option is written as `name=value`";
                    self.scopes.error(code::BAD_COMMAND, message, other.span());
                }
            }
        }
    }

    /// Whether a switch is on: it stands alone, or its value is not 0.
    fn is_on(&mut self, scope: ScopeId, values: &[Value]) -> bool {
        values.first().is_none_or(|value| self.scopes.number(scope, value) != Some(0.0))
    }

    /// Options that show more results: `savecurrents`, and `acct` and `seedinfo`, which not every
    /// program has.
    fn set_shown(&mut self, scope: ScopeId, name: &Word, values: &[Value]) {
        let is_on = self.is_on(scope, values);
        let option = name.text.as_str();
        if option == "savecurrents" {
            return self.requests.current_option = is_on.then_some(name.span);
        }
        if !self.scopes.context.shows_statistics {
            let message = format!("the option `{option}` only has an effect in `ohmic run`");
            return self.scopes.warn(code::OPTION_IGNORED, message, name.span);
        }
        match option {
            "acct" => self.requests.shows_usage = is_on,
            _ => self.requests.shows_seed = is_on,
        }
    }

    /// Netlists from a layout often have a scale of their own beside that of the models.
    fn set_scale(&mut self, scale: f64, span: Span) {
        if let Some(before) = self.given_scale.filter(|before| *before != scale) {
            let message = format!(
                "this scale of {scale} replaces an earlier one of {before}, and there is only one \
                 for the whole circuit"
            );
            self.scopes.warn(code::REPEATED_PARAMETER, message, span);
        }
        self.given_scale = Some(scale);
        self.scale = scale;
    }

    /// ngspice takes orders up to 6, but never uses one above 2 either.
    fn set_order(&mut self, order: u32, span: Span) {
        if order > Options::HIGHEST_ORDER {
            let message = format!(
                "the order of integration is 2, not {order}: higher ones let oscillations with \
                 little damping grow"
            );
            self.scopes.warn(code::OPTION_IGNORED, message, span);
        }
        self.options.max_order = order.min(Options::HIGHEST_ORDER);
    }

    fn set_option(&mut self, scope: ScopeId, name: &Word, values: &[Value]) {
        let option = name.text.as_str();
        match option {
            // It was set before any expression was evaluated.
            "seed" => return,
            "dialect" => return self.check_dialect(name, values),
            "method" | "moscharge" => return self.set_choice(name, values),
            "parhier" | "scalm" if self.scopes.dialect == Dialect::Hspice => {
                return self.set_hspice_option(name, values);
            }
            "reltol" | "abstol" | "vntol" | "chgtol" | "trtol" | "gmin" | "itl1" | "itl2"
            | "itl4" | "maxord" | "temp" | "tnom" | "wnflag" | "scale" | "xmu" | "ramptime" => {}
            "interp" => return self.options.even_times = self.is_on(scope, values),
            "bypass" => return self.options.bypass = self.is_on(scope, values),
            "acct" | "seedinfo" | "savecurrents" => return self.set_shown(scope, name, values),
            "autostop" => {
                return self.requests.stops_when_measured = self.is_on(scope, values);
            }
            "warn" if values.is_empty() => return self.scopes.checks_ratings = true,
            "warn" | "maxwarns" => {}
            _ if self.scopes.dialect == Dialect::Pspice && option.starts_with("dig") => {
                return self.set_digital_option(scope, name, values);
            }
            _ if additions::NAMES.contains(&option) || shrink::NAMES.contains(&option) => {}
            _ if IGNORED.contains(&option) => {
                let message = format!("the option `{option}` has no effect here");
                return self.scopes.warn(code::OPTION_IGNORED, message, name.span);
            }
            _ => {
                let message = format!("there is no option `{option}`");
                return self.scopes.warn(code::UNKNOWN_OPTION, message, name.span);
            }
        }
        let [value] = values else {
            let message = format!("the option `{option}` needs one value");
            return self.scopes.error(code::BAD_VALUE, message, name.span);
        };
        let Some(number) = self.scopes.number(scope, value) else { return };
        let problem = match option {
            "temp" | "tnom" => (number <= -CELSIUS).then_some("above absolute zero"),
            "maxord" => (!is_whole(number, 1.0, 6.0)).then_some("a whole number from 1 to 6"),
            "itl1" | "itl2" | "itl4" => {
                (!is_whole(number, 1.0, 1e9)).then_some("a whole number from 1")
            }
            // Without conductance across junctions the circuit may still be fine.
            "xmu" => (!(0.0..=0.5).contains(&number)).then_some("from 0 to 0.5"),
            "gmin" | "ramptime" | "rcfreq" | "rshunt" | "cshunt" | "rseries" | "defad"
            | "defas" => (number < 0.0).then_some("zero or more"),
            "rcerror" => (!(0.0..=1.0).contains(&number)).then_some("from 0 to 1"),
            "wnflag" | "warn" => (!is_whole(number, 0.0, 1.0)).then_some("0 or 1"),
            "maxwarns" => (!is_whole(number, 0.0, 1e9)).then_some("a whole number"),
            _ => (number <= 0.0).then_some("greater than zero"),
        };
        if let Some(rule) = problem {
            let message = format!("the option `{option}` is {number}, but it must be {rule}");
            return self.scopes.error(code::BAD_VALUE, message, value.span());
        }
        match option {
            "wnflag" => return self.bins_by_finger = Some(number != 0.0),
            "scale" => return self.set_scale(number, value.span()),
            "rcfreq" | "rcerror" => return self.shrink.set(option, number),
            "warn" => return self.scopes.checks_ratings = number != 0.0,
            "maxwarns" => return self.requests.most_warnings = Some(number as usize),
            _ if additions::NAMES.contains(&option) => return self.additions.set(option, number),
            _ => {}
        }
        let options = &mut self.options;
        match option {
            "reltol" => options.reltol = number,
            "abstol" => options.abstol = number,
            "vntol" => options.vntol = number,
            "chgtol" => options.chgtol = number,
            "trtol" => options.trtol = number,
            "gmin" => options.gmin = number,
            "itl1" => options.itl1 = number as u32,
            "itl2" => options.itl2 = number as u32,
            "itl4" => options.itl4 = number as u32,
            "xmu" => options.damping = number,
            "ramptime" => options.ramp_time = number,
            "maxord" => self.set_order(number as u32, value.span()),
            "temp" => options.temperature = number + CELSIUS,
            _ => options.nominal_temperature = number + CELSIUS,
        }
    }

    /// Reads `.options seed=5`, which every random function starts from.
    fn set_seed(&mut self, active: &[&Statement]) {
        let options = active.iter().filter_map(|statement| match statement {
            Statement::Command(command)
                if matches!(command.name.text.as_str(), "options" | "option" | "opt") =>
            {
                Some(command.args.iter())
            }
            _ => None,
        });
        for arg in options.flatten() {
            let (name, values) = match arg {
                Arg::Assign(key, values) if key.name.text == "seed" => (&key.name, &values[..]),
                Arg::Value(Value::Word(word)) if word.text == "seed" => (word, &[][..]),
                _ => continue,
            };
            let number = match values {
                [Value::Word(word)] => parse_number(&word.text),
                _ => None,
            };
            match number.filter(|number| is_whole(*number, 0.0, 1e15)) {
                Some(number) => {
                    self.scopes.seed = Seed::of_option(number as u64, &self.scopes.changes)
                }
                None => {
                    let message = "the option `seed` needs a whole number, such as `seed=5`";
                    self.scopes.error(code::BAD_VALUE, message, name.span);
                }
            }
        }
    }

    /// Checks `.options dialect=...`, which was obeyed before any statement was read.
    fn check_dialect(&mut self, name: &Word, values: &[Value]) {
        let written = match values {
            [Value::Word(word)] => word.text.parse::<Dialect>(),
            _ => Err("the option `dialect` needs one name, such as `pspice`".to_owned()),
        };
        let used = self.scopes.dialect;
        match written {
            Err(message) => self.scopes.error(code::BAD_VALUE, message, name.span),
            Ok(written) if written == used => {}
            Ok(written) if self.scopes.context.dialect.is_some() => {
                let message = format!("the dialect is {used} by request, not {written}");
                self.scopes.warn(code::OPTION_IGNORED, message, name.span);
            }
            Ok(_) => {
                let message = "`dialect` must stand once in the main netlist, on the same line as \
                               its `.options`";
                self.scopes.error(code::BAD_VALUE, message, name.span);
            }
        }
    }

    /// Options of HSPICE that change the circuit, so that none may be ignored.
    fn set_hspice_option(&mut self, name: &Word, values: &[Value]) {
        let value = match values {
            [Value::Word(word)] => word.text.as_str(),
            _ => "",
        };
        let message = match (name.text.as_str(), value) {
            ("parhier", "local") => return self.has_global_parameters = false,
            ("parhier", "global") => return self.has_global_parameters = true,
            ("parhier", _) => "the option `parhier` must be `local` or `global`".to_owned(),
            (_, value) if parse_number(value) == Some(1.0) => return,
            (option, _) => format!("the option `{option}` is not supported"),
        };
        self.scopes.error(code::BAD_VALUE, message, name.span);
    }

    /// Sets an option whose value is one of a few words.
    fn set_choice(&mut self, name: &Word, values: &[Value]) {
        let value = match values {
            [Value::Word(word)] => word.text.as_str(),
            _ => "",
        };
        let options = &mut self.options;
        let expected = match (name.text.as_str(), value) {
            ("method", "trap" | "trapezoidal") => {
                return options.method = Integration::Trapezoidal;
            }
            ("method", "gear") => return options.method = Integration::Gear,
            ("moscharge", "meyer") => return options.gate_charge = GateChargeModel::Meyer,
            ("moscharge", "conserving") => {
                return options.gate_charge = GateChargeModel::Conserving;
            }
            ("method", _) => "`trap` or `gear`",
            _ => "`meyer` or `conserving`",
        };
        let message = format!("the option `{}` must be {expected}", name.text);
        self.scopes.error(code::BAD_VALUE, message, name.span);
    }

    fn set_temperature(&mut self, scope: ScopeId, command: &Command) {
        let mut flat = Flat::new(&command.args);
        let is_list = flat.positional.len() > 1 && flat.assigned.is_empty();
        if is_list && !self.scopes.dialect.is_ngspice() {
            return self.step_temperature(scope, command, flat);
        }
        if is_list {
            let message = "`.temp` takes one temperature; as in ngspice this list has no effect. \
                           Use `.dc temp` or `.step temp` for several";
            return self.scopes.warn(code::COMMAND_IGNORED, message, command.name.span);
        }
        let (Some(value), 0, true) =
            (flat.positional.next(), flat.positional.len(), flat.assigned.is_empty())
        else {
            let message = "`.temp` takes one temperature";
            return self.scopes.error(code::BAD_COMMAND, message, command.name.span);
        };
        let Some(celsius) = self.scopes.number(scope, &value) else { return };
        if celsius <= -CELSIUS {
            let message = format!("{celsius} °C is not above absolute zero");
            return self.scopes.error(code::BAD_VALUE, message, value.span());
        }
        self.options.temperature = celsius + CELSIUS;
    }

    /// `.temp` with several values runs everything once for each.
    fn step_temperature(&mut self, scope: ScopeId, command: &Command, flat: Flat<'_>) {
        let target = StepTarget::Parameter(TEMPERATURE.to_owned());
        if self.requests.steps.iter().any(|step| step.target == target) {
            let message = "the temperature is already stepped";
            return self.scopes.error(code::BAD_COMMAND, message, command.name.span);
        }
        let values: Vec<_> =
            flat.positional.map(|value| self.scopes.number(scope, &value)).collect();
        let Some(values) = values.into_iter().collect::<Option<Vec<f64>>>() else { return };
        if self.add_step(target, Ok(values.clone()), command).is_some()
            && let Some(first) = values.first().filter(|celsius| **celsius > -CELSIUS)
        {
            self.options.temperature = first + CELSIUS;
        }
    }

    fn set_globals(&mut self, command: &Command) {
        let flat = Flat::new(&command.args);
        if flat.positional.len() == 0 || !flat.assigned.is_empty() {
            self.bad_command(command, "node ...");
            return;
        }
        for value in flat.positional {
            match value {
                Value::Word(word) => {
                    self.globals.insert(word.text);
                }
                other => {
                    let message = "expected the name of a node";
                    self.scopes.error(code::BAD_COMMAND, message, other.span());
                }
            }
        }
    }
}

fn is_whole(number: f64, lowest: f64, highest: f64) -> bool {
    number.fract() == 0.0 && (lowest..=highest).contains(&number)
}
