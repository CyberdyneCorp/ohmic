//! Carries out scripts.

mod analyses;
mod arrays;
mod changes;
mod circuits;
mod events;
mod files;
mod measures;
mod settings;
mod show;
mod stops;
mod texts;
mod usage;
mod values;
mod vectors;

use std::collections::BTreeMap;
use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_session::Random;

use self::stops::Request;
use crate::expr::Definitions;
use crate::lexer::{Line, Redirect, clean, redirect, unquoted, words};
use crate::plot::Plots;
use crate::simulator::{Console, Simulator};
use crate::tree::{Node, Script};
use crate::variables::{Setting, Variables, enclosed, substitute};
use crate::write_access::WriteAccess;

/// Deepest nesting of files that `source` each other.
const MAX_SOURCES: usize = 20;

/// Commands in which `>` does not send the output to a file.
const KEEPS_ARROWS: [&str; 8] =
    ["let", "define", "set", "shell", "system", "circbyline", "stop", "alias"];

/// How a script may use the computer.
#[derive(Clone, Debug, Default)]
pub struct Permissions {
    /// Whether `shell` and similar commands may start programs.
    pub programs: bool,
    /// Where the script and the models of the circuit may write files. Those of the circuit
    /// itself are never written.
    pub writes: WriteAccess,
}

/// How a script ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// After its last command.
    Finished,
    /// By `quit`, with an exit code.
    Quit(u8),
    /// The user stopped it.
    Interrupted,
}

/// What a finished script did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    /// How it ended.
    pub ending: Ending,
    /// How many commands failed.
    pub errors: usize,
    /// Whether any analysis ran.
    pub simulated: bool,
}

/// What to do after a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Next,
    /// Leave this many loops.
    Break(usize),
    /// Go on with the next round of the loop this many levels up.
    Continue(usize),
    /// Go on at the label in `target`.
    Goto,
    End(Ending),
}

/// The result of a command. An error is a sentence for the user.
type Done = Result<(), String>;

/// The state of a script while it runs.
pub struct Interpreter<'a> {
    simulator: &'a mut dyn Simulator,
    console: &'a mut dyn Console,
    cancel: &'a CancelToken,
    permissions: Permissions,
    plots: Plots,
    variables: Variables,
    definitions: Definitions,
    random: Random,
    /// What the names of `alias` stand for.
    aliases: BTreeMap<String, String>,
    /// What `save` and `stop` ask for, with the numbers that `status` shows.
    requests: Vec<(usize, Request)>,
    request_count: usize,
    /// The names of `save` so far, and whether an analysis had such a result.
    saved: BTreeMap<String, bool>,
    /// The plot of a transient analysis that waits for `resume`, and its time.
    waiting: Option<(usize, f64)>,
    /// The directory of file names; `cd` changes it.
    directory: PathBuf,
    /// The files that the script has written.
    written: Vec<PathBuf>,
    /// Output on its way to a file.
    captured: Option<String>,
    /// Step, start and stop of the last `tran`, for `linearize`.
    transient: Option<[f64; 3]>,
    /// How often `fourier` ran, which names its results.
    fourier_calls: usize,
    errors: usize,
    simulated: bool,
    sources: usize,
    /// How many loops the present command is in.
    loops: usize,
    /// The labels of all open blocks, which `goto` can reach.
    labels: Vec<String>,
    /// Where `goto` goes.
    target: String,
    /// The lines of `circbyline` so far.
    typed: String,
    /// Warnings about results that were shown. A loop would repeat them.
    warned: Vec<String>,
    /// The types of vectors that `deftype` added.
    types: Vec<String>,
    meter: usage::Meter,
}

