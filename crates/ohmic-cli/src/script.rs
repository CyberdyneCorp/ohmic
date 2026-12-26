//! Runs the `.control` script of a netlist, as `ngspice -b` does.

use std::io::Write;

use ohmic_base::CancelToken;
use ohmic_control::{
    Ending, Interpreter, Line, NetlistSimulator, Permissions, Script, script_lines,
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
    /// Run the analyses of the netlist on the circuit as the script left it,
    /// and end with at least this exit code.
    Analyses(Box<Session>, u8),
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
        let permissions = Permissions {
            programs: args.allow_shell,
            protected: args.common.output.iter().cloned().collect(),
        };
        let report = Interpreter::new(&mut self.simulator, &mut output, cancel, permissions)
            .run(&self.script);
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
            return Ok(After::Analyses(Box::new(session), failed));
        }
        if !report.simulated {
            console.error(
                "the script ran no simulation, and the netlist has no `.print` or similar \
                 statement that asks for one",
            );
            return Ok(After::Stop(SIMULATION));
        }
        if self.simulator.session().is_ok_and(|session| !session.analyses().is_empty()) {
            console.note(
                "only the script ran, as in ngspice: the netlist asks for no results of its own \
                 analyses with `.print`, `.plot`, `.meas` or `.op`; `--analysis` runs them too",
            );
        }
        Ok(After::Stop(failed))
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
}
