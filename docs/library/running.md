# Running and reading results

A loaded netlist runs in one of two ways. `run_all` runs everything it asks for and keeps the results. `run` runs one analysis and
hands you every row as soon as it is computed.

## What run_all returns

```text
PointOutcome              one for each point of a .step sweep, or a single one
├─ variation              what differs from the netlist
├─ error                  why the point could not run at all
└─ analyses               one AnalysisOutcome for each .op, .tran, .ac ...
   ├─ tables              the numbers: columns with a name and a unit
   ├─ measurements        the results of .meas
   ├─ fourier             the results of .four
   ├─ warnings            what to know about the results
   └─ error               why the analysis stopped early
```

An error of one analysis is part of its outcome and does not stop the others. `run_all` itself fails only when the request makes no
sense, as with a netlist that asks for no analysis.

## Waveforms

A `Table` holds one vector for each column. The first column of most analyses is the **scale**, on which the others
depend: time for `.tran`, frequency for `.ac`. `Signal` finds a column by the name that you would write in a netlist:

```rust
use ohmic_base::CancelToken;
use ohmic_results::{Signal, interpolate};
use ohmic_session::{BatchSettings, Session};

const NETLIST: &str = "A capacitor charges
V1 in  0   10
R1 in  out 1k
C1 out 0   1u ic=0
.tran 10u 5m uic
.meas tran half when v(out)=5
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("charge.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let analysis = &points[0].analyses[0];
    let table = &analysis.tables[0];

    // Every column has a name and a quantity with a unit.
    let names: Vec<&str> = table.info.variables.iter().map(|column| &*column.name).collect();
    assert_eq!(names, ["time", "v(in)", "i(v1)", "v(out)"]);
    assert_eq!(table.info.variables[3].quantity.unit(), "V");

    // The simulator chooses its time steps, so read between them for a value at a given time.
    let time = table.scale().ok_or("an operating point has no scale")?;
    let output = Signal::resolve(&table.info, "v(out)")?.values(table);
    let after_one = interpolate(&time, &output, 1e-3).ok_or("outside of the waveform")?;
    assert!((after_one - 6.321).abs() < 0.001);

    // The same names as in `.print`, so differences work too.
    let drop = Signal::resolve(&table.info, "v(in,out)")?.values(table);
    assert!(drop[drop.len() - 1] < 0.1);

    // A measurement is a number, or a sentence that says why there is none.
    let half = &analysis.measurements[0];
    assert!((half.value.clone()? - 693e-6).abs() < 1e-6);
    Ok(())
}
```

The time steps are not even: they are short where the voltages change fast. Before you give a waveform to a function that expects
even steps, such as an FFT, read it at even times with `interpolate`.

## Complex results

Results of `.ac` are complex numbers. In the columns the real and imaginary parts alternate, also in that of the frequency, whose
imaginary part is zero. `Signal` takes this apart: `vdb(out)` are decibels, `vm(out)` is the magnitude, `vp(out)` the phase in radians, and
`vr(out)` and `vi(out)` are the parts themselves.

```rust
use ohmic_base::CancelToken;
use ohmic_results::Signal;
use ohmic_session::{BatchSettings, Session};

const NETLIST: &str = "A filter with a cutoff near 159 Hz
V1 in  0   ac 1
R1 in  out 1k
C1 out 0   1u
.ac dec 100 1 100k
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("filter.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let table = &points[0].analyses[0].tables[0];
    assert!(table.info.complex);

    let frequency = table.scale().ok_or("no scale")?;
    let decibels = Signal::resolve(&table.info, "vdb(out)")?.values(table);
    let phase = Signal::resolve(&table.info, "vp(out)")?.values(table);

    // The first point that is 3 dB below the input.
    let cutoff = decibels.iter().position(|level| *level < -3.0103).ok_or("no cutoff")?;
    assert!((155.0..165.0).contains(&frequency[cutoff]));
    assert!((phase[cutoff].to_degrees() + 45.0).abs() < 1.0);
    Ok(())
}
```

Some analyses give several tables, or one without a scale. `table.info.analysis` tells them apart:

| Statement | Tables |
| --- | --- |
| `.op`, `.tf`, `.pz`, `.sens` at DC | One row without a scale |
| `.noise` | `noise` over frequency, and one with the totals |
| `.disto`, `.pss`, `.hb`, `.pnoise`, `.loadpull` | Several, whose names are in `ohmic_results::DISTORTION`, `SHOOTING`, `BALANCE`, `PERIODIC_NOISE` and `LOAD_PULL` |

## Warnings and errors

There are three kinds of bad news:

| Type | About | Example |
| --- | --- | --- |
| `Diagnostic` | The text of the netlist | An unknown parameter |
| `SimWarning` | A result that you get all the same | A part of the circuit without a path to ground |
| `SimError` | A result that you do not get | No convergence |

All of them can be printed. `SimError` and `SimWarning` are enums, so that a program can tell the cases apart. They may get new
cases, so a `match` needs a last arm `_`.

```rust
use ohmic_base::{CancelToken, SimError, SimWarning};
use ohmic_session::{AnalysisOutcome, BatchSettings, Session};

fn operating_point(netlist: &str) -> Result<AnalysisOutcome, Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("circuit.cir".into(), netlist.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel))?;
    points.remove(0).analyses.pop().ok_or_else(|| "nothing ran".into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Two sources disagree about the voltage of one node.
    let outcome = operating_point("Conflict\nV1 a 0 1\nV2 a 0 2\nR1 a 0 1k\n.op\n.end\n")?;
    match outcome.error {
        Some(SimError::Singular { unknown }) => assert_eq!(unknown, "v2"),
        other => return Err(format!("expected no solution, but got {other:?}").into()),
    }

    // The secondary side of a transformer floats.
    let outcome = operating_point(
        "Transformer\nV1 a 0 1\nR1 a b 1\nL1 b 0 1m\nL2 c d 1m\nK1 L1 L2 0.9\nR2 c d 50\n.op\n.end\n",
    )?;
    assert!(outcome.error.is_none());
    assert!(matches!(&outcome.warnings[..], [SimWarning::Floating { nodes, .. }] if nodes == &["c"]));
    Ok(())
}
```