impl<'a> Interpreter<'a> {
    /// Prepares to run scripts on `simulator`.
    pub fn new(
        simulator: &'a mut dyn Simulator,
        console: &'a mut dyn Console,
        cancel: &'a CancelToken,
        permissions: Permissions,
    ) -> Self {
        simulator.set_write_access(&permissions.writes);
        let mut interpreter = Self {
            simulator,
            console,
            cancel,
            permissions,
            plots: Plots::default(),
            variables: Variables::from([
                ("oscompiled".to_owned(), operating_system()),
                ("sourcepath".to_owned(), Setting::List(vec![".".to_owned()])),
            ]),
            definitions: Definitions::new(),
            random: Random::new(1),
            aliases: BTreeMap::new(),
            requests: Vec::new(),
            request_count: 0,
            saved: BTreeMap::new(),
            waiting: None,
            directory: PathBuf::new(),
            written: Vec::new(),
            captured: None,
            transient: None,
            fourier_calls: 0,
            errors: 0,
            simulated: false,
            sources: 0,
            loops: 0,
            labels: Vec::new(),
            target: String::new(),
            typed: String::new(),
            warned: Vec::new(),
            types: Vec::new(),
            meter: usage::Meter::new(),
        };
        interpreter.take_constants();
        interpreter
    }

    /// Puts the values of `.csparam` among the constants.
    fn take_constants(&mut self) {
        for (name, value) in self.simulator.constants() {
            self.plots.set_constant(&name, value);
        }
    }

    /// Takes what a circuit that was just loaded has to say and to give.
    fn take_circuit(&mut self) {
        self.take_constants();
        self.warn_of_results();
    }

    /// Runs a script. As in ngspice it goes on after a command that fails.
    pub fn run(&mut self, script: &Script) -> Report {
        let ending = match self.script(script) {
            Flow::End(ending) => ending,
            _ => Ending::Finished,
        };
        if !self.typed.is_empty() {
            self.errors += 1;
            self.console.error("the circuit of `circbyline` has no `.end`, so it was not read");
        }
        if let Some((_, time)) = self.waiting.filter(|_| self.simulator.is_waiting()) {
            self.warn(&format!(
                "a transient analysis still waits at {time:e} s; `resume` goes on with it"
            ));
        }
        self.warn_of_saves();
        Report { ending, errors: self.errors, simulated: self.simulated }
    }

    fn script(&mut self, script: &Script) -> Flow {
        for (line, mistake) in &script.mistakes {
            self.fail(line, mistake);
        }
        self.nodes(&script.nodes)
    }

    fn fail(&mut self, line: &Line, message: &str) {
        self.errors += 1;
        self.console.error(&format!("{}: {message}", line.place));
    }

    fn warn(&mut self, message: &str) {
        self.console.warning(message);
    }

    /// Shows what models wrote and what the simulator warned of, each warning once in a
    /// script.
    fn warn_of_results(&mut self) {
        for text in self.simulator.take_texts() {
            self.print(&format!("{text}\n"));
        }
        for note in self.simulator.take_notes() {
            if !self.warned.contains(&note) {
                self.console.note(&note);
                self.warned.push(note);
            }
        }
        for warning in self.simulator.take_warnings() {
            if !self.warned.contains(&warning) {
                self.console.warning(&warning);
                self.warned.push(warning);
            }
        }
        for failure in self.simulator.take_failures() {
            if !self.warned.contains(&failure) {
                self.errors += 1;
                self.console.error(&failure);
                self.warned.push(failure);
            }
        }
    }

    fn print(&mut self, text: &str) {
        match &mut self.captured {
            Some(captured) => captured.push_str(text),
            None => self.console.output(text),
        }
    }

    fn nodes(&mut self, nodes: &[Node]) -> Flow {
        let outer = self.labels.len();
        self.labels.extend(nodes.iter().filter_map(label).map(ToOwned::to_owned));
        let flow = self.in_turn(nodes);
        self.labels.truncate(outer);
        flow
    }

    /// Runs commands in turn, going to the labels among them.
    fn in_turn(&mut self, nodes: &[Node]) -> Flow {
        let mut at = 0;
        while let Some(node) = nodes.get(at) {
            if self.cancel.check().is_err() {
                return Flow::End(Ending::Interrupted);
            }
            at += 1;
            let flow = self.node(node);
            if flow == Flow::Goto {
                let place = nodes.iter().position(|node| label(node) == Some(&self.target));
                // A label that is not here belongs to a block around this one.
                let Some(place) = place else { return flow };
                at = place;
            } else if flow != Flow::Next {
                return flow;
            }
        }
        Flow::Next
    }

