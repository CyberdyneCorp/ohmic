//! Times single simulations and counts the work they take.
//!
//! Run with `just bench-speed`, or
//! `cargo run --release -p ohmic-session --example speed -- [RUNS] [DECK...]`.
//! Without decks it runs four built-in circuits. Results are discarded, so the
//! times leave out writing files. Compare only the best times: everything else
//! on the machine makes a run slower, and nothing makes it faster.
#![allow(clippy::print_stdout, reason = "printing is the purpose of this program")]

use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ohmic_base::{CancelToken, SimResult, SimWarning};
use ohmic_device::AnalysisSpec;
use ohmic_results::{Observer, Progress, ResultSink, Run, TableInfo, Work};
use ohmic_session::Session;

/// Runs of each circuit when no number is given.
const RUNS: usize = 5;

/// Discards rows and keeps the counters.
#[derive(Default)]
struct Counter(Work);

impl Observer for Counter {
    fn progress(&mut self, progress: &Progress) {
        if let Progress::Finished(work) = progress {
            self.0 = *work;
        }
    }

    fn warning(&mut self, warning: &SimWarning) {
        eprintln!("warning: {warning}");
    }
}

struct Discard;

impl ResultSink for Discard {
    fn begin(&mut self, _info: &TableInfo) -> SimResult<()> {
        Ok(())
    }

    fn row(&mut self, _row: &[f64]) -> SimResult<()> {
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        Ok(())
    }
}

/// A chain of CMOS inverters driven by a pulse: many transistors, sparse matrix.
fn inverters(count: usize) -> String {
    let mut deck = String::from(
        "inverter chain
         vdd vdd 0 3.3
         vin n0 0 pulse(0 3.3 1n 0.1n 0.1n 5n 10n)
         .model n nmos(vto=0.5 kp=200u lambda=0.05 tox=8n cgso=0.2n cgdo=0.2n cj=1m)
         .model p pmos(vto=-0.5 kp=80u lambda=0.05 tox=8n cgso=0.2n cgdo=0.2n cj=1m)\n",
    );
    for k in 0..count {
        let next = k + 1;
        let _ = writeln!(deck, "mp{k} n{next} n{k} vdd vdd p w=5u l=0.5u ad=5p as=5p");
        let _ = writeln!(deck, "mn{k} n{next} n{k} 0 0 n w=2u l=0.5u ad=2p as=2p");
        let _ = writeln!(deck, "c{k} n{next} 0 10f");
    }
    deck + ".tran 10p 20n\n.end\n"
}

/// A square mesh of resistors with capacitors and diodes: a matrix that fills in.
fn mesh(side: usize) -> String {
    let mut deck = String::from(
        "mesh
         v1 n0_0 0 pulse(0 3 0 1n 1n 5n 10n)
         .model d d(is=1e-14 cjo=0.1p tt=1n)\n",
    );
    for (x, y) in (0..side).flat_map(|x| (0..side).map(move |y| (x, y))) {
        if x + 1 < side {
            let _ = writeln!(deck, "rh{x}_{y} n{x}_{y} n{}_{y} 100", x + 1);
        }
        if y + 1 < side {
            let _ = writeln!(deck, "rv{x}_{y} n{x}_{y} n{x}_{} 100", y + 1);
        }
        let _ = writeln!(deck, "c{x}_{y} n{x}_{y} 0 10f");
        if (x + y) % 3 == 0 {
            let _ = writeln!(deck, "d{x}_{y} n{x}_{y} 0 d");
        }
    }
    deck + ".tran 0.1n 20n\n.end\n"
}

/// Differential bipolar pairs that share an input.
fn bipolar(pairs: usize) -> String {
    let mut deck = String::from(
        "bipolar pairs
         vcc vcc 0 5
         vref ref 0 3.2
         vin in 0 sin(3.2 0.2 50meg)
         .model q npn(is=1e-16 bf=100 vaf=50 rb=100 re=2 rc=20 cje=50f cjc=30f tf=10p)\n",
    );
    for k in 0..pairs {
        let _ = writeln!(deck, "r1_{k} vcc a{k} 1k\nr2_{k} vcc b{k} 1k\nr3_{k} e{k} 0 2.5k");
        let _ = writeln!(deck, "r4_{k} in c{k} {}", 50 + 10 * k);
        let _ = writeln!(deck, "q1_{k} a{k} c{k} e{k} q\nq2_{k} b{k} ref e{k} q");
    }
    deck + ".tran 0.1n 100n\n.end\n"
}

