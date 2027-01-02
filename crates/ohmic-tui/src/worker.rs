//! Runs simulations on another thread and reports them as events.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ohmic_base::{CancelToken, Severity, SimError, SimResult, SimWarning};
use ohmic_device::AnalysisSpec;
use ohmic_results::raw::INTEGRATED_NOISE;
use ohmic_results::{
    MemorySink, Observer, Progress, ResultSink, Run, Table, TableInfo, engineering_with_unit,
};
use ohmic_session::{LoadContext, Session};

use crate::event::{Event, FileChange, Measured};
use crate::script;

/// How often a running analysis reports, which bounds the redraws it causes.
const REPORT_EVERY: Duration = Duration::from_millis(33);

/// How often the files are checked for changes.
const WATCH_EVERY: Duration = Duration::from_millis(500);

/// Wakes the interface from any thread.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// Sends events of one run to the interface.
pub(crate) struct Reporter {
    run: u64,
    sender: Sender<(u64, Event)>,
    wake: Wake,
    /// Warnings about results that were shown in this run.
    warned: Mutex<HashSet<String>>,
}

impl Reporter {
    /// Notes a warning about results. Returns whether it is new in this run.
    pub(crate) fn is_new(&self, warning: &str) -> bool {
        // The set stays valid even if another thread panicked.
        let mut warned = self.warned.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        warned.insert(warning.to_owned())
    }

    /// Sends an event. It fails as cancelled when nobody listens any more.
    pub(crate) fn send(&self, event: Event) -> SimResult<()> {
        self.sender.send((self.run, event)).map_err(|_| SimError::Cancelled)?;
        (self.wake)();
        Ok(())
    }
}

/// Something that can be simulated. The interface tests use their own.
pub(crate) trait Simulator: Send + Sync {
    /// Reads the netlist, runs every analysis and reports everything but the
    /// final [`Event::Finished`]. It fails only when it was cancelled.
    fn simulate(&self, reporter: &Reporter, cancel: &CancelToken) -> SimResult<()>;
}

/// Starts and stops runs, one at a time, and collects their events.
pub(crate) struct Runner {
    wake: Wake,
    sender: Sender<(u64, Event)>,
    receiver: Receiver<(u64, Event)>,
    run: u64,
    cancel: CancelToken,
}

impl Runner {
    /// A runner that calls `wake` whenever there are new events.
    pub(crate) fn new(wake: Wake) -> Self {
        let (sender, receiver) = channel();
        Self { wake, sender, receiver, run: 0, cancel: CancelToken::default() }
    }

    fn reporter(&self, run: u64) -> Reporter {
        let (sender, wake) = (self.sender.clone(), Arc::clone(&self.wake));
        Reporter { run, sender, wake, warned: Mutex::default() }
    }

    /// Starts a run in place of the current one, whose later events are
    /// dropped. It does not wait for the old thread to notice.
    pub(crate) fn start(&mut self, simulator: Arc<dyn Simulator>) -> std::io::Result<()> {
        self.cancel.cancel();
        self.cancel = CancelToken::default();
        self.run += 1;
        let cancel = self.cancel.clone();
        let mut finish =
            Finish { reporter: self.reporter(self.run), started: Instant::now(), cancelled: false };
        std::thread::Builder::new().name("ohmic-simulation".to_owned()).spawn(move || {
            let outcome = simulator.simulate(&finish.reporter, &cancel);
            finish.record(&outcome);
        })?;
        Ok(())
    }

    /// Asks the current run to stop. It reports when it has.
    pub(crate) fn stop(&self) {
        self.cancel.cancel();
    }

    /// The next event of the current run, without waiting.
    pub(crate) fn next_event(&self) -> Option<Event> {
        loop {
            let (run, event) = self.receiver.try_recv().ok()?;
            // Run 0 marks news that does not belong to a run.
            if run == self.run || run == 0 {
                return Some(event);
            }
        }
    }