    fn node(&mut self, node: &Node) -> Flow {
        match node {
            Node::Command(line) => self.command(line),
            Node::If(branches, otherwise) => {
                for (line, body) in branches {
                    match self.condition(line) {
                        Some(true) => return self.nodes(body),
                        Some(false) => {}
                        None => return Flow::Next,
                    }
                }
                self.nodes(otherwise)
            }
            Node::While(line, body) => {
                self.repeat(body, |this, _| this.condition(line).unwrap_or(false))
            }
            Node::DoWhile(line, body) => {
                self.repeat(body, |this, round| round == 0 || this.condition(line).unwrap_or(false))
            }
            Node::Repeat(line, body) => self.counted(line, body),
            Node::Foreach(line, body) => self.foreach(line, body),
            Node::Break(line) => self.levels(line).map_or(Flow::Next, Flow::Break),
            Node::Label(line) => {
                if label(node).is_none() {
                    self.fail(line, "expected `label name`");
                }
                Flow::Next
            }
            Node::Continue(line) => self.levels(line).map_or(Flow::Next, Flow::Continue),
        }
    }

    /// Runs `body` as long as `more` says, with the number of the round.
    fn repeat(&mut self, body: &[Node], more: impl FnMut(&mut Self, usize) -> bool) -> Flow {
        self.loops += 1;
        let flow = self.rounds(body, more);
        self.loops -= 1;
        flow
    }

    fn rounds(&mut self, body: &[Node], mut more: impl FnMut(&mut Self, usize) -> bool) -> Flow {
        let mut round = 0;
        while more(self, round) {
            round += 1;
            // An empty body would never look for a request to stop.
            if self.cancel.check().is_err() {
                return Flow::End(Ending::Interrupted);
            }
            match self.nodes(body) {
                Flow::Next | Flow::Continue(1) => {}
                Flow::Break(1) => break,
                Flow::Break(levels) => return Flow::Break(levels - 1),
                Flow::Continue(levels) => return Flow::Continue(levels - 1),
                leave @ (Flow::End(_) | Flow::Goto) => return leave,
            }
        }
        Flow::Next
    }

    /// `repeat 3`, or without end when there is no number.
    fn counted(&mut self, line: &Line, body: &[Node]) -> Flow {
        let Some(count) = self.substituted(line) else { return Flow::Next };
        if count.is_empty() {
            return self.repeat(body, |_, _| true);
        }
        let number = self.number(&count).ok().filter(|n| *n >= 0.0 && n.fract() == 0.0);
        let Some(number) = number else {
            self.fail(line, &format!("`repeat` needs a whole number, not `{count}`"));
            return Flow::Next;
        };
        self.repeat(body, |_, round| (round as f64) < number)
    }

    fn foreach(&mut self, line: &Line, body: &[Node]) -> Flow {
        let Some(text) = self.substituted(line) else { return Flow::Next };
        let (variable, list) = text.split_once(char::is_whitespace).unwrap_or((&text, ""));
        if variable.is_empty() {
            self.fail(line, "expected `foreach variable value ...`");
            return Flow::Next;
        }
        // Parentheses around the list are common and mean nothing, unlike
        // those in `v(out)`.
        let words: Vec<String> = words(without_parentheses(list))
            .iter()
            .map(|word| without_parentheses(unquoted(word)).to_owned())
            .filter(|word| !word.is_empty())
            .collect();
        self.repeat(body, |this, round| {
            let Some(word) = words.get(round) else { return false };
            this.variables.insert(variable.to_owned(), Setting::Text(word.clone()));
            true
        })
    }

