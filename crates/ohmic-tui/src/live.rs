//! Connects the model to the terminal and to the simulation thread.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::LoadContext;
use termite::immediate::{ImmediateEvent, ImmediateTerminal};
use termite::{ColorPolicy, Error, InputModes, NoColorPreference, SessionOptions, Theme};

use crate::app::command::Action;
use crate::app::{App, Effect, SaveRequest, Written};
use crate::event::Event;
use crate::theme::Appearance;
use crate::worker::{Netlist, Runner, Simulator, Wake};

/// How long to sleep without input or news. Anything that matters wakes the
/// loop earlier, so this only bounds how late a missed resize is noticed.
const IDLE: Duration = Duration::from_millis(500);

/// The most news taken in before the screen is drawn again, so that a fast
/// simulation cannot keep the keyboard waiting.
const NEWS_PER_FRAME: usize = 64;

/// A netlist to open in the interface.
#[derive(Clone, Debug)]
pub struct Document {
    path: Option<PathBuf>,
    /// The text of the file, unless there is no file yet.
    text: Option<String>,
    context: LoadContext,
}

impl Document {
    /// Reads the file at `path`. A file that does not exist, or no path at
    /// all, gives a new netlist. Nothing is written until the user saves.
    pub fn open(path: Option<&Path>) -> std::io::Result<Self> {
        let Some(path) = path else { return Ok(Self::new(None, None)) };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == ErrorKind::NotFound && has_folder(path) => None,
            Err(error) => return Err(error),
        };
        Ok(Self::new(Some(path.to_owned()), text))
    }

    fn new(path: Option<PathBuf>, text: Option<String>) -> Self {
        Self { path, text, context: LoadContext::default() }
    }

    /// The same document, read in these surroundings whenever it is simulated.
    #[must_use]
    pub fn with_context(self, context: LoadContext) -> Self {
        Self { context, ..self }
    }
}

/// Whether the folder exists in which a new file would be.
fn has_folder(path: &Path) -> bool {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    folder.is_none_or(Path::is_dir)
}

/// Opens the interface on a netlist and returns when the user quits.
///
/// A netlist from a file is simulated at once, on another thread.
pub fn run(document: Document) -> Result<(), termite::Error> {
    let mut terminal = open_terminal()?;
    let mut bench = Workbench::new(&mut terminal, document, simulate_netlist)?;
    let outcome = bench.run(&mut terminal);
    let closed = terminal.close();
    outcome.and(closed)
}

/// Opens the interface on finished tables, such as those of a raw file, and
/// returns when the user quits. `title` appears in the title bar.
pub fn open_tables(title: impl Into<String>, tables: Vec<Table>) -> Result<(), termite::Error> {
    let mut terminal = open_terminal()?;
    let app = App::from_tables(title, tables).with_appearance(terminal_appearance());
    let outcome = Workbench { app, engine: None }.run(&mut terminal);
    let closed = terminal.close();
    outcome.and(closed)
}

fn open_terminal() -> Result<ImmediateTerminal, Error> {
    let input = InputModes::NONE.with_mouse(true).with_paste(true);
    let options = SessionOptions::new().with_input(input);
    let mut terminal = ImmediateTerminal::with_options(options, Theme::default())?;
    let policy = ColorPolicy::new().with_no_color(NoColorPreference::Environment);
    terminal.session_mut().set_color_policy(policy)?;
    terminal.session_mut().set_clipboard_export(true)?;
    Ok(terminal)
}

fn terminal_appearance() -> Appearance {
    Appearance::from_terminal(std::env::var("COLORFGBG").ok().as_deref())
}

/// Makes what simulates a text as the netlist of a file.
type Prepare = fn(PathBuf, String, LoadContext) -> Arc<dyn Simulator>;

fn simulate_netlist(path: PathBuf, text: String, context: LoadContext) -> Arc<dyn Simulator> {
    Arc::new(Netlist { path, text, context })
}

/// The simulation side of a workbench that has a netlist.
struct Engine {
    prepare: Prepare,
    context: LoadContext,
    runner: Runner,
    /// Files that the last run included.
    includes: Vec<PathBuf>,
    /// Stops the thread that watches the files.
    watch: CancelToken,
}

impl Engine {
    /// Watches the netlist and its included files from now on.
    fn watch(&mut self, app: &App) -> Result<(), Error> {
        self.watch.cancel();
        let Some(path) = app.buffer.as_ref().and_then(|buffer| buffer.path.clone()) else {
            return Ok(());
        };
        let includes = self.includes.iter().filter(|file| **file != path).cloned();
        let files = std::iter::once(path.clone()).chain(includes).collect();
        self.watch = CancelToken::default();
        self.runner.watch(files, self.watch.clone()).map_err(Error::Io)
    }
}

