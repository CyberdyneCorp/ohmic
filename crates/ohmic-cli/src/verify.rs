//! `ohmic verify`.

use std::fs::File;
use std::io::{BufWriter, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use clap::Args;
use ohmic_base::{CancelToken, SimResult};
use ohmic_report::About;
use ohmic_report::verify::json;
use ohmic_results::write_raw_table;
use ohmic_session::decode;
use ohmic_session::verify::{
    Messages as Found, Point, Report, Sampling, Selection, Specification, Verdict, Verification,
    VerifySettings,
};

use crate::args::{Language, Messages, parse_override, quoted};
use crate::commands::{counted, stop_on_interrupt, unreadable};
use crate::console::Console;
use crate::failure::{Failure, INTERRUPTED, INVALID, MISSED, SIMULATION, SUCCESS};
use crate::output::same_file;
use crate::startup;
use crate::text::exact;
use crate::{verify_files, verify_text};

#[derive(Debug, Args)]
pub(crate) struct VerifyArgs {
    /// Specification with the netlist, its limits and its conditions, or `-` for standard input.
    specification: PathBuf,
    /// Write the results to this file: `.json`, `.csv` with a row for each limit under each
    /// condition, or `.xml` for JUnit. Repeat for several files.
    #[arg(short, long, value_name = "FILE")]
    output: Vec<PathBuf>,
    /// Write the measurements of every simulated point to this CSV file.
    #[arg(long, value_name = "FILE")]
    points: Option<PathBuf>,
    /// Write the waveforms of every simulated point to this raw file. It is large with many
    /// points; `--condition` and `--sample` choose one.
    #[arg(long, value_name = "FILE")]
    waveforms: Option<PathBuf>,
    /// Run only the condition with this number.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    condition: Option<u32>,
    /// Run only the random sample with this number.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    sample: Option<u64>,
    /// Replace the value of a top-level `.param` that the specification does not change.
    #[arg(short, long, value_name = "NAME=VALUE", value_parser = parse_override)]
    param: Vec<(String, f64)>,
    /// Seed of the random samples in place of that of the specification.
    #[arg(long, value_name = "N")]
    seed: Option<u64>,
    /// Number of threads; 0 uses every core.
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

impl VerifyArgs {
    /// The specification and the options that decide what a point is, for a command that runs it
    /// again.
    fn again(&self) -> String {
        let mut again = quoted(&self.specification.display().to_string());
        for (name, value) in &self.param {
            again += &format!(" --param {name}={}", exact(*value));
        }
        if let Some(seed) = self.seed {
            again += &format!(" --seed {seed}");
        }
        again + &self.language.again()
    }
}

/// The kinds of files with results.
#[derive(Clone, Copy)]
enum Kind {
    Json,
    Csv,
    Junit,
}

impl Kind {
    fn of(path: &Path) -> Result<Self, Failure> {
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        match extension.as_deref() {
            Some("json") => Ok(Self::Json),
            Some("csv") => Ok(Self::Csv),
            Some("xml") => Ok(Self::Junit),
            _ => Err(Failure::usage(format!(
                "cannot tell the format of `{}`; use .json, .csv or .xml",
                path.display()
            ))),
        }
    }
}

pub(crate) fn verify(args: &VerifyArgs, console: &mut Console) -> Result<u8, Failure> {
    let kinds = args.output.iter().map(|path| Kind::of(path)).collect::<Result<Vec<_>, _>>()?;
    let (verification, found, netlist) =
        load(&args.specification, &args.language, args.seed, &args.param, console)?;
    let about = About { specification: &args.specification, netlist: &netlist, found: &found };
    let verification = ready(verification, &about, args.json, console)?;
    note_tolerances(&verification, console);
    let selection = Selection {
        condition: args.condition.map(|number| number as usize - 1),
        sample: args.sample,
    };
    check_outputs(args.output.iter().chain(&args.points).chain(&args.waveforms))?;
    // Files are only opened for a request that makes sense.
    verification.check(selection)?;
    let inputs: Vec<&Path> = found.sources.iter().map(|source| source.path.as_path()).collect();
    let files =
        args.output.iter().map(|path| create(path, &inputs)).collect::<Result<Vec<_>, _>>()?;
    let points = args.points.as_ref().map(|path| create(path, &inputs)).transpose()?;
    let waveforms = args.waveforms.as_ref().map(|path| create(path, &inputs)).transpose()?;
    let report = run(args, &verification, selection, (points, waveforms), console)?;
    for (mut file, kind) in files.into_iter().zip(kinds) {
        match kind {
            Kind::Json => writeln!(file, "{}", about.document(json(&verification, &report)))?,
            Kind::Csv => verify_files::csv(&mut file, &verification, &report)?,
            Kind::Junit => verify_files::junit(&about, &mut file, &verification, &report)?,
        }
        file.flush()?;
    }
    let mut out = std::io::stdout();
    if args.json {
        writeln!(out, "{}", about.document(json(&verification, &report)))?;
    } else {
        let text = verify_text::report(&args.again(), &verification, &report);
        out.write_all(text.as_bytes())?;
    }
    if report.interrupted {
        console.error("interrupted; the results are incomplete");
    }
    Ok(match report.verdict {
        _ if report.interrupted => INTERRUPTED,
        Verdict::Pass if console.strict_failure() => SIMULATION,
        Verdict::Pass => SUCCESS,
        Verdict::Miss | Verdict::Undecided => MISSED,
    })
}

/// Reads the specification and its netlist, whose path is the last value. A seed takes the place of
/// that of the samples, and `parameters` those of values in the netlist.
pub(crate) fn load(
    path: &Path,
    language: &Language,
    seed: Option<u64>,
    parameters: &[(String, f64)],
    console: &Console,
) -> Result<(Option<Verification>, Found, PathBuf), Failure> {
    let read = if path == Path::new("-") {
        let mut text = Vec::new();
        std::io::stdin().read_to_end(&mut text).map(|_| (PathBuf::from("<stdin>"), text))
    } else {
        std::fs::read(path).map(|text| (path.to_owned(), text))
    };
    let (name, text) = read.map_err(|error| unreadable(path, &error))?;
    let mut specification = match Specification::parse(name, decode(text)) {
        Ok(specification) => specification,
        Err(found) => return Ok((None, found, PathBuf::new())),
    };
    if let Some(seed) = seed {
        let Some(sampling) = specification.sampling().copied() else {
            return Err(Failure::usage("`--seed` needs `.samples` in the specification"));
        };
        specification.set_sampling(Some(Sampling { seed: Some(seed), ..sampling }));
    }
    specification.set_parameters(parameters.to_vec());
    let netlist = specification.netlist().to_owned();
    let context = startup::context(language, Some(&netlist), console)?;
    let (verification, found) = specification.load(context);
    Ok((verification, found, netlist))
}

/// Shows what is wrong with a specification, and lets it pass if it can run.
pub(crate) fn ready(
    verification: Option<Verification>,
    about: &About<'_>,
    json: bool,
    console: &mut Console,
) -> Result<Verification, Failure> {
    about.found.notes.iter().for_each(|note| console.note(note));
    for diagnostic in &about.found.diagnostics {
        console.diagnostic(diagnostic, &about.found.sources);
    }
    if let Some(verification) = verification.filter(|_| !console.strict_failure()) {
        return Ok(verification);
    }
    let (errors, warnings) =
        (counted(console.errors, "error"), counted(console.warnings, "warning"));
    let shown = about.specification.display();
    console.note(&format!("`{shown}` was not run: {errors}, {warnings}"));
    if json {
        writeln!(std::io::stdout(), "{}", about.invalid())?;
    }
    Err(Failure::reported(INVALID))
}

/// Refuses to write several kinds of results to one file.
pub(crate) fn check_outputs<'a>(paths: impl Iterator<Item = &'a PathBuf>) -> Result<(), Failure> {
    let mut known = Vec::new();
    for path in paths {
        // A new file has no place yet, but its folder has.
        let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
        let folder = folder.unwrap_or(Path::new(".")).canonicalize().unwrap_or_default();
        let place = (folder, path.file_name());
        if known.contains(&place) {
            return Err(Failure::usage(format!("`{}` is named twice", path.display())));
        }
        known.push(place);
    }
    Ok(())
}

pub(crate) type Out = BufWriter<File>;

/// Opens a file for writing, unless it is one that was read.
pub(crate) fn create(path: &Path, inputs: &[&Path]) -> Result<Out, Failure> {
    refuse_input(path, inputs)?;
    File::create(path).map(BufWriter::new).map_err(|error| unwritable(path, &error))
}

/// No output may go to a file that was read.
pub(crate) fn refuse_input(path: &Path, inputs: &[&Path]) -> Result<(), Failure> {
    if inputs.iter().any(|input| same_file(path, input)) {
        let shown = path.display();
        return Err(Failure::usage(format!(
            "writing `{shown}` would destroy a file that was read"
        )));
    }
    Ok(())
}

pub(crate) fn unwritable(path: &Path, error: &std::io::Error) -> Failure {
    Failure::usage(format!("cannot write `{}`: {error}", path.display()))
}

fn run(
    args: &VerifyArgs,
    verification: &Verification,
    selection: Selection,
    (mut points, mut waveforms): (Option<Out>, Option<Out>),
    console: &mut Console,
) -> Result<Report, Failure> {
    let cancel = CancelToken::default();
    stop_on_interrupt(&cancel)?;
    // Modules in Verilog write no files here.
    let progress = console.progress(None);
    let columns = verify_files::PointColumns::new(verification);
    if let Some(points) = &mut points {
        columns.head(points)?;
    }
    let all_columns = waveforms.is_some();
    let mut watch = |point: &Point<'_>| {
        progress.clear();
        warn(point, verification, console);
        if let Some(points) = &mut points {
            columns.row(points, verification, point)?;
        }
        waveforms.as_mut().map_or(Ok(()), |file| write_waveforms(file, point))
    };
    let settings = VerifySettings {
        jobs: args.jobs,
        observer: &progress,
        selection,
        watch: Some(&mut watch),
        all_columns,
        ..VerifySettings::new(&cancel)
    };
    let report = verification.run(settings);
    progress.clear();
    let report = report?;
    for file in points.iter_mut().chain(&mut waveforms) {
        file.flush()?;
    }
    Ok(report)
}