    /// Reports when one of `files` changes, until `stop` or the end of the
    /// runner. The first one is the netlist, whose new text is sent along.
    /// Checking happens on its own thread, because a file on a network drive
    /// can take long to answer.
    pub(crate) fn watch(&self, files: Vec<PathBuf>, stop: CancelToken) -> std::io::Result<()> {
        let reporter = self.reporter(0);
        std::thread::Builder::new().name("ohmic-watch".to_owned()).spawn(move || {
            let mut watched = Watched::new(stamps(&files));
            while stop.check().is_ok() {
                std::thread::sleep(WATCH_EVERY);
                let text = || files.first().and_then(read);
                let Some(change) = watched.poll(|| stamps(&files), text) else { continue };
                if stop.check().is_err() || reporter.send(Event::FileChanged(change)).is_err() {
                    return;
                }
            }
        })?;
        Ok(())
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// When a file was last changed, and its size. One that cannot be read counts
/// as a state of its own.
type Stamp = Option<(SystemTime, u64)>;

/// What is known about files that may change, the netlist first.
struct Watched {
    reported: Vec<Stamp>,
    last: Vec<Stamp>,
}

/// Which files are not as they were at the last report.
#[derive(Debug, PartialEq, Eq)]
struct Changed {
    netlist: bool,
    includes: bool,
}

impl Watched {
    fn new(now: Vec<Stamp>) -> Self {
        Self { reported: now.clone(), last: now }
    }

    /// Looks at the files and reads the netlist if it changed. A file that is
    /// written again in the meantime waits for a later look, as what was read
    /// may be empty or half of it.
    fn poll(
        &mut self,
        stamps: impl Fn() -> Vec<Stamp>,
        text: impl FnOnce() -> Option<Option<String>>,
    ) -> Option<FileChange> {
        let before = self.reported.clone();
        let changed = self.look(stamps())?;
        let netlist = if changed.netlist { text() } else { None };
        let now = stamps();
        if now != self.last {
            self.reported = before;
            self.last = now;
            return None;
        }
        Some(FileChange { netlist, includes: changed.includes })
    }

    /// Tells of a change once two looks in a row find the same. Many programs
    /// empty a file before they write it, and half a netlist is none.
    fn look(&mut self, now: Vec<Stamp>) -> Option<Changed> {
        let is_settled = now == self.last;
        self.last = now;
        if !is_settled || self.last == self.reported {
            return None;
        }
        let changed = Changed {
            netlist: self.last.first() != self.reported.first(),
            includes: self.last.iter().skip(1).ne(self.reported.iter().skip(1)),
        };
        self.reported.clone_from(&self.last);
        Some(changed)
    }
}

fn stamps(files: &[PathBuf]) -> Vec<Stamp> {
    files
        .iter()
        .map(|file| {
            let data = std::fs::metadata(file).ok()?;
            Some((data.modified().ok()?, data.len()))
        })
        .collect()
}

/// The text of a netlist that changed, `None` inside when it is gone, and
/// nothing at all when it cannot be read, such as in the middle of a write.
fn read(file: &PathBuf) -> Option<Option<String>> {
    match std::fs::read_to_string(file) {
        Ok(text) => Some(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

/// Reports the end of a run even when the simulation panics, so that the
/// interface never waits for a thread that is gone.
struct Finish {
    reporter: Reporter,
    started: Instant,
    cancelled: bool,
}

impl Finish {
    /// Notes how the run ended. The only failure it can end in is cancelling.
    const fn record(&mut self, outcome: &SimResult<()>) {
        self.cancelled = outcome.is_err();
    }
}

impl Drop for Finish {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let text = "the simulator stopped because of an internal error".to_owned();
            // Nobody listens once the interface has closed, which is fine.
            let _ = self.reporter.send(Event::Trouble(text));
        }
        let elapsed = self.started.elapsed();
        let _ = self.reporter.send(Event::Finished { elapsed, cancelled: self.cancelled });
    }
}

/// Collects rows and sends them in batches.
pub(crate) struct BatchSink<'a> {
    label: String,
    reporter: &'a Reporter,
    rows: Vec<f64>,
    sent: Instant,
    /// A copy for measurements, which need the whole table on this thread.
    copy: Option<MemorySink>,
}

impl<'a> BatchSink<'a> {
    /// A sink that labels its table. It keeps a copy only if asked to.
    pub(crate) fn new(label: String, reporter: &'a Reporter, keep: bool) -> Self {
        let copy = keep.then(MemorySink::default);
        Self { label, reporter, rows: Vec::new(), sent: Instant::now(), copy }
    }

    fn flush(&mut self) -> SimResult<()> {
        self.sent = Instant::now();
        if self.rows.is_empty() {
            return Ok(());
        }
        self.reporter.send(Event::Rows(std::mem::take(&mut self.rows)))
    }
}

impl ResultSink for BatchSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        if let Some(copy) = &mut self.copy {
            copy.begin(info)?;
        }
        // Labels tell tables apart, of which some analyses make several.
        let extra = match info.analysis {
            INTEGRATED_NOISE => " totals",
            "pssfreq" | "envharm" => " harmonics",
            "pssinfo" => " quality",
            "hbtime" => " waveforms",
            "hberror" => " errors",
            "stbinfo" => " margins",
            "pnoiseinfo" | "pacinfo" | "pxfinfo" | "envinfo" => " summary",
            "loadpullinfo" => " optimum",
            "envfft" => " spectrum",
            "pacharm" | "pxfharm" => " products",
            _ => "",
        };
        let label = format!("{}{extra}", self.label);
        self.reporter.send(Event::Begin { label, info: info.clone() })
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        if let Some(copy) = &mut self.copy {
            copy.row(row)?;
        }
        self.rows.extend_from_slice(row);
        if self.sent.elapsed() >= REPORT_EVERY { self.flush() } else { Ok(()) }
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        if let Some(copy) = &mut self.copy {
            copy.opening(at, column, is_open)?;
        }
        self.reporter.send(Event::Opening { at, column, is_open })
    }

