//! `rusage`: how much the analyses of a script took.

use std::fmt::Write;
use std::time::Instant;

use super::{Done, Interpreter};
use crate::lexer::words;
use crate::simulator::Usage;

/// What `rusage` can tell.
const KNOWN: [&str; 12] = [
    "time",
    "cputime",
    "totalcputime",
    "space",
    "temp",
    "tnom",
    "equations",
    "tranpoints",
    "accept",
    "rejected",
    "traniter",
    "decklineno",
];

/// Those that ngspice measures, but Ohmic does not.
const UNMEASURED: [&str; 12] = [
    "netloadtime",
    "netparsetime",
    "faults",
    "loadtime",
    "reordertime",
    "lutime",
    "solvetime",
    "trantime",
    "trancuriters",
    "transolvetime",
    "tranlutime",
    "totiter",
];

/// The clocks of a script, and what its analyses took together.
pub(super) struct Meter {
    begun: Instant,
    asked: Instant,
    total: Usage,
}

impl Meter {
    pub(super) fn new() -> Self {
        let now = Instant::now();
        Self { begun: now, asked: now, total: Usage::default() }
    }

    /// Adds a run.
    pub(super) fn add(&mut self, usage: &Usage) {
        let (seconds, work) = (self.total.seconds + usage.seconds, self.total.work);
        self.total = Usage { seconds, work: work.plus(&usage.work), ..*usage };
    }
}

impl Interpreter<'_> {
    pub(super) fn show_usage(&mut self, text: &str) -> Done {
        let mut names = words(text);
        if names.is_empty() {
            names = ["time", "totalcputime", "space"].map(str::to_owned).to_vec();
        } else if names.iter().any(|name| name == "all" || name == "everything") {
            names = KNOWN.map(str::to_owned).to_vec();
        }
        let mut lines = String::new();
        for name in names {
            match self.usage(&name) {
                Some((what, value)) => {
                    let _ = writeln!(lines, "{what} = {value}");
                }
                None if UNMEASURED.contains(&&*name) => {
                    self.warn(&format!("`rusage {name}` is not measured"));
                }
                None => return Err(format!("`rusage` knows no `{name}`")),
            }
        }
        self.print(&lines);
        Ok(())
    }

    /// The description and the value of one resource.
    fn usage(&mut self, name: &str) -> Option<(&'static str, String)> {
        let Usage { seconds, work, equations, temperatures: [temp, tnom] } = self.meter.total;
        let steps = work.accepted_steps + work.rejected_steps + work.failed_steps;
        Some(match name {
            "time" => ("Total analysis time (seconds)", seconds.to_string()),
            "cputime" => {
                let before = std::mem::replace(&mut self.meter.asked, Instant::now());
                (
                    "Elapsed time since last call (seconds)",
                    before.elapsed().as_secs_f64().to_string(),
                )
            }
            "totalcputime" => {
                let elapsed = self.meter.begun.elapsed().as_secs_f64();
                ("Total elapsed time (seconds)", elapsed.to_string())
            }
            "space" => ("Memory in use (MB)", memory().unwrap_or("not known here".to_owned())),
            "temp" => ("Operating temperature", temp.to_string()),
            "tnom" => ("Nominal temperature", tnom.to_string()),
            "equations" => ("Circuit equations", equations.to_string()),
            "tranpoints" => ("Transient timepoints", steps.to_string()),
            "accept" => ("Accepted timepoints", work.accepted_steps.to_string()),
            "rejected" => {
                ("Rejected timepoints", (work.rejected_steps + work.failed_steps).to_string())
            }
            "traniter" => {
                ("Transient iterations", (work.start_iterations + work.iterations).to_string())
            }
            "decklineno" => {
                ("Number of lines in the deck", self.simulator.listing().len().to_string())
            }
            _ => return None,
        })
    }
}

/// The memory of this process in megabytes, where the system tells it in a file.
fn memory() -> Option<String> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"))?;
    let kibibytes: f64 = line.split_whitespace().next()?.parse().ok()?;
    Some(format!("{:.1}", kibibytes * 1024.0 / 1e6))
}