/// Three inverters in a ring: a tiny circuit over many steps, which shows
/// costs that do not depend on size.
fn ring() -> String {
    "ring oscillator
     vdd vdd 0 pulse(0 3.3 0 0.1n 0.1n 1 2)
     .model n nmos(vto=0.5 kp=200u lambda=0.05 tox=8n cgso=0.2n cgdo=0.2n)
     .model p pmos(vto=-0.5 kp=80u lambda=0.05 tox=8n cgso=0.2n cgdo=0.2n)
     mp1 b a vdd vdd p w=5u l=0.5u\nmn1 b a 0 0 n w=2u l=0.5u\nc1 b 0 20f
     mp2 c b vdd vdd p w=5u l=0.5u\nmn2 c b 0 0 n w=2u l=0.5u\nc2 c 0 10f
     mp3 a c vdd vdd p w=5u l=0.5u\nmn3 a c 0 0 n w=2u l=0.5u\nc3 a 0 10f
     .tran 10p 200n\n.end\n"
        .to_owned()
}

fn time(name: &str, path: PathBuf, text: String, runs: usize) -> Result<(), Box<dyn Error>> {
    let (session, loaded) = Session::parse(path, text, &[]);
    let mut session = session.ok_or_else(|| format!("{name}: {:?}", loaded.diagnostics))?;
    let is_transient = |spec: &&AnalysisSpec| matches!(spec, AnalysisSpec::Tran { .. });
    let analysis = session.analyses().iter().find(is_transient).cloned();
    let analysis = analysis.ok_or_else(|| format!("{name} has no .tran"))?;
    let (mut counter, mut times) = (Counter::default(), Vec::with_capacity(runs));
    for _ in 0..runs {
        let mut run =
            Run { sink: &mut Discard, observer: &mut counter, cancel: &CancelToken::default() };
        let started = Instant::now();
        session.run(&analysis, &mut run)?;
        times.push(started.elapsed());
    }
    times.sort_unstable();
    let milliseconds = |time: Duration| 1e3 * time.as_secs_f64();
    let work = counter.0;
    println!(
        "{name:<12} {:>8} {:>8} {:>8} {:>6} {:>10} {:>8} {:>9.2} {:>9.2} {:>9.2}",
        session.deck().circuit.topology.unknowns.len() - 1,
        work.accepted_steps,
        work.rejected_steps,
        work.failed_steps,
        work.start_iterations + work.iterations,
        work.factorizations,
        milliseconds(times[0]),
        milliseconds(times[times.len() / 2]),
        milliseconds(times[times.len() - 1]),
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1).peekable();
    let runs = arguments.next_if(|word| word.parse::<usize>().is_ok());
    let runs = runs.and_then(|word| word.parse().ok()).unwrap_or(RUNS).max(1);
    println!(
        "{:<12} {:>8} {:>8} {:>8} {:>6} {:>10} {:>8} {:>9} {:>9} {:>9}",
        "circuit",
        "unknowns",
        "accepted",
        "rejected",
        "failed",
        "iterations",
        "factored",
        "best ms",
        "median",
        "worst"
    );
    if arguments.peek().is_none() {
        let circuits = [
            ("inverters", inverters(200)),
            ("mesh", mesh(50)),
            ("bipolar", bipolar(40)),
            ("ring", ring()),
        ];
        for (name, text) in circuits {
            time(name, PathBuf::from(name), text, runs)?;
        }
    }
    for deck in arguments {
        let path = Path::new(&deck);
        let name = path.file_stem().map_or_else(|| deck.clone(), |s| s.to_string_lossy().into());
        time(&name, path.to_owned(), std::fs::read_to_string(path)?, runs)?;
    }
    Ok(())
}