    /// The number after `break` and `continue`: how many loops they concern.
    fn levels(&mut self, line: &Line) -> Option<usize> {
        let text = self.substituted(line)?;
        let levels = if text.is_empty() { Some(1) } else { text.parse().ok() };
        let levels = levels.filter(|levels| *levels > 0);
        let Some(levels) = levels else {
            self.fail(line, &format!("`{text}` is not a number of loops"));
            return None;
        };
        if levels > self.loops {
            let keyword = line.keyword();
            self.fail(
                line,
                &match self.loops {
                    0 => format!("`{keyword}` is not in a loop"),
                    open => format!("`{keyword} {levels}` is in {open} loops only"),
                },
            );
            return None;
        }
        Some(levels)
    }

    /// Evaluates the condition of a block. `None` means that it has no value.
    fn condition(&mut self, line: &Line) -> Option<bool> {
        let text = self.substituted(line)?;
        match self.truth(&text) {
            Ok(value) => Some(value),
            Err(error) => {
                self.fail(line, &error);
                None
            }
        }
    }

    /// The truth of a condition. Texts in quotes can be compared too, which
    /// ngspice only does with `strcmp`.
    fn truth(&mut self, text: &str) -> Result<bool, String> {
        for (symbol, wanted) in [("<>", false), ("!=", false), ("==", true), ("=", true)] {
            if let Some((a, b)) = text.split_once(symbol)
                && let (Some(a), Some(b)) = (quoted(a), quoted(b))
            {
                return Ok((a == b) == wanted);
            }
        }
        Ok(self.value(text)?.is_true())
    }

    /// The arguments of `line` with the values of variables.
    fn substituted(&mut self, line: &Line) -> Option<String> {
        let (text, errors) = self.fill(line.arguments());
        for error in &errors {
            self.fail(line, error);
        }
        errors.is_empty().then(|| text.trim().to_owned())
    }

    fn fill(&mut self, text: &str) -> (String, Vec<String>) {
        if !text.contains('$') {
            return (text.to_owned(), Vec::new());
        }
        substitute(text, self)
    }

    /// Runs a command after putting what an alias stands for in its place.
    fn command(&mut self, line: &Line) -> Flow {
        let mut line = line.clone();
        // A meaning may begin with another alias, or with the command that has its name.
        for _ in 0..=self.aliases.len() {
            let keyword = line.keyword().to_owned();
            let Some(meaning) = self.aliases.get(&keyword) else { return self.execute(&line) };
            let text = format!("{meaning} {}", line.arguments());
            let meant = Line { text, place: line.place.clone() };
            let Some(meant) = clean(&[meant]).pop() else { return Flow::Next };
            line = meant;
            if line.keyword() == keyword {
                return self.execute(&line);
            }
        }
        self.fail(&line, "the alias leads back to itself");
        Flow::Next
    }

    fn execute(&mut self, line: &Line) -> Flow {
        let keyword = line.keyword().to_owned();
        if matches!(&keyword[..], "osdi" | "pre_osdi") {
            // The circuit got its models when it was read. Those loaded from now on can use these.
            self.simulator.add_models(line).iter().for_each(|warning| self.warn(warning));
            return Flow::Next;
        }
        let (text, errors) = self.fill(line.arguments());
        for error in &errors {
            self.fail(line, error);
        }
        // `echo` shows what remains; other commands would do something else.
        if !errors.is_empty() && keyword != "echo" {
            return Flow::Next;
        }
        let redirects = !KEEPS_ARROWS.contains(&keyword.as_str());
        let split = if redirects { redirect(&text) } else { Ok((text.as_str(), None)) };
        let (text, target) = match split {
            Ok(split) => split,
            Err(error) => {
                self.fail(line, &error);
                return Flow::Next;
            }
        };
        if target.is_some() {
            self.captured = Some(String::new());
        }
        let result = self.dispatch(&keyword, text.trim());
        let captured = self.captured.take();
        let result = match (result, target, captured) {
            (Ok(flow), Some(Redirect { path, append }), Some(captured)) => {
                self.redirect_to(&path, &captured, append).map(|()| flow)
            }
            (result, ..) => result,
        };
        result.unwrap_or_else(|error| {
            self.fail(line, &error);
            Flow::Next
        })
    }

