//! `ohmic optimize`.

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use ohmic_base::{CancelToken, Dialect};
use ohmic_session::TEMPERATURE;
use ohmic_session::optimize::{Ending, OptimizeSettings, Optimum, Scale, Variable};
use ohmic_session::verify::{Verification, with_unit};

use crate::args::{Language, Messages, quoted};
use crate::commands::{counted, stop_on_interrupt};
use crate::console::Console;
use crate::failure::{Failure, INTERRUPTED, INVALID, MISSED, SIMULATION, SUCCESS};
use crate::json::Json;
use crate::text::exact;
use crate::verify::{check_outputs, create, load};
use crate::verify_files::About;
use crate::verify_text::{colored, failures, limits, missed, place, table};

#[derive(Debug, Args)]
pub(crate) struct OptimizeArgs {
    /// Specification with the netlist, its limits, and `.variable` for each value to find, or `-`
    /// for standard input.
    specification: PathBuf,
    /// Write the values to this file: `.inc` for statements that a netlist can include, or `.json`
    /// for everything. Repeat for both.
    #[arg(short, long, value_name = "FILE")]
    output: Vec<PathBuf>,
    /// Stop after so many simulations. A set of values needs one for each condition [default: 200
    /// sets, and 200 more for each variable].
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    simulations: Option<u32>,
    /// Seed of the places where the search looks. The same seed gives the same answer.
    #[arg(long, default_value_t = 1, value_name = "N")]
    seed: u64,
    /// Number of threads; 0 uses every core. The answer does not depend on it.
    #[arg(short, long, default_value_t = 0, value_name = "N")]
    jobs: usize,
    /// Print the results in JSON on standard output instead of text.
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    language: Language,
    #[command(flatten)]
    pub(crate) messages: Messages,
}

/// The kinds of files with results.
#[derive(Clone, Copy)]
enum Kind {
    Json,
    Statements,
}

impl Kind {
    fn of(path: &Path) -> Result<Self, Failure> {
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        match extension.as_deref() {
            Some("json") => Ok(Self::Json),
            Some("inc") => Ok(Self::Statements),
            _ => Err(Failure::usage(format!(
                "cannot tell the format of `{}`; use .inc or .json",
                path.display()
            ))),
        }
    }
}

pub(crate) fn optimize(args: &OptimizeArgs, console: &mut Console) -> Result<u8, Failure> {
    let kinds = args.output.iter().map(|path| Kind::of(path)).collect::<Result<Vec<_>, _>>()?;
    let (verification, found, netlist) =
        load(&args.specification, &args.language, None, &[], console)?;
    for diagnostic in &found.diagnostics {
        console.diagnostic(diagnostic, &found.sources);
    }
    let about = About { specification: &args.specification, netlist: &netlist, found: &found };
    let Some(verification) = verification.filter(|_| !console.strict_failure()) else {
        let (errors, warnings) =
            (counted(console.errors, "error"), counted(console.warnings, "warning"));
        let shown = args.specification.display();
        console.note(&format!("`{shown}` was not run: {errors}, {warnings}"));
        if args.json {
            writeln!(std::io::stdout(), "{}", about.invalid())?;
        }
        return Err(Failure::reported(INVALID));
    };
    if verification.sampling().is_some() {
        console.note("the search leaves `.samples` out; `ohmic verify` tells the yield");
    }
    // A request that makes no sense must not empty a file.
    verification.check_search(args.simulations.map(|count| count as usize))?;
    check_outputs(args.output.iter())?;
    // Before the search, which may take long.
    let inputs: Vec<&Path> = found.sources.iter().map(|source| source.path.as_path()).collect();
    let files =
        args.output.iter().map(|path| create(path, &inputs)).collect::<Result<Vec<_>, _>>()?;
    let optimum = search(args, &verification, console)?;
    for (mut file, kind) in files.into_iter().zip(kinds) {
        match kind {
            Kind::Json => writeln!(file, "{}", json(&about, &verification, &optimum))?,
            Kind::Statements => file.write_all(statements(&verification, &optimum).as_bytes())?,
        }
        file.flush()?;
    }
    let mut out = std::io::stdout();
    if args.json {
        writeln!(out, "{}", json(&about, &verification, &optimum))?;
    } else {
        out.write_all(report(args, &netlist, &verification, &optimum).as_bytes())?;
    }
    if optimum.ending == Ending::Interrupted {
        console.error("interrupted; these are the best values so far");
        return Ok(INTERRUPTED);
    }
    Ok(match optimum.is_good(&verification) {
        true if console.strict_failure() => SIMULATION,
        true => SUCCESS,
        false => MISSED,
    })
}

