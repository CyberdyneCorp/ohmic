//! What `ohmic rank` and `ohmic faults` have in common.

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use ohmic_base::{CancelToken, SimResult};
use ohmic_session::verify::{Messages as Found, Verification};

use crate::args::{Language, Messages, parse_override};
use crate::commands::stop_on_interrupt;
use crate::console::{Console, ProgressLine};
use crate::failure::{Failure, INTERRUPTED, MISSED, SIMULATION, SUCCESS};
use crate::json::Json;
use crate::verify::{Out, check_outputs, create, load, ready};
use crate::verify_files::About;

#[derive(Debug, Args)]
pub(crate) struct WhatIfArgs {
    /// Specification with the netlist, its limits and its conditions, or `-` for standard input.
    pub(crate) specification: PathBuf,
    /// Write the results to this file: `.json` or `.csv`. Repeat for both.
    #[arg(short, long, value_name = "FILE")]
    output: Vec<PathBuf>,
    /// Replace the value of a top-level `.param` that the specification does not change.
    #[arg(short, long, value_name = "NAME=VALUE", value_parser = parse_override)]
    param: Vec<(String, f64)>,
    /// Number of threads; 0 uses every core. The results do not depend on it.
    #[arg(short, long, default_value_t = 0, value_name = "N")]
    pub(crate) jobs: usize,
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
    Csv,
}

impl Kind {
    fn of(path: &Path) -> Result<Self, Failure> {
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        match extension.as_deref() {
            Some("json") => Ok(Self::Json),
            Some("csv") => Ok(Self::Csv),
            _ => Err(Failure::usage(format!(
                "cannot tell the format of `{}`; use .json or .csv",
                path.display()
            ))),
        }
    }
}

/// A specification that is ready to run, with files for the results.
pub(crate) struct Job {
    pub(crate) verification: Verification,
    found: Found,
    netlist: PathBuf,
    files: Vec<(Out, Kind)>,
}

/// The results in all forms.
pub(crate) struct Answer {
    pub(crate) text: String,
    /// The members of the object that differ between the commands.
    pub(crate) json: Json,
    pub(crate) csv: Vec<u8>,
    /// Whether the limits hold.
    pub(crate) is_good: bool,
    pub(crate) interrupted: bool,
}

impl WhatIfArgs {
    /// Reads the specification, and opens the files if `check` has nothing against it.
    pub(crate) fn open(
        &self,
        check: impl Fn(&Verification) -> SimResult<usize>,
        console: &mut Console,
    ) -> Result<Job, Failure> {
        let kinds = self.output.iter().map(|path| Kind::of(path)).collect::<Result<Vec<_>, _>>()?;
        let (verification, found, netlist) =
            load(&self.specification, &self.language, None, &self.param, console)?;
        let about = About { specification: &self.specification, netlist: &netlist, found: &found };
        let verification = ready(verification, &about, self.json, console)?;
        // A request that makes no sense must not empty a file.
        check(&verification)?;
        check_outputs(self.output.iter())?;
        let inputs: Vec<&Path> = found.sources.iter().map(|source| source.path.as_path()).collect();
        let files = self.output.iter().map(|path| create(path, &inputs));
        let files = files.collect::<Result<Vec<_>, _>>()?.into_iter().zip(kinds).collect();
        Ok(Job { verification, found, netlist, files })
    }

    /// Writes the results, and gives the exit code.
    pub(crate) fn close(
        &self,
        job: Job,
        answer: Answer,
        console: &mut Console,
    ) -> Result<u8, Failure> {
        let Job { found, netlist, files, .. } = job;
        let about = About { specification: &self.specification, netlist: &netlist, found: &found };
        let mut json = about.head();
        if let Json::Object(members) = answer.json {
            json.extend(members);
        }
        let json = Json::Object(json);
        for (mut file, kind) in files {
            match kind {
                Kind::Json => writeln!(file, "{json}")?,
                Kind::Csv => file.write_all(&answer.csv)?,
            }
            file.flush()?;
        }
        let mut out = std::io::stdout();
        if self.json {
            writeln!(out, "{json}")?;
        } else {
            out.write_all(answer.text.as_bytes())?;
        }
        if answer.interrupted {
            console.error("interrupted; the results are incomplete");
            return Ok(INTERRUPTED);
        }
        Ok(match answer.is_good {
            true if console.strict_failure() => SIMULATION,
            true => SUCCESS,
            false => MISSED,
        })
    }
}

/// Runs something that Ctrl-C can stop, with its progress.
pub(crate) fn watched<T>(
    console: &Console,
    work: impl FnOnce(&CancelToken, &ProgressLine) -> SimResult<T>,
) -> Result<T, Failure> {
    let cancel = CancelToken::default();
    stop_on_interrupt(&cancel)?;
    let progress = console.progress(None);
    let result = work(&cancel, &progress);
    progress.clear();
    Ok(result?)
}

/// The first word of a report without a miss. Half of the simulations prove nothing.
pub(crate) const fn passed(interrupted: bool) -> &'static str {
    if interrupted { "UNDECIDED" } else { "pass" }
}

/// What a run gave in one word, for JSON.
pub(crate) fn status(is_good: bool, interrupted: bool) -> Json {
    match (interrupted, is_good) {
        (true, _) => "interrupted".into(),
        (_, true) => "pass".into(),
        _ => "missed".into(),
    }
}

/// Names in a list for people, but no more than `most`.
pub(crate) fn listed(names: &[String], most: usize) -> String {
    let shown = names[..names.len().min(most)].join(", ");
    match names.len().saturating_sub(most) {
        0 => shown,
        rest => format!("{shown} and {rest} more"),
    }
}
