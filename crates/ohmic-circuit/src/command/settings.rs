//! `.options`, `.temp` and `.global`.

use ohmic_device::Integration;
use ohmic_syntax::{Arg, Command, Statement, Value, Word};

use crate::CELSIUS;
use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

/// Options of ngspice that have no counterpart here.
const IGNORED: [&str; 45] = [
    "acct",
    "autostop",
    "badmos3",
    "bypass",
    "chgtol2",
    "convlimit",
    "cptime",
    "cshunt",
    "defad",
    "defas",
    "defl",
    "defm",
    "defw",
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
    "rshunt",
    "savecurrents",
    "seed",
    "sparse",
    "srcsteps",
];

impl Elaborator {
    /// Applies the settings among the statements of the main circuit.
    pub(crate) fn settings(&mut self, scope: ScopeId, active: &[&Statement]) {
        for statement in active {
            let Statement::Command(command) = statement else { continue };
            match command.name.text.as_str() {
                "options" | "option" | "opt" => self.set_options(scope, command),
                "temp" => self.set_temperature(scope, command),
                "global" => self.set_globals(command),
                _ => {}
            }
        }
    }

    fn set_options(&mut self, scope: ScopeId, command: &Command) {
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

    fn set_option(&mut self, scope: ScopeId, name: &Word, values: &[Value]) {
        let option = name.text.as_str();
        match option {
            "method" => return self.set_method(name, values),
            "reltol" | "abstol" | "vntol" | "chgtol" | "trtol" | "gmin" | "itl1" | "itl2"
            | "itl4" | "maxord" | "temp" | "tnom" => {}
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
            "gmin" => (number < 0.0).then_some("zero or more"),
            _ => (number <= 0.0).then_some("greater than zero"),
        };
        if let Some(rule) = problem {
            let message = format!("the option `{option}` is {number}, but it must be {rule}");
            return self.scopes.error(code::BAD_VALUE, message, value.span());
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
            "maxord" => options.max_order = number as u32,
            "temp" => options.temperature = number + CELSIUS,
            _ => options.nominal_temperature = number + CELSIUS,
        }
    }

    fn set_method(&mut self, name: &Word, values: &[Value]) {
        let method = match values {
            [Value::Word(word)] => match word.text.as_str() {
                "trap" | "trapezoidal" => Some(Integration::Trapezoidal),
                "gear" => Some(Integration::Gear),
                _ => None,
            },
            _ => None,
        };
        match method {
            Some(method) => self.options.method = method,
            None => {
                let message = "the option `method` must be `trap` or `gear`";
                self.scopes.error(code::BAD_VALUE, message, name.span);
            }
        }
    }

    fn set_temperature(&mut self, scope: ScopeId, command: &Command) {
        let mut flat = Flat::new(&command.args);
        let (Some(value), 0, true) =
            (flat.positional.next(), flat.positional.len(), flat.assigned.is_empty())
        else {
            let message = "`.temp` takes one temperature; use `.dc temp` for several";
            return self.scopes.error(code::BAD_COMMAND, message, command.name.span);
        };
        let Some(celsius) = self.scopes.number(scope, &value) else { return };
        if celsius <= -CELSIUS {
            let message = format!("{celsius} °C is not above absolute zero");
            return self.scopes.error(code::BAD_VALUE, message, value.span());
        }
        self.options.temperature = celsius + CELSIUS;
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