    fn end(&mut self) -> SimResult<()> {
        if let Some(copy) = &mut self.copy {
            copy.end()?;
        }
        self.flush()?;
        self.reporter.send(Event::End)
    }
}

/// Passes progress on, but not more often than the screen can use, and
/// warnings.
struct ProgressReport<'a> {
    reporter: &'a Reporter,
    label: &'a str,
    sent: Option<Instant>,
}

impl Observer for ProgressReport<'_> {
    fn progress(&mut self, progress: &Progress) {
        let event = match progress {
            Progress::Fraction(share) => {
                if self.sent.is_some_and(|sent| sent.elapsed() < REPORT_EVERY) {
                    return;
                }
                self.sent = Some(Instant::now());
                Event::Progress(*share)
            }
            Progress::Fallback(name) => Event::Fallback(name),
            Progress::Text(text) => {
                Event::Warning(format!("{}: a model writes: {text}", self.label))
            }
            // Kinds of news added later do not concern the progress bar.
            _ => return,
        };
        // A closed interface also cancels the run, which ends it.
        let _ = self.reporter.send(event);
    }

    fn warning(&mut self, warning: &SimWarning) {
        let text = warning.to_string();
        if self.reporter.is_new(&text) {
            let _ = self.reporter.send(Event::Warning(format!("{}: {text}", self.label)));
        }
    }
}

/// Simulates a text as the netlist of a file, which need not exist.
pub(crate) struct Netlist {
    /// Where the file is or would be. Included files are found from there.
    pub(crate) path: PathBuf,
    /// The text.
    pub(crate) text: String,
    /// How to read it.
    pub(crate) context: LoadContext,
}

impl Simulator for Netlist {
    fn simulate(&self, reporter: &Reporter, cancel: &CancelToken) -> SimResult<()> {
        let context = LoadContext { shows_statistics: false, ..self.context.clone() };
        let (session, mut loaded) =
            Session::parse_in(self.path.clone(), self.text.clone(), &[], context);
        let script = script::take(&mut loaded);
        // A script can do without a circuit, but not with a wrong one.
        let ready = session.is_some() || script.is_some() && ohmic_control::is_empty(&loaded);
        let silent = !ready && loaded.diagnostics.is_empty();
        let deck = session.as_ref().map(Session::deck);
        let (saves, buses) =
            deck.map(|deck| (deck.saves.clone(), deck.buses.clone())).unwrap_or_default();
        let mut diagnostics =
            if session.is_none() && ready { Vec::new() } else { loaded.diagnostics.clone() };
        diagnostics.extend(session.iter().flat_map(Session::check_measures));
        reporter.send(Event::Loaded {
            sources: loaded.sources.clone(),
            diagnostics,
            saves,
            buses,
            ready,
        })?;
        for note in &loaded.notes {
            // They stand above what the script prints.
            reporter.send(match script {
                Some(_) => Event::Output(vec![format!("({note})")]),
                None => Event::Note(note.clone()),
            })?;
        }
        if !ready {
            if silent {
                let text = "the netlist could not be loaded, and no reason was given";
                reporter.send(Event::Trouble(text.to_owned()))?;
            }
            return Ok(());
        }
        let session = match script {
            Some(script) => script::run(&script, &self.path, &loaded, reporter, cancel)?,
            None => session,
        };
        session.map_or(Ok(()), |session| run_points(&session, reporter, cancel))
    }
}