A table of an analysis that failed keeps the rows computed so far, and `table.complete` is false.

### No periodic steady state

`SimError::Periodic` is the failure of `.pss`, `.hb`, `.pnoise` or `.loadpull`. Its `failure` is a `PeriodicFailure`, an enum with a case for each
reason, and with the data of the case. A program that calls the solvers of `ohmic-rf` itself, such as `ohmic_rf::balance::solve`, gets the same type. The
text of a `PeriodicFailure` names no statement of a netlist. If a netlist asked for the analysis, `advice` has the message for its author, and
printing the error shows that one.

```rust
use ohmic_base::{CancelToken, PeriodicFailure, SimError};
use ohmic_session::{BatchSettings, Session};

const NETLIST: &str = "An amplifier without a signal
V1 in  0   1
R1 in  out 1k
C1 out 0   1u
.hb 1k 5
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("quiet.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel))?;
    let error = points.remove(0).analyses.remove(0).error.ok_or("a result")?;

    // For the author of the netlist.
    assert!(error.to_string().contains("name a node where it shows with `osc=` of `.hb`"));
    match error {
        SimError::Periodic { failure: PeriodicFailure::NoSource, .. } => {}
        SimError::Periodic { failure: PeriodicFailure::Rounding { unknown, .. }, .. } => {
            println!("a resistance to ground may help at {unknown:?}");
        }
        other => return Err(other.into()),
    }
    Ok(())
}
```

## Rows while they are computed

`Session::run` performs one analysis and sends its rows to a **sink**. An **observer** gets progress and warnings. Use it for long
simulations, to draw waveforms as they grow, or to write files that do not fit into memory.

This sink keeps nothing but the largest voltage:

```rust
use ohmic_base::{CancelToken, SimResult, SimWarning};
use ohmic_results::{Observer, Progress, ResultSink, Run, Signal, TableInfo};
use ohmic_session::Session;

const NETLIST: &str = "A resonant circuit
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  a   10
L1 a   out 1m
C1 out 0   1u
.tran 1u 2m
.end
";

#[derive(Default)]
struct Peak {
    signal: Option<Signal>,
    highest: f64,
}

impl ResultSink for Peak {
    /// Called once, with the names of the columns.
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.signal = Signal::resolve(info, "v(out)").ok();
        Ok(())
    }

    /// Called for every row. An error from here ends the analysis.
    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        if let Some(signal) = &self.signal {
            self.highest = self.highest.max(signal.at(row)[0]);
        }
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Watcher {
    done: f64,
}

impl Observer for Watcher {
    fn progress(&mut self, progress: &Progress) {
        if let Progress::Fraction(share) = progress {
            self.done = *share;
        }
    }

    fn warning(&mut self, warning: &SimWarning) {
        eprintln!("warning: {warning}");
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("ringing.cir".into(), NETLIST.to_owned(), &[]);
    let mut session = session.ok_or("the netlist has errors")?;
    let (mut peak, mut watcher) = (Peak::default(), Watcher::default());
    let cancel = CancelToken::default();

    for analysis in session.analyses().to_vec() {
        let mut run = Run { sink: &mut peak, observer: &mut watcher, cancel: &cancel };
        session.run(&analysis, &mut run)?;
    }

    // The output swings far beyond the 1 V of the source.
    assert!((peak.highest - 1.605).abs() < 0.002);
    assert!((watcher.done - 1.0).abs() < 1e-9);
    Ok(())
}
```

`run` does not look at `.meas`, `.four` and `.step`. `session.measure(&tables)` and `session.fourier(&table)` evaluate the first two for
tables that a `MemorySink` kept, and `session.step_points()` has the points of the last. `ohmic-results` has more sinks, for
[files](files.md) and for several places at once.

## Stop a simulation

Copies of a `CancelToken` belong together. Calling `cancel` on one of them, from any thread, ends the simulation soon after, with the error
`SimError::Cancelled`. The rows computed so far are kept:

```rust
use std::thread;
use std::time::Duration;

use ohmic_base::{CancelToken, SimError};
use ohmic_session::{BatchSettings, Session};

/// Ten seconds with a step of a nanosecond: this would take very long.
const NETLIST: &str = "Endless
V1 a 0 sin(0 1 1meg)
R1 a 0 1k
.tran 1n 10
.end
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (session, _) = Session::parse("endless.cir".into(), NETLIST.to_owned(), &[]);
    let session = session.ok_or("the netlist has errors")?;

    let cancel = CancelToken::default();
    let button = cancel.clone();
    thread::spawn(move || {
        // In a real program: when the user presses a button.
        thread::sleep(Duration::from_millis(200));
        button.cancel();
    });

    let points = session.run_all(&BatchSettings::new(&cancel))?;
    let analysis = &points[0].analyses[0];
    assert!(matches!(analysis.error, Some(SimError::Cancelled)));
    assert!(analysis.tables[0].rows() > 0);
    assert!(!analysis.tables[0].complete);
    Ok(())
}
```

A simulation looks at the token between steps of its work. One large matrix, or `.pz` and `.sens` of a large circuit, is finished
first. A token stays cancelled, so take a new one for the next simulation.