/// The tables of a point as plots whose titles name it.
fn write_waveforms(file: &mut Out, point: &Point<'_>) -> SimResult<()> {
    let number = point.condition + 1;
    for table in point.outcome.analyses.iter().flat_map(|run| &run.tables) {
        let mut table = table.clone();
        let label = &point.outcome.variation;
        table.info.title += &format!(" [condition {number}: {label}]");
        write_raw_table(file, &table)?;
    }
    Ok(())
}

/// Samples draw the random functions of the netlist alone, which is easily overlooked.
fn note_tolerances(verification: &Verification, console: &mut Console) {
    if verification.sampling().is_some() && verification.has_tolerances() {
        console.note("`.tolerance` is for `ohmic rank`; the samples vary only random functions");
    }
}

/// Shows what models write and warnings about results, each once with its first point.
fn warn(point: &Point<'_>, verification: &Verification, console: &mut Console) {
    let place = verify_text::place(verification, point.condition, point.sample);
    for run in &point.outcome.analyses {
        let name = run.spec.name();
        for text in &run.texts {
            console.note(&format!("{place}: {text}"));
        }
        // A failure is a result, which the report shows.
        for warning in run.warnings.iter().filter(|warning| !warning.is_failure()) {
            console.warning_once(&format!("{place}: {name}: "), &warning.to_string());
        }
    }
}

/// Whether text on standard output may have colours.
pub(crate) fn has_colors() -> bool {
    std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
}