/// Runs the analyses of a netlist at every point of its `.step`.
fn run_points(session: &Session, reporter: &Reporter, cancel: &CancelToken) -> SimResult<()> {
    if session.selected(&[]).is_err() {
        let text = "the netlist asks for no analysis; add a line such as .op or .tran";
        return reporter.send(Event::Trouble(text.to_owned()));
    }
    let points = match session.step_points() {
        Ok(points) => points,
        Err(error) => return reporter.send(Event::Trouble(error.to_string())),
    };
    for point in points {
        cancel.check()?;
        let suffix = if point.is_nominal() { String::new() } else { format!(" {point}") };
        let (session, loaded) = session.at(&point);
        let error = match session {
            Ok(session) => {
                run_analyses(session, &suffix, reporter, cancel)?;
                continue;
            }
            Err(error) => error,
        };
        let found = loaded.into_iter().flat_map(|loaded| loaded.diagnostics);
        let mut reasons: Vec<String> = found
            .filter(|found| found.severity == Severity::Error)
            .map(|found| found.message)
            .collect();
        if reasons.is_empty() {
            reasons.push(error.to_string());
        }
        for reason in reasons {
            reporter.send(Event::Trouble(format!("with{suffix}: {reason}")))?;
        }
    }
    Ok(())
}

/// Runs every analysis. One that fails is reported and does not stop the
/// others; only cancelling does.
fn run_analyses(
    mut session: Session,
    suffix: &str,
    reporter: &Reporter,
    cancel: &CancelToken,
) -> SimResult<()> {
    let analyses = session.selected(&[])?;
    let deck = session.deck();
    let measured = !(deck.measures.is_empty() && deck.fourier.is_empty());
    for (index, analysis) in analyses.iter().enumerate() {
        cancel.check()?;
        let label = format!("{}{suffix}", analysis_name(&analyses, index));
        let mut sink = BatchSink::new(label.clone(), reporter, measured);
        let mut observer = ProgressReport { reporter, label: &label, sent: None };
        let mut run = Run { sink: &mut sink, observer: &mut observer, cancel };
        let outcome = session.run(analysis, &mut run);
        // Rows computed before a failure are worth seeing.
        sink.flush()?;
        match outcome {
            Ok(()) => {}
            Err(SimError::Cancelled) => return Err(SimError::Cancelled),
            Err(error) => {
                reporter.send(Event::Trouble(format!("{label}: {error}")))?;
                continue;
            }
        }
        let tables = sink.copy.map(MemorySink::into_tables).unwrap_or_default();
        let results = evaluate(&session, &tables);
        if !results.is_empty() {
            reporter.send(Event::Measured { label, results })?;
        }
    }
    Ok(())
}

/// The values of `.meas` statements, then the harmonics of `.four`.
fn evaluate(session: &Session, tables: &[Table]) -> Vec<Measured> {
    let measurements = session.measure(tables).0;
    let mut results: Vec<Measured> =
        measurements.into_iter().map(|found| (found.name, found.value)).collect();
    for four in tables.iter().flat_map(|table| session.fourier(table)) {
        let signal = &four.signal;
        let found = match four.result {
            Ok(found) => found,
            Err(reason) => {
                results.push((format!(".four {signal}"), Err(reason)));
                continue;
            }
        };
        let distortion = found.total_harmonic_distortion();
        let distortion = distortion.ok_or_else(|| "there is no fundamental".to_owned());
        results.push((format!("{signal} distortion in %"), distortion));
        results.push((format!("{signal} mean"), Ok(found.dc)));
        results.extend(found.harmonics.iter().map(|harmonic| {
            let frequency = engineering_with_unit(harmonic.frequency, 4, "Hz");
            (format!("{signal} at {frequency}"), Ok(harmonic.magnitude))
        }));
    }
    results
}

/// The name of an analysis, numbered when there are several of its kind.
fn analysis_name(analyses: &[AnalysisSpec], index: usize) -> String {
    let name = analyses[index].name();
    match analyses[..index].iter().filter(|other| other.name() == name).count() {
        0 => name.to_owned(),
        before => format!("{name} {}", before + 1),
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
