//! Connects the model to the terminal and to the simulation thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ohmic_base::CancelToken;
use ohmic_results::Table;
use termite::immediate::{ImmediateEvent, ImmediateTerminal};
use termite::{ColorPolicy, Error, InputModes, NoColorPreference, SessionOptions, Theme};

use crate::app::{App, Effect};
use crate::theme::Appearance;
use crate::worker::{NetlistFile, Runner, Simulator, Wake, watched};

/// How long to sleep without input or news. Anything that matters wakes the
/// loop earlier, so this only bounds how late a missed resize is noticed.
const IDLE: Duration = Duration::from_millis(500);

/// The most news taken in before the screen is drawn again, so that a fast
/// simulation cannot keep the keyboard waiting.
const NEWS_PER_FRAME: usize = 64;

/// Opens the interface on the netlist at `path` and returns when the user quits.
///
/// The netlist is simulated on another thread. A file that cannot be read is
/// reported inside the interface, where it can be corrected and run again.
pub fn run(path: &Path) -> Result<(), termite::Error> {
    let mut terminal = open_terminal()?;
    let simulator = Arc::new(NetlistFile(path.to_owned()));
    let mut bench = Workbench::new(&mut terminal, path.to_owned(), simulator)?;
    let outcome = bench.run(&mut terminal);
    let closed = terminal.close();
    outcome.and(closed)
}

/// Opens the interface on finished tables, such as those of a raw file, and
/// returns when the user quits. `title` appears in the title bar.
pub fn open_tables(title: impl Into<String>, tables: Vec<Table>) -> Result<(), termite::Error> {
    let mut terminal = open_terminal()?;
    let app = App::from_tables(title, tables).with_appearance(terminal_appearance());
    let outcome = Workbench { app, runner: None }.run(&mut terminal);
    let closed = terminal.close();
    outcome.and(closed)
}

fn open_terminal() -> Result<ImmediateTerminal, Error> {
    let input = InputModes::NONE.with_mouse(true).with_paste(true);
    let options = SessionOptions::new().with_input(input);
    let mut terminal = ImmediateTerminal::with_options(options, Theme::default())?;
    let policy = ColorPolicy::new().with_no_color(NoColorPreference::Environment);
    terminal.session_mut().set_color_policy(policy)?;
    Ok(terminal)
}

fn terminal_appearance() -> Appearance {
    Appearance::from_terminal(std::env::var("COLORFGBG").ok().as_deref())
}

/// The simulation side of a workbench that has a netlist.
struct Engine {
    file: PathBuf,
    runner: Runner,
    /// Stops the thread that watches the files.
    watch: CancelToken,
}

/// The model with whatever feeds it.
struct Workbench {
    app: App,
    runner: Option<Engine>,
}

impl Workbench {
    /// Opens a netlist and starts the first run.
    fn new(
        terminal: &mut ImmediateTerminal,
        file: PathBuf,
        simulator: Arc<dyn Simulator>,
    ) -> Result<Self, Error> {
        let waker = terminal.waker();
        // A closed session cannot be woken and no longer needs to be.
        let wake: Wake = Arc::new(move || {
            waker.wake();
        });
        let mut runner = Runner::new(simulator, wake);
        runner.start().map_err(Error::Io)?;
        let app = App::from_file(file.clone()).with_appearance(terminal_appearance());
        let engine = Engine { file, runner, watch: CancelToken::default() };
        Ok(Self { app, runner: Some(engine) })
    }

    fn run(&mut self, terminal: &mut ImmediateTerminal) -> Result<(), Error> {
        let mut wait = Duration::ZERO;
        while !self.turn(terminal, wait)? {
            wait = IDLE;
        }
        Ok(())
    }

    /// Takes in what happened within `wait`, then draws. Returns whether the
    /// user asked to leave.
    fn turn(&mut self, terminal: &mut ImmediateTerminal, wait: Duration) -> Result<bool, Error> {
        let more = self.take_news()?;
        let mut wait = if more { Duration::ZERO } else { wait };
        // Input that is already waiting, such as a fast mouse drag, is taken
        // in at once: only its final result is worth drawing.
        while let Some(event) = terminal.poll_event(wait)? {
            wait = Duration::ZERO;
            if let ImmediateEvent::Input(input) = event {
                self.app.handle(&input);
                if self.app.wants_to_quit() {
                    return Ok(true);
                }
            }
        }
        self.take_news()?;
        self.carry_out()?;
        let app = &mut self.app;
        terminal.draw(|frame| app.draw(frame))?;
        Ok(false)
    }

    /// Hands news from the simulation to the model. Returns whether there may
    /// be more.
    fn take_news(&mut self) -> Result<bool, Error> {
        let Some(engine) = &mut self.runner else { return Ok(false) };
        for _ in 0..NEWS_PER_FRAME {
            let Some(event) = engine.runner.next_event() else { return Ok(false) };
            if let Some(files) = watched(&engine.file, &event) {
                engine.watch.cancel();
                engine.watch = CancelToken::default();
                engine.runner.watch(files, engine.watch.clone()).map_err(Error::Io)?;
            }
            self.app.receive(event);
        }
        Ok(true)
    }

    fn carry_out(&mut self) -> Result<(), Error> {
        for effect in self.app.take_effects() {
            let Some(engine) = &mut self.runner else { continue };
            match effect {
                Effect::Run => engine.runner.start().map_err(Error::Io)?,
                Effect::Stop => engine.runner.stop(),
                // Leaving is decided right after the input that asks for it.
                Effect::Quit => {}
            }
        }
        Ok(())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.watch.cancel();
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
