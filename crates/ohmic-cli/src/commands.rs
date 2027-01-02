//! What each subcommand does.

use std::fs::File;
use std::io::{BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use ohmic_base::{CancelToken, Diagnostic, Severity};
use ohmic_report::Json;
use ohmic_results::read_raw;
use ohmic_session::{BatchSettings, Loaded, Session, SourceFile, Variation, decode};

use crate::args::{CheckArgs, Common, Device, Language, RunArgs, SweepArgs};
use crate::console::Console;
use crate::digest::Stream;
use crate::failure::{Failure, INVALID, SIMULATION, SUCCESS};
use crate::report::Report;
use crate::script::{After, ScriptRun};
use crate::{chip, device, output, points, script, startup, summary};

/// A netlist that compiled, with what was said about it.
struct Netlist {
    session: Session,
    sources: Vec<SourceFile>,
    diagnostics: Vec<Diagnostic>,
    /// Every file that was read.
    inputs: Vec<PathBuf>,
}

/// Compiles the netlist at `deck`, or the one on standard input for `-`.
fn open(
    deck: &Path,
    overrides: &[(String, f64)],
    language: &Language,
    console: &Console,
) -> Result<(Option<Session>, Loaded), Failure> {
    let context =
        startup::context(language, Some(deck).filter(|deck| deck.as_os_str() != "-"), console)?;
    let unreadable = |error: std::io::Error| unreadable(deck, &error);
    if deck == Path::new("-") {
        let mut text = Vec::new();
        std::io::stdin().read_to_end(&mut text).map_err(unreadable)?;
        Ok(Session::parse_in(PathBuf::from("<stdin>"), decode(text), overrides, context))
    } else {
        Session::open_in(deck, overrides, context).map_err(unreadable)
    }
}

/// Reads and compiles a netlist, and shows its diagnostics.
fn load(
    deck: &Path,
    overrides: &[(String, f64)],
    language: &Language,
    json: bool,
    console: &mut Console,
) -> Result<Netlist, Failure> {
    show(open(deck, overrides, language, console)?, deck, json, console)
}

/// Shows the diagnostics of a netlist and hands it on if it has no errors.
fn show(
    (session, loaded): (Option<Session>, Loaded),
    deck: &Path,
    json: bool,
    console: &mut Console,
) -> Result<Netlist, Failure> {
    let inputs = output::inputs(&loaded.sources, &*loaded.context.files);
    let Loaded { mut diagnostics, sources, notes, .. } = loaded;
    notes.iter().for_each(|note| console.note(note));
    if let Some(session) = &session {
        diagnostics.extend(session.check_measures());
    }
    for diagnostic in &diagnostics {
        console.diagnostic(diagnostic, &sources);
    }
    match session {
        Some(session) if console.errors == 0 && !console.strict_failure() => {
            Ok(Netlist { session, sources, diagnostics, inputs })
        }
        _ => {
            let errors = counted(console.errors, "error");
            let warnings = counted(console.warnings, "warning");
            let deck = deck.display();
            console.note(&format!("`{deck}` was not simulated: {errors}, {warnings}"));
            if json {
                let summary = Json::object([
                    ("deck", Json::optional(Some(&deck))),
                    ("diagnostics", ohmic_report::diagnostics(&diagnostics, &sources)),
                    ("warnings", Json::List(Vec::new())),
                    ("status", summary::status(INVALID).into()),
                    ("points", Json::List(Vec::new())),
                ]);
                writeln!(std::io::stdout(), "{summary}")?;
            }
            Err(Failure::reported(INVALID))
        }
    }
}

/// `1 error`, `2 errors`.
pub(crate) fn counted(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

pub(crate) fn run(args: &RunArgs, console: &mut Console) -> Result<u8, Failure> {
    let common = &args.common;
    let mut opened = open(&common.deck, &args.param, &common.language, console)?;
    let cancel = CancelToken::default();
    stop_on_interrupt(&cancel)?;
    let choices = Choices { is_random: false, writes_files: !args.no_script, measures: None };
    let Some(script) = ScriptRun::prepare(&mut opened.1, args, &cancel) else {
        let netlist = show(opened, &common.deck, common.json, console)?;
        let points = netlist.session.step_points()?;
        return simulate(common, &netlist, points, choices, &cancel, console);
    };
    if common.device == Some(Device::Gpu) {
        return Err(Failure::usage(
            "`--device gpu` cannot run the `.control` script; leave it out with --no-script",
        ));
    }
    let inputs = output::inputs(&opened.1.sources, &*opened.1.context.files);
    // A script can do without a circuit, but not with a wrong one.
    let netlist = if ohmic_control::is_empty(&opened.1) {
        None
    } else {
        Some(show(opened, &common.deck, common.json, console)?)
    };
    // The script may write files, too.
    output::refuse_inputs(&common.output, &inputs)?;
    match (script.run(args, &cancel, console)?, netlist) {
        (After::Analyses { session, code, measures, inputs }, Some(netlist)) => {
            let choices = Choices { measures, ..choices };
            let netlist = Netlist { session: *session, inputs, ..netlist };
            let points = netlist.session.step_points()?;
            Ok(simulate(common, &netlist, points, choices, &cancel, console)?.max(code))
        }
        (After::Analyses { code, .. } | After::Stop(code), _) => Ok(code),
    }
}

pub(crate) fn sweep(args: &SweepArgs, console: &mut Console) -> Result<u8, Failure> {
    let netlist = load(&args.common.deck, &[], &args.common.language, args.common.json, console)?;
    let points = points::build(args, &netlist.session)?;
    let cancel = CancelToken::default();
    stop_on_interrupt(&cancel)?;
    let choices =
        Choices { is_random: args.monte_carlo.is_some(), writes_files: true, measures: None };
    simulate(&args.common, &netlist, points, choices, &cancel, console)
}

/// What the two commands that simulate do in different ways.
struct Choices {
    /// Whether the points are drawn at random.
    is_random: bool,
    /// Whether modules in Verilog may write the files that they name.
    writes_files: bool,
    /// Where the results of `.meas` go, too.
    measures: Option<File>,
}

fn simulate(
    common: &Common,
    netlist: &Netlist,
    mut points: Vec<Variation>,
    Choices { is_random, writes_files, measures }: Choices,
    cancel: &CancelToken,
    console: &mut Console,
) -> Result<u8, Failure> {
    let session = &netlist.session;
    let analyses: Vec<String> =
        common.analysis.iter().map(|analysis| analysis.name().to_owned()).collect();
    // Nothing is opened for writing until the request is known to make sense,
    // so that a mistyped name cannot empty the results of an earlier run.
    output::refuse_inputs(&common.output, &netlist.inputs)?;
    session.check_request(&points, &analyses)?;
    session.retain_needed(&mut points, &analyses)?;
    let chosen = session.chosen(&analyses)?;
    let count = |name: &str| -> usize {
        let runs = |point: &Variation| {
            let here = chosen.get(point.alteration.unwrap_or(0)).into_iter().flatten();
            here.filter(|(place, spec)| spec.name() == name && point.runs(*place)).count()
        };
        points.iter().map(runs).sum()
    };
    output::check_touchstone(common, count("sp"))?;
    output::check_vcd(console, common, session, count("tran"))?;
    if common.device == Some(Device::Gpu) {
        session.check_solver(&analyses)?;
    }
    let solver = device::open(common.device)?;
    let writes = common.write_access().except(netlist.inputs.iter().cloned());
    let progress = console.progress(writes_files.then_some(writes));
    let settings = BatchSettings {
        jobs: common.jobs,
        analyses: &analyses,
        cancel,
        observer: &progress,
        solver: solver.as_deref(),
        only_named: !output::needs_every_column(common)?,
    };
    let sweep = !matches!(&points[..], [only] if only.is_nominal());
    let mut report = Report::new(
        common,
        console,
        &netlist.sources,
        netlist.diagnostics.clone(),
        session,
        sweep,
        !sweep && solver.is_none(),
    )?;
    report.also_measure_to(measures);
    let begun = Instant::now();
    let finished = if let Some(mut rows) = report.rows(cancel) {
        let outcome = session.run_point_into(&points[0], &settings, &mut rows);
        let tables = Stream::finish(rows);
        progress.clear();
        tables.and_then(|tables| report.add_written(&outcome?, tables))
    } else {
        session.run_points(&points, &settings, |outcome| {
            progress.clear();
            report.add(outcome)
        })
    };
    progress.clear();
    finished?;
    report.account(session, begun);
    progress.finish()?;
    let head = vec![
        ("deck".to_owned(), Json::optional(Some(common.deck.display()))),
        ("title".to_owned(), session.deck().circuit.title.as_str().into()),
    ];
    report.finish(head, is_random)
}

pub(crate) fn check(args: &CheckArgs, console: &mut Console) -> Result<u8, Failure> {
    if chip::is_chip(&args.deck) {
        return chip::check(&args.deck, console);
    }
    let mut opened = open(&args.deck, &args.param, &args.language, console)?;
    let script = script::take(&mut opened.1);
    let mistakes = ohmic_control::Script::parse(&script).mistakes;
    for (line, mistake) in &mistakes {
        console.error(&format!("{}: {mistake}", line.place));
    }
    let netlist = show(opened, &args.deck, false, console)?;
    if script.is_empty() && netlist.session.selected(&[]).is_err() {
        console.warning("the netlist asks for no analysis");
    }
    let warnings = netlist.diagnostics.iter().filter(|d| d.severity == Severity::Warning).count();
    let warnings = counted(warnings, "warning");
    console.note(&format!("`{}` has no errors and {warnings}", args.deck.display()));
    Ok(if console.strict_failure() { INVALID } else { SUCCESS })
}

/// The interface draws on the terminal, so a pipe or file cannot show it.
fn require_terminal() -> Result<(), Failure> {
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        Ok(())
    } else {
        Err(Failure::usage("the terminal interface needs a terminal for input and output"))
    }
}

pub(crate) fn tui(deck: Option<&Path>, console: &Console) -> Result<u8, Failure> {
    if let Some(path) = deck.filter(|path| ohmic_session::schematic::is_schematic(path)) {
        let path = path.display();
        let message = format!(
            "`{path}` is a drawing, and the terminal interface edits netlists; \
             `ohmic netlist {path} -o board.cir` writes one"
        );
        return Err(Failure::usage(message));
    }
    // Reading the file first gives a plain message instead of an empty screen.
    let document = ohmic_tui::Document::open(deck)
        .map_err(|error| unreadable(deck.unwrap_or(Path::new("")), &error))?;
    require_terminal()?;
    let context = startup::context(&Language::default(), deck, console)?;
    interface(ohmic_tui::run(document.with_context(context)))
}

pub(crate) fn plot(raw: &Path) -> Result<u8, Failure> {
    let file = File::open(raw).map_err(|error| unreadable(raw, &error))?;
    let plots = read_raw(BufReader::new(file)).map_err(|error| {
        Failure::usage(format!("`{}` is not a readable raw file: {error}", raw.display()))
    })?;
    require_terminal()?;
    let tables = plots.into_iter().map(|plot| plot.table).collect();
    interface(ohmic_tui::open_tables(raw.display().to_string(), tables))
}

fn interface<E: std::fmt::Display>(outcome: Result<(), E>) -> Result<u8, Failure> {
    outcome.map(|()| SUCCESS).map_err(|error| Failure {
        code: SIMULATION,
        message: Some(format!("the terminal interface failed: {error}")),
    })
}

pub(crate) fn unreadable(path: &Path, error: &std::io::Error) -> Failure {
    Failure::usage(format!("cannot read `{}`: {error}", path.display()))
}

/// Makes Ctrl+C stop the simulation and keep the results so far. A second
/// Ctrl+C ends the program at once.
pub(crate) fn stop_on_interrupt(cancel: &CancelToken) -> Result<(), Failure> {
    let token = cancel.clone();
    let handler = move || {
        if token.check().is_err() {
            std::process::exit(i32::from(crate::failure::INTERRUPTED));
        }
        token.cancel();
    };
    ctrlc::set_handler(handler).map_err(|error| Failure {
        message: Some(format!("cannot watch for Ctrl+C: {error}")),
        code: crate::failure::SIMULATION,
    })
}
