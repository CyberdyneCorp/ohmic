//! Commands that pause analyses and go on with them: `stop`, `step`, `resume`, and `status` and
//! `delete`, which list and remove what `stop` and `save` ask for.

use std::fmt::Write;

use super::{Done, Interpreter};
use crate::lexer::words;
use crate::pausing::{Pausing, Stop};
use crate::plot::{Plot, stored_name};
use crate::print::element;
use crate::value::Vector;

/// Whether an element of a netlist can have this name. Others would divide a statement.
pub(super) fn is_element(name: &str) -> bool {
    let divides = |letter: char| letter.is_whitespace() || "\"'(){}=,;".contains(letter);
    !name.is_empty() && !name.contains("//") && !name.contains(divides)
}

/// What `status` lists.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Request {
    /// A result to keep.
    Save(String),
    Stop(Stop),
    /// Results to print at every point.
    Trace(Vec<String>),
}

impl Interpreter<'_> {
    pub(super) fn stop_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "stop" => Stop::parse(text).map(|stop| self.ask(Request::Stop(stop))),
            "status" => {
                let mut list = String::new();
                for (number, request) in &self.requests {
                    let _ = match request {
                        Request::Save(name) => writeln!(list, "{number:<4} save {name}"),
                        Request::Stop(stop) => writeln!(list, "{number:<4} {stop}"),
                        Request::Trace(names) => {
                            writeln!(list, "{number:<4} trace {}", names.join(" "))
                        }
                    };
                }
                self.print(&list);
                Ok(())
            }
            "delete" => self.delete(text),
            "trace" => match &words(text)[..] {
                [] => Err("name what to trace, as in `trace v(out)`".to_owned()),
                names => {
                    self.ask(Request::Trace(names.to_vec()));
                    Ok(())
                }
            },
            "resume" if text.is_empty() => {
                self.prepare_pauses(None);
                let outcome = self.simulator.resume();
                self.keep(outcome)
            }
            "resume" => Err("`resume` takes nothing".to_owned()),
            "step" => self.step(text),
            _ => return None,
        })
    }

    /// Adds to what `status` lists, unless it is there.
    pub(super) fn ask(&mut self, request: Request) {
        if self.requests.iter().all(|(_, known)| *known != request) {
            self.request_count += 1;
            self.requests.push((self.request_count, request));
        }
    }

    /// Prints what `trace` asks for of new results.
    pub(super) fn trace(&mut self, plot: &Plot) {
        let wanted = self.requests.iter().filter_map(|(_, request)| match request {
            Request::Trace(names) => Some(names.clone()),
            _ => None,
        });
        for names in wanted.collect::<Vec<_>>() {
            let mut columns: Vec<&Vector> = plot.vectors.first().into_iter().collect();
            let mut unknown = Vec::new();
            for name in &names {
                if name == "all" {
                    columns.extend(plot.vectors.iter().skip(1));
                    continue;
                }
                let stored = stored_name(name);
                match plot.vectors.iter().find(|vector| vector.name == stored) {
                    Some(vector) => columns.push(vector),
                    None => unknown.push(name.as_str()),
                }
            }
            if !unknown.is_empty() {
                self.warn(&format!("`trace`: there is no `{}` here", unknown.join("`, `")));
            }
            if columns.len() < 2 {
                continue;
            }
            let mut out = "Execution trace (remove with the \"delete\" command)\n".to_owned();
            let digits = self.page().digits;
            for at in 0..columns[0].len() {
                let cell = |vector: &&Vector| {
                    format!("{}: {}", vector.name, element(vector, at, digits, ","))
                };
                let cells: Vec<String> = columns.iter().map(cell).collect();
                let _ = writeln!(out, "{}", cells.join("  "));
            }
            self.print(&out);
        }
    }

    /// Tells the simulator where to pause next.
    pub(super) fn prepare_pauses(&mut self, steps: Option<usize>) {
        let stops = self.requests.iter().filter_map(|(_, request)| match request {
            Request::Stop(stop) => Some(stop.clone()),
            Request::Save(_) | Request::Trace(_) => None,
        });
        self.simulator.pause_at(Pausing { stops: stops.collect(), steps });
    }

    /// Tells the simulator what a new analysis has to know.
    pub(super) fn prepare(&mut self, steps: Option<usize>) {
        self.prepare_pauses(steps);
        self.prepare_currents();
    }

    /// Tells the simulator which currents `save` asks for. An analysis that waits goes on with
    /// those that it began with.
    pub(super) fn prepare_currents(&mut self) {
        let currents = self.requests.iter().filter_map(|(_, request)| match request {
            Request::Save(name) => name.strip_suffix("#branch").filter(|name| is_element(name)),
            Request::Stop(_) | Request::Trace(_) => None,
        });
        let currents: Vec<String> = currents.map(ToOwned::to_owned).collect();
        self.simulator.measure(&currents);
    }

    /// `step 3`: goes on for some points, or starts the analyses of the netlist.
    fn step(&mut self, text: &str) -> Done {
        let count = if text.is_empty() { Some(1) } else { text.parse().ok() };
        let count = count.filter(|count| *count > 0);
        let count = count.ok_or_else(|| format!("`{text}` is not a number of points"))?;
        let outcome = if self.simulator.is_waiting() {
            self.prepare_pauses(Some(count));
            self.simulator.resume()
        } else {
            self.prepare(Some(count));
            self.simulator.run_netlist()
        };
        self.keep(outcome)
    }

    /// `delete 1 2` or `delete all`.
    fn delete(&mut self, text: &str) -> Done {
        if text == "all" {
            self.requests.clear();
            return Ok(());
        }
        if text.is_empty() {
            return Err("name the numbers that `status` shows, or `all`".to_owned());
        }
        for word in text.split_whitespace() {
            let before = self.requests.len();
            self.requests.retain(|(number, _)| word.parse() != Ok(*number));
            if self.requests.len() == before {
                return Err(format!("`status` shows no number {word}"));
            }
        }
        Ok(())
    }
}