fn search(
    args: &OptimizeArgs,
    verification: &Verification,
    console: &mut Console,
) -> Result<Optimum, Failure> {
    let cancel = CancelToken::default();
    stop_on_interrupt(&cancel)?;
    let progress = console.progress(None);
    let settings = OptimizeSettings {
        jobs: args.jobs,
        observer: &progress,
        simulations: args.simulations.map(|count| count as usize),
        seed: args.seed,
        ..OptimizeSettings::new(&cancel)
    };
    let optimum = verification.optimize(settings);
    progress.clear();
    let optimum = optimum?;
    for (condition, warning) in &optimum.warnings {
        let place = place(verification, *condition, None);
        console.warning_once(&format!("{place}: "), &warning.to_string());
    }
    Ok(optimum)
}

fn scale(variable: &Variable) -> String {
    match &variable.scale {
        Scale::Linear => "linear".to_owned(),
        Scale::Log => "log".to_owned(),
        Scale::Series(series) => format!("E{}", series.per_decade),
    }
}

/// Everything that `ohmic optimize` prints.
fn report(
    args: &OptimizeArgs,
    netlist: &Path,
    verification: &Verification,
    optimum: &Optimum,
) -> String {
    let title = verification.title().trim();
    let mut out = if title.is_empty() { String::new() } else { format!("{title}\n") };
    let mut rows = vec![["variable", "value", "min", "max", "scale"].map(str::to_owned).to_vec()];
    for (variable, value) in verification.variables().iter().zip(&optimum.values) {
        let [value, low, high] = [*value, variable.low, variable.high].map(exact);
        rows.push(vec![variable.name.clone(), value, low, high, scale(variable)]);
    }
    out.push_str(&table(&rows, &[1, 2, 3]));
    if !verification.requirements().is_empty() {
        out.push('\n');
        out.push_str(&limits(verification, &optimum.report));
    }
    if let Some(objective) = verification.objective() {
        let what = if objective.is_largest { "Largest" } else { "Smallest" };
        let found = match optimum.objective {
            Some((condition, value)) => {
                let place = place(verification, condition, None);
                format!("{}, {place}", with_unit(value, &objective.unit))
            }
            None => "no value".to_owned(),
        };
        // Writing to a string cannot fail.
        let _ = writeln!(out, "\n{what} {}: {found}", objective.measurement);
    }
    out.push_str(&failures(verification, &optimum.report));
    // The label of a condition without values of its own, which is not true for the variables.
    let mut out = out.replace(" (as in the netlist)", "");
    out.push_str(&colored(&conclusion(verification, optimum)));
    out.push_str(ending(verification, optimum));
    let _ = writeln!(out, "To use the values: {}", command(args, netlist, verification, optimum));
    out
}

fn conclusion(verification: &Verification, optimum: &Optimum) -> String {
    let sets = counted(optimum.tried, "set");
    let after = format!("after {} of {sets} of values", counted(optimum.simulations, "simulation"));
    match missed(&optimum.report) {
        (0, _) if !optimum.is_good(verification) => {
            format!("\nMISSED: there is nothing to compare, {after}\n")
        }
        (0, 0) => format!("\npass: {after}\n"),
        (0, _) => format!("\npass: every limit holds, {after}\n"),
        (missed, all) => {
            format!("\nMISSED: {missed} of {}, {after}\n", counted(all, "limit"))
        }
    }
}