    fn dispatch(&mut self, keyword: &str, text: &str) -> Result<Flow, String> {
        if keyword == "quit" || keyword == "exit" {
            let code = if text.is_empty() { Some(0) } else { text.parse().ok() };
            let code = code.ok_or_else(|| format!("`{text}` is not an exit code (0 to 255)"))?;
            return Ok(Flow::End(Ending::Quit(code)));
        }
        match keyword {
            "source" => return self.source(text),
            "circbyline" => return self.type_circuit(text),
            "goto" => {
                if !self.labels.iter().any(|label| label == text) {
                    return Err(format!("there is no label `{text}` here or in a block around"));
                }
                text.clone_into(&mut self.target);
                return Ok(Flow::Goto);
            }
            _ => {}
        }
        let done = self
            .vector_command(keyword, text)
            .or_else(|| self.array_command(keyword, text))
            .or_else(|| self.analysis_command(keyword, text))
            .or_else(|| self.stop_command(keyword, text))
            .or_else(|| self.change_command(keyword, text))
            .or_else(|| self.circuit_command(keyword, text))
            .or_else(|| self.show_command(keyword, text))
            .or_else(|| self.event_command(keyword, text))
            .or_else(|| self.measure_command(keyword, text))
            .or_else(|| self.text_command(keyword, text))
            .or_else(|| self.setting_command(keyword, text))
            .or_else(|| self.file_command(keyword, text))
            .or_else(|| self.known_but_unsupported(keyword));
        done.unwrap_or_else(|| Err(format!("there is no command `{keyword}`")))?;
        Ok(if self.cancel.check().is_err() { Flow::End(Ending::Interrupted) } else { Flow::Next })
    }

    /// Commands of ngspice that do nothing here, and say so.
    fn known_but_unsupported(&mut self, keyword: &str) -> Option<Done> {
        const DRAWING: [&str; 7] =
            ["plot", "iplot", "gnuplot", "pyplot", "hardcopy", "asciiplot", "xgraph"];
        const UNSUPPORTED: [&str; 9] = [
            "ac_analysis",
            "aspice",
            "bug",
            "check_ifparm",
            "codemodel",
            "history",
            "iprint",
            "sysinfo",
            "where",
        ];
        if DRAWING.contains(&keyword) {
            self.warn(&format!(
                "`{keyword}` is not drawn here; `ohmic tui` shows the waveforms of a netlist"
            ));
            return Some(Ok(()));
        }
        let known = UNSUPPORTED.contains(&keyword);
        known.then(|| Err(format!("the command `{keyword}` of ngspice is not supported")))
    }

    /// The whole number in a variable, such as `width`.
    fn count(&self, name: &str) -> Option<usize> {
        match self.variables.get(name) {
            Some(Setting::Number(value)) if *value >= 0.0 => Some(*value as usize),
            _ => None,
        }
    }

    fn is_set(&self, name: &str) -> bool {
        self.variables.contains_key(name)
    }
}

/// The name of a label.
fn label(node: &Node) -> Option<&str> {
    match node {
        Node::Label(line) => Some(line.arguments()).filter(|name| !name.is_empty()),
        _ => None,
    }
}

/// The number that ngspice has for the system it was compiled for.
fn operating_system() -> Setting {
    Setting::Number(match std::env::consts::OS {
        "freebsd" => 3.0,
        "openbsd" => 4.0,
        "solaris" => 5.0,
        "linux" => 6.0,
        "macos" => 7.0,
        "windows" => 8.0,
        _ => 0.0,
    })
}

/// The text without the parentheses around the whole of it.
fn without_parentheses(text: &str) -> &str {
    let text = text.trim();
    match enclosed(text, '(', ')') {
        Some((inside, length)) if length == text.len() => inside.trim(),
        _ => text,
    }
}

/// The inside of a text in double quotes.
fn quoted(text: &str) -> Option<&str> {
    text.trim().strip_prefix('"')?.strip_suffix('"').filter(|inside| !inside.contains('"'))
}
