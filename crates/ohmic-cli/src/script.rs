//! Runs the `.control` script of a netlist, as `ngspice -b` does.

use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_control::{
    Ending, Interpreter, Line, NetlistSimulator, Permissions, Script, Simulator as _, WriteAccess,
    script_lines,
};
use ohmic_session::{Loaded, Session};

use crate::args::{Common, Format, RunArgs};
use crate::console::Console;
use crate::failure::{Failure, INTERRUPTED, INVALID, SIMULATION, SUCCESS};
use crate::output;

/// Takes the script out of a netlist, with the warning that nobody runs it.
pub(crate) fn take(loaded: &mut Loaded) -> Vec<Line> {
    loaded.diagnostics.retain(|found| found.code != ohmic_control::SCRIPT_SKIPPED);
    script_lines(loaded)
}

/// What to do after a script.
pub(crate) enum After {
    /// Run the analyses of the netlist on the circuit as the script left it.
    Analyses {
        session: Box<Session>,
        /// End with at least this exit code.
        code: u8,
        /// Where the results of `.meas` go, too.
        measures: Option<File>,
        /// Every file that was read, also by the script.
        inputs: Vec<PathBuf>,
    },
    /// Everything is done.
    Stop(u8),
}

/// A script and the circuit it works on.
pub(crate) struct ScriptRun {
    script: Script,
    simulator: NetlistSimulator,
}

impl ScriptRun {
    /// `None` when there is no script to run.
    pub(crate) fn prepare(
        loaded: &mut Loaded,
        args: &RunArgs,
        cancel: &CancelToken,
    ) -> Option<Self> {
        let lines = take(loaded);
        if lines.is_empty() || args.no_script {
            return None;
        }
        let simulator = NetlistSimulator::new(loaded, &args.param, cancel);
        Some(Self { script: Script::parse(&lines), simulator })
    }

    pub(crate) fn run(
        mut self,
        args: &RunArgs,
        cancel: &CancelToken,
        console: &mut Console,
    ) -> Result<After, Failure> {
        let mut output = Output {
            to_stderr: writes_data_to_stdout(&args.common)?,
            console,
            cancel: cancel.clone(),
            closed: false,
        };
        ohmic_session::set_threads(args.common.jobs)
            .map_err(|error| Failure::usage(error.to_string()))?;
        let permissions =
            Permissions { programs: args.allow_shell, writes: args.common.write_access() };
        let mut interpreter =
            Interpreter::new(&mut self.simulator, &mut output, cancel, permissions);
        let report = interpreter.run(&self.script);
        let measures = interpreter.measure_file();
        if output.closed {
            return Ok(After::Stop(SUCCESS));
        }
        let common = &args.common;
        // Only the CPU runs scripts: `--device gpu` was refused before.
        if common.device.is_some() && report.simulated {
            console.note("the script ran its analyses on the CPU");
        }
        let asked = common.output.is_some()
            || !common.analysis.is_empty()
            || writes_data_to_stdout(common)?;
        let follows =
            report.ending == Ending::Finished && (asked || self.simulator.shows_results());
        let has_steps = |session: Session| session.point_count() > 1;
        if report.simulated && !follows && self.simulator.session().is_ok_and(has_steps) {
            console.warning(
                "the sweep of the netlist has no effect here: the script ran once, with the \
                 values as written",
            );
        }
        let failed = if report.errors > 0 {
            SIMULATION
        } else if console.strict_failure() {
            INVALID
        } else {
            SUCCESS
        };
        match report.ending {
            Ending::Quit(code) => return Ok(After::Stop(code)),
            Ending::Interrupted => {
                console.error("the script was interrupted");
                return Ok(After::Stop(INTERRUPTED));
            }
            Ending::Finished => {}
        }
        if follows {
            let session = self.simulator.session().map_err(Failure::usage)?;
            let open = |(access, path): (WriteAccess, PathBuf)| {
                let failed = |error| format!("cannot write `{}`: {error}", path.display());
                access.open(&path, false).map_err(failed)
            };
            let measures = measures.map(open).transpose().map_err(Failure::usage)?;
            let inputs = self.simulator.files();
            let session = Box::new(session);
            return Ok(After::Analyses { session, code: failed, measures, inputs });
        }
        self.warn_of_idle_settings(measures.is_some(), console);
        if !report.simulated {
            console.error(
                "the script ran no simulation, and the netlist has no `.print` or similar \
                 statement that asks for one; `--analysis` or `--output` runs its analyses",
            );
            return Ok(After::Stop(SIMULATION));
        }
        if self.simulator.session().is_ok_and(|session| session.selected(&[]).is_ok()) {
            console.note(
                "only the script ran, as in ngspice: the netlist asks for no results of its own \
                 analyses with `.print`, `.plot`, `.meas` or `.op`; `--analysis` runs them too",
            );
        }
        Ok(After::Stop(failed))
    }

    /// Names the settings for analyses of the netlist, which do not run after this script.
    fn warn_of_idle_settings(&mut self, has_measure_file: bool, console: &mut Console) {
        let tells =
            |session: Session| session.deck().shows_usage || session.deck().shown_seed.is_some();
        let reason = "the analyses of the netlist do not run after the script";
        if self.simulator.session().is_ok_and(tells) {
            let hint = "`rusage` shows what those of the script took";
            console.warning(&format!("`acct` and `seedinfo` have no effect: {reason}; {hint}"));
        }
        if has_measure_file {
            console.warning(&format!("`measoutfile` has no effect: {reason}"));
        }
    }
}

/// Whether standard output is for data that other programs read. The text of
/// the script must not get between it.
fn writes_data_to_stdout(common: &Common) -> Result<bool, Failure> {
    let is_data = output::format(common)? != Format::Table;
    Ok(common.json || (is_data && common.output.is_none()))
}

/// Shows what a script prints.
struct Output<'a> {
    to_stderr: bool,
    console: &'a mut Console,
    cancel: CancelToken,
    /// Whether the reader of standard output is gone.
    closed: bool,
}

impl ohmic_control::Console for Output<'_> {
    fn output(&mut self, text: &str) {
        let written = if self.to_stderr {
            std::io::stderr().lock().write_all(text.as_bytes())
        } else {
            let mut out = std::io::stdout().lock();
            // Errors go to another stream, so the order needs a flush.
            out.write_all(text.as_bytes()).and_then(|()| out.flush())
        };
        if written.is_err() && !self.closed {
            // Such as `head`, which has seen enough.
            self.closed = true;
            self.cancel.cancel();
        }
    }

    fn error(&mut self, message: &str) {
        self.console.error(message);
    }

    fn warning(&mut self, message: &str) {
        self.console.warning(message);
    }

    fn note(&mut self, message: &str) {
        self.console.note(message);
    }
}