/// What the end of the search says about the result.
fn ending(verification: &Verification, optimum: &Optimum) -> &'static str {
    let is_good = optimum.is_good(verification);
    match optimum.ending {
        Ending::Met => "The search ended as soon as every limit held.\n",
        Ending::Exhausted if is_good => "Every combination was tried, so none is better.\n",
        Ending::Exhausted => "Every combination was tried, and none is good.\n",
        Ending::Settled if is_good => {
            "The search found nothing better near these values. Another --seed may find a better \
             optimum elsewhere.\n"
        }
        Ending::Settled => {
            "The search came no closer than this. That is no proof that it is impossible.\n"
        }
        Ending::Limit => "The search used all its simulations. --simulations allows more.\n",
        Ending::Interrupted => "",
    }
}

/// The variables with their values. Elements, which are no parameters, are the second list.
fn assignments(verification: &Verification, optimum: &Optimum) -> [Vec<(String, String)>; 2] {
    let change = verification.variation(&optimum.values);
    let parameters = change.parameters.iter().map(|(name, value)| (name.clone(), exact(*value)));
    let elements = change.devices.iter().map(|set| (set.instance.clone(), exact(set.value)));
    [parameters.collect(), elements.collect()]
}

/// A command that runs the netlist with the values.
fn command(
    args: &OptimizeArgs,
    netlist: &Path,
    verification: &Verification,
    optimum: &Optimum,
) -> String {
    let path = quoted(&netlist.display().to_string());
    // The specification can name the dialect too.
    let own = Some(verification.session().deck().dialect);
    let dialect = args.language.dialect.or(own.filter(|own| *own != Dialect::Ngspice));
    let language = Language { dialect, ..args.language.clone() };
    let mut command = format!("ohmic run {path}{}", language.again());
    let [parameters, elements] = assignments(verification, optimum);
    for (name, value) in parameters {
        let _ = write!(command, " --param {name}={value}");
    }
    for (name, value) in elements {
        let _ = write!(command, " --add \".step {name} list {value}\"");
    }
    command
}

/// The values as statements for the end of a netlist.
fn statements(verification: &Verification, optimum: &Optimum) -> String {
    let state = if optimum.is_good(verification) { "every limit holds" } else { "NOT GOOD" };
    let title = verification.title().trim();
    let mut out = format!("* Values from `ohmic optimize`, {state}: {title}\n");
    let [parameters, elements] = assignments(verification, optimum);
    for (name, value) in parameters {
        // The temperature is no parameter of a netlist.
        let _ = match name.as_str() {
            TEMPERATURE => writeln!(out, ".temp {value}"),
            _ => writeln!(out, ".param {name}={value}"),
        };
    }
    for (name, value) in elements {
        let _ = writeln!(out, ".step {name} list {value}");
    }
    out
}

/// The object of `ohmic verify` for these values, and what the search did.
fn json(about: &About<'_>, verification: &Verification, optimum: &Optimum) -> Json {
    let variables =
        verification.variables().iter().zip(&optimum.values).map(|(variable, value)| {
            Json::object([
                ("name", variable.name.as_str().into()),
                ("value", Json::Number(*value)),
                ("min", Json::Number(variable.low)),
                ("max", Json::Number(variable.high)),
                ("scale", scale(variable).as_str().into()),
            ])
        });
    let objective = verification.objective().map_or(Json::Null, |objective| {
        let (condition, value) = optimum.objective.unzip();
        Json::object([
            ("measurement", objective.measurement.as_str().into()),
            ("goal", if objective.is_largest { "maximize" } else { "minimize" }.into()),
            ("unit", objective.unit.as_str().into()),
            ("value", value.map_or(Json::Null, Json::Number)),
            ("condition", condition.map_or(Json::Null, |at| (at + 1).into())),
        ])
    });
    let ending = match optimum.ending {
        Ending::Met => "met",
        Ending::Settled => "settled",
        Ending::Exhausted => "exhausted",
        Ending::Limit => "limit",
        Ending::Interrupted => "interrupted",
    };
    let search = Json::object([
        ("variables", Json::List(variables.collect())),
        ("objective", objective),
        ("ending", ending.into()),
        ("tried", optimum.tried.into()),
        ("simulations", optimum.simulations.into()),
    ]);
    match (about.json(verification, &optimum.report), search) {
        (Json::Object(mut members), Json::Object(search)) => {
            members.extend(search);
            Json::Object(members)
        }
        (report, _) => report,
    }
}