/// The model with whatever feeds it.
struct Workbench {
    app: App,
    engine: Option<Engine>,
}

impl Workbench {
    /// Opens a netlist, and starts the first run if it is from a file.
    fn new(
        terminal: &mut ImmediateTerminal,
        document: Document,
        prepare: Prepare,
    ) -> Result<Self, Error> {
        let waker = terminal.waker();
        // A closed session cannot be woken and no longer needs to be.
        let wake: Wake = Arc::new(move || {
            waker.wake();
        });
        let (exists, context) = (document.text.is_some(), document.context);
        let mut app =
            App::from_netlist(document.path, document.text).with_appearance(terminal_appearance());
        if exists {
            app.apply(Action::Rerun);
        }
        let (includes, watch) = (Vec::new(), CancelToken::default());
        let mut engine = Engine { prepare, context, runner: Runner::new(wake), includes, watch };
        engine.watch(&app)?;
        let mut bench = Self { app, engine: Some(engine) };
        bench.carry_out(terminal)?;
        Ok(bench)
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
                if self.carry_out(terminal)? {
                    return Ok(true);
                }
            }
        }
        self.take_news()?;
        self.carry_out(terminal)?;
        let app = &mut self.app;
        terminal.draw(|frame| app.draw(frame))?;
        Ok(false)
    }

    /// Hands news from the simulation to the model. Returns whether there may
    /// be more.
    fn take_news(&mut self) -> Result<bool, Error> {
        let Some(engine) = &mut self.engine else { return Ok(false) };
        for _ in 0..NEWS_PER_FRAME {
            let Some(event) = engine.runner.next_event() else { return Ok(false) };
            let includes = match &event {
                Event::Loaded { sources, .. } => {
                    Some(sources.iter().skip(1).map(|source| source.path.clone()).collect())
                }
                _ => None,
            };
            self.app.receive(event);
            if let Some(includes) = includes.filter(|includes| *includes != engine.includes) {
                engine.includes = includes;
                engine.watch(&self.app)?;
            }
        }
        Ok(true)
    }

    /// Does what the model asks for. Returns whether the user leaves.
    fn carry_out(&mut self, terminal: &mut ImmediateTerminal) -> Result<bool, Error> {
        loop {
            let effects = self.app.take_effects();
            if effects.is_empty() {
                return Ok(false);
            }
            for effect in effects {
                match (effect, &mut self.engine) {
                    (Effect::Quit, _) => return Ok(true),
                    (Effect::Copy(text), _) => {
                        // Terminals without a clipboard ignore it; pasting
                        // inside the editor works either way.
                        terminal.session_mut().copy_to_clipboard(text)?;
                    }
                    (Effect::Save(request), Some(engine)) => {
                        let outcome = write(&request);
                        let saved = outcome == Written::Saved;
                        self.app.written(request, outcome);
                        if saved {
                            engine.watch(&self.app)?;
                        }
                    }
                    (Effect::Run, Some(engine)) => {
                        let Some(buffer) = &self.app.buffer else { continue };
                        // A netlist without a name includes files from the
                        // folder in which the program was started.
                        let path = buffer.path.clone().unwrap_or_else(|| "untitled.cir".into());
                        let simulator = (engine.prepare)(
                            path,
                            buffer.text().to_owned(),
                            engine.context.clone(),
                        );
                        engine.runner.start(simulator).map_err(Error::Io)?;
                    }
                    (Effect::Stop, Some(engine)) => engine.runner.stop(),
                    (Effect::Save(_) | Effect::Run | Effect::Stop, None) => {}
                }
            }
        }
    }
}

/// Writes a file, unless it holds something that the user has not seen.
fn write(request: &SaveRequest) -> Written {
    let known = request.known.as_ref().map(String::as_bytes);
    let outcome = match std::fs::read(&request.path) {
        Ok(found) if !request.replace && Some(found.as_slice()) != known => {
            return Written::Occupied;
        }
        Ok(_) => std::fs::write(&request.path, &request.text),
        // Another program may create the file at the same moment.
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let created = OpenOptions::new().write(true).create_new(true).open(&request.path);
            created.and_then(|mut file| file.write_all(request.text.as_bytes()))
        }
        Err(error) => Err(error),
    };
    match outcome {
        Ok(()) => Written::Saved,
        Err(error) => Written::Failed(error.to_string()),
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
