//! Load a netlist, run its analyses and sweep it: the public library API.
//!
//! This is the crate to start with. It reads a SPICE netlist, simulates it and
//! returns the results as numbers:
//!
//! ```
//! use ohmic_base::CancelToken;
//! use ohmic_session::{BatchSettings, Session};
//!
//! let netlist = "Divider\nV1 in 0 9\nR1 in out 2k\nR2 out 0 1k\n\
//!                .op\n.meas op level find v(out)\n.end\n";
//! let (session, loaded) = Session::parse("divider.cir".into(), netlist.to_owned(), &[]);
//! let Some(session) = session else {
//!     return Err(format!("{:?}", loaded.diagnostics).into());
//! };
//! let cancel = CancelToken::default();
//! for point in session.run_all(&BatchSettings::new(&cancel))? {
//!     let level = &point.analyses[0].measurements[0];
//!     assert!((level.value.clone()? - 3.0).abs() < 1e-6);
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! | To | Use |
//! | --- | --- |
//! | Load a file or a text | [`Session::open`], [`Session::parse`] |
//! | Give it files from memory, limits or a dialect | [`LoadContext`] with [`Session::parse_in`] |
//! | Run everything and keep the results | [`Session::run_all`] |
//! | Get every row as soon as it is computed | [`Session::run`] |
//! | Change a value | [`Session::at`], [`Session::alter`] |
//! | Pause a transient analysis and go on | [`Session::begin_transient`], [`Session::resume_transient`] |
//! | Set the value of a source meanwhile | [`Session::drive`], [`Session::set_resistance`] |
//! | Change values or analyses for good | [`Session::reload`] |
//! | Run many variants on several cores | [`Session::run_points`] with [`grid`] or [`monte_carlo`] |
//! | Check limits over conditions and random samples | [`verify`] |
//! | Find values that keep the limits | [`optimize`] |
//! | Ask which part matters most, or what a fault does | [`rank`], [`faults`] |
//! | Keep only what `.save` and `.print` name | [`select`] |
//! | Write a table to a file | [`replay`] with a writer of `ohmic_results` |
//!
//! Tables, signals and writers are in the crate `ohmic_results`; errors, messages
//! and [`CancelToken`] are in `ohmic_base`.
//!
//! The [guide to the library](https://cyberdynecorp.github.io/ohmic/docs/library/) explains all this with
//! complete programs, and shows how to write a device model.

/// The programs in `docs/library` are tested like those of this crate.
#[cfg(doctest)]
mod documentation {
    #[doc = include_str!("../../../docs/library/README.md")]
    mod readme {}
    #[doc = include_str!("../../../docs/library/devices.md")]
    mod devices {}
    #[doc = include_str!("../../../docs/library/files.md")]
    mod files {}
    #[doc = include_str!("../../../docs/library/loading.md")]
    mod loading {}
    #[doc = include_str!("../../../docs/library/running.md")]
    mod running {}
    #[doc = include_str!("../../../docs/library/sweeps.md")]
    mod sweeps {}
}

mod autostop;
mod batch;
mod derived;
mod device;
mod driven;
pub mod faults;
mod fourier;
mod hidden;
mod keep;
mod measures;
mod messages;
pub mod optimize;
mod pattern;
mod points;
pub mod rank;
mod select;
mod texts;
mod variation;
pub mod verify;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use autostop::Watcher;
use derived::{DerivedSink, SmallSignalSink};
use driven::Drives;
use hidden::{HidingSink, is_hidden};
pub use ohmic_base::Dialect;
pub use ohmic_base::Random;
use ohmic_base::{
    CancelToken, Diagnostic, Severity, SimError, SimResult, SimWarning, SourceId, Span,
};
use ohmic_circuit::code::CIRCUIT_LIMIT;
use ohmic_circuit::{Deck, Parsed, StepTarget};
use ohmic_device::{AnalysisSpec, DcSweep};
use ohmic_results::{
    Bus, FilePart, Notes, Observer, Progress, ResultSink, Run, Signal, TableInfo, TeeSink,
};

use device::Solved;
use keep::{KeepSink, Names};

pub use batch::{
    AnalysisOutcome, BatchObserver, BatchSettings, PointOutcome, STACK_BYTES, in_parallel,
    set_threads, with_threads,
};
pub use derived::RowReader;
pub use fourier::FourierOutcome;
pub use messages::{Messages, read_netlist};
pub use ohmic_circuit::context::{
    self, LoadContext, LoadLimits, ModelCache, ModelLimits, ModuleLimits, NetlistFiles,
    with_variables,
};
pub use ohmic_circuit::outline::{self, outline};
pub use ohmic_circuit::schematic;
pub use ohmic_circuit::{
    Centred, Change, Changes, DrawPlace, Drawn, Loaded, Moved, NoSource, Part, PartChange, Pin,
    Sample, Save, SourceFile, TEMPERATURE, command_words, compiled_models, decode, device_name,
    source_of,
};
pub use ohmic_engine::{AfterStep, PausedTransient, Pauses};
pub use ohmic_engine::{DenseAnswers, DenseSolver, MAX_BATCH_EQUATIONS};
pub use ohmic_measure::{Fourier, Harmonic, Measurement};
pub use select::{SelectSink, Selection, replay, select, select_from};
pub use texts::Texts;
pub use variation::{
    DeviceSetting, MAX_POINTS, Spread, Tolerance, Variation, grid, linear_values, monte_carlo,
    product,
};

/// An analysis and its place in the netlist, if the netlist asks for it.
pub type PlacedAnalysis = (Option<usize>, AnalysisSpec);

/// What the netlist has that a tolerance or a fault can change.
#[derive(Clone, Debug)]
pub struct Inventory {
    /// The elements in the order in which they are compiled, those within subcircuits included.
    pub parts: Vec<Part>,
    /// The random functions.
    pub drawn: Vec<Drawn>,
    /// The values of the top-level parameters, and the temperature as `temper`.
    pub parameters: HashMap<String, f64>,
}

/// A loaded netlist, ready to run.
///
/// It holds the compiled circuit and the text it came from, since a change of a
/// parameter compiles that again. A clone is independent: it can be altered, and
/// run on another thread.
#[derive(Clone)]
pub struct Session {
    /// Shared by all copies until one of them changes it: a large circuit has many bytes.
    deck: Arc<Deck>,
    /// Path and text, kept because a parameter change compiles them again.
    source: Arc<(PathBuf, Arc<str>)>,
    /// What the text says, once it is compiled for the second time. Many
    /// netlists are compiled only once, and it takes much memory.
    parsed: Arc<OnceLock<Parsed>>,
    /// The same with other sections of libraries.
    libraries: Arc<Libraries>,
    /// Parameters given when the netlist was loaded.
    overrides: Vec<(String, f64)>,
    /// Changes of a script, made again whenever the netlist is compiled.
    changes: Changes,
    /// What the netlist may read and use, every time it is compiled.
    context: LoadContext,
    /// What [`alter`](Self::alter) changed since then.
    altered: Vec<DeviceSetting>,
    /// What [`drive`](Self::drive) set since then.
    drives: Drives,
    /// See [`Variation::analyses`].
    only: Option<Vec<usize>>,
    versions: Arc<Versions>,
}

/// What the text of a netlist says with other [sections](Variation::sections) of its libraries.
#[derive(Default)]
struct Libraries(Mutex<Vec<(Sections, Arc<OnceLock<Parsed>>)>>);

/// See [`Variation::sections`].
type Sections = Vec<(String, String)>;

impl Libraries {
    /// The place for the text with these sections.
    fn with(&self, sections: &Sections) -> Arc<OnceLock<Parsed>> {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, parsed)) = known.iter().find(|(names, _)| names == sections) {
            return Arc::clone(parsed);
        }
        let parsed = Arc::default();
        known.push((sections.clone(), Arc::clone(&parsed)));
        parsed
    }
}

/// What `.alter` makes of a netlist.
#[derive(Default)]
struct Versions {
    /// The netlist after each block.
    altered: Vec<Arc<Deck>>,
    /// The kinds of analyses that any of them asks for, or the netlist itself.
    analyses: Vec<&'static str>,
}

impl Session {
    /// Reads and compiles the netlist at `path`.
    ///
    /// Fails only when the file itself cannot be read. Everything else is as for
    /// [`parse`](Self::parse).
    pub fn open(
        path: &Path,
        overrides: &[(String, f64)],
    ) -> std::io::Result<(Option<Self>, Loaded)> {
        Self::open_in(path, overrides, LoadContext::default())
    }

    /// Like [`open`](Self::open), for a netlist in the dialect of another
    /// program, or with limits on what it may read and use:
    ///
    /// ```no_run
    /// use ohmic_session::{Dialect, LoadContext, Session};
    ///
    /// let context = LoadContext { dialect: Some(Dialect::Pspice), ..LoadContext::default() };
    /// let (session, loaded) = Session::open_in("amplifier.cir".as_ref(), &[], context)?;
    /// # Ok::<(), std::io::Error>(())
    /// ```
    pub fn open_in(
        path: &Path,
        overrides: &[(String, f64)],
        context: LoadContext,
    ) -> std::io::Result<(Option<Self>, Loaded)> {
        let text = decode(std::fs::read(path)?);
        Ok(Self::parse_in(path.to_owned(), text, overrides, context))
    }

    /// Compiles netlist text. There is no session when it has errors; the
    /// diagnostics are in the second value either way.
    ///
    /// - `path` need not exist. Messages name it, and files that the netlist
    ///   includes are looked for in its folder.
    /// - `overrides` replace values of top-level `.param` statements, by
    ///   name in lower case. The name `temper` is the temperature of the circuit in
    ///   degrees Celsius. A name that the netlist does not have is an error.
    ///
    /// A `.control` script is not run. It gives a warning, and its lines are in
    /// [`Loaded::script`].
    ///
    /// ```
    /// use ohmic_session::Session;
    ///
    /// let netlist = "Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {r}\n.op\n.end\n".to_owned();
    /// let (session, _) = Session::parse("load.cir".into(), netlist.clone(), &[]);
    /// assert!(session.is_some());
    ///
    /// let (session, loaded) = Session::parse("load.cir".into(), netlist, &[("q".into(), 2.0)]);
    /// assert!(session.is_none());
    /// assert_eq!(loaded.diagnostics[0].message, "the netlist has no parameter `q` to override");
    /// ```
    #[must_use]
    pub fn parse(
        path: PathBuf,
        text: String,
        overrides: &[(String, f64)],
    ) -> (Option<Self>, Loaded) {
        Self::parse_changed(path, text, overrides, &Changes::default())
    }

    /// Like [`parse`](Self::parse), with the changes that a script made. They
    /// hold at every point of a sweep too.
    #[must_use]
    pub fn parse_changed(
        path: PathBuf,
        text: String,
        overrides: &[(String, f64)],
        changes: &Changes,
    ) -> (Option<Self>, Loaded) {
        Self::parse_changed_in(path, text, overrides, changes, LoadContext::default())
    }

    /// Like [`parse_changed`](Self::parse_changed), with the surroundings of
    /// [`parse_in`](Self::parse_in).
    #[must_use]
    pub fn parse_changed_in(
        path: PathBuf,
        text: String,
        overrides: &[(String, f64)],
        changes: &Changes,
        context: LoadContext,
    ) -> (Option<Self>, Loaded) {
        let source = Arc::new((path, text.into()));
        Self::compile(source, overrides.to_vec(), changes.clone(), context, None)
    }

    /// Like [`parse_changed_in`](Self::parse_changed_in), for a netlist that is compiled often with
    /// few kinds of changes. `texts` must always get the same path, text and context; then the
    /// netlist and its libraries are not read each time.
    #[must_use]
    pub fn parse_again(
        path: PathBuf,
        text: Arc<str>,
        overrides: &[(String, f64)],
        changes: &Changes,
        context: LoadContext,
        texts: &Texts,
    ) -> (Option<Self>, Loaded) {
        let parsed = texts.with(changes);
        let source = Arc::new((path, text));
        Self::compile(source, overrides.to_vec(), changes.clone(), context, parsed)
    }

    /// Like [`parse`](Self::parse), with limits on what the netlist may read
    /// and use, for text from somebody else. They hold at every point of a
    /// sweep too, where the netlist may be compiled again.
    #[must_use]
    pub fn parse_in(
        path: PathBuf,
        text: String,
        overrides: &[(String, f64)],
        context: LoadContext,
    ) -> (Option<Self>, Loaded) {
        Self::compile(
            Arc::new((path, text.into())),
            overrides.to_vec(),
            Changes::default(),
            context,
            None,
        )
    }

    fn compile(
        source: Arc<(PathBuf, Arc<str>)>,
        overrides: Vec<(String, f64)>,
        changes: Changes,
        context: LoadContext,
        parsed: Option<Arc<OnceLock<Parsed>>>,
    ) -> (Option<Self>, Loaded) {
        let (session, mut loaded) =
            Self::compile_version(source, overrides, changes, context, parsed);
        let session = session.and_then(|session| session.with_versions(&mut loaded));
        (session, loaded)
    }

    /// Compiles the netlist after the blocks of `.alter` that `changes` count. If there is a
    /// place for what the text says, it is used and filled.
    fn compile_version(
        source: Arc<(PathBuf, Arc<str>)>,
        overrides: Vec<(String, f64)>,
        changes: Changes,
        context: LoadContext,
        parsed: Option<Arc<OnceLock<Parsed>>>,
    ) -> (Option<Self>, Loaded) {
        let (path, text) = &*source;
        let load =
            || ohmic_circuit::load_in(path.clone(), text.clone(), &overrides, &changes, &context);
        let mut loaded = match &parsed {
            None => load(),
            Some(parsed) => {
                if parsed.get().is_none() {
                    let read = Parsed::read(path.clone(), text.clone(), &changes, &context);
                    // Reading that was stopped is not complete. Another thread may have been first.
                    if context.cancel.check().is_ok() {
                        let _ = parsed.set(read);
                    }
                }
                let again = parsed.get().map(|text| text.compile(&overrides, &changes, &context));
                again.unwrap_or_else(load)
            }
        };
        let session = loaded.deck.take().map(|deck| Self {
            deck: Arc::new(deck),
            source,
            parsed: parsed.unwrap_or_default(),
            libraries: Arc::default(),
            overrides,
            changes,
            context,
            altered: Vec::new(),
            drives: Drives::default(),
            only: None,
            versions: Arc::default(),
        });
        (session, loaded)
    }

    /// Compiles what every `.alter` makes of the netlist. An error in one of
    /// them is an error of the netlist, found before anything runs.
    fn with_versions(mut self, loaded: &mut Loaded) -> Option<Self> {
        let mut versions = Versions::default();
        // A script runs its own analyses on the netlist above the blocks.
        let count = if self.changes.replace_analyses { 0 } else { self.deck.alterations.len() };
        let mut is_complete = true;
        // Every version stays in memory, so the limit is for all together.
        let limit = self.context.limits.elements;
        let mut elements = self.deck.elements;
        for alteration in 1..=count {
            let changes = Changes { alteration, ..self.changes.clone() };
            let (version, found) = self.version(changes, self.overrides.clone());
            for mut diagnostic in found.diagnostics {
                let same = |known: &Diagnostic| {
                    (known.code, known.span) == (diagnostic.code, diagnostic.span)
                        && known.message == diagnostic.message
                };
                if loaded.diagnostics.iter().any(same) {
                    continue;
                }
                // The place may be far away from the block.
                if diagnostic.severity == Severity::Error && diagnostic.help.is_none() {
                    diagnostic.help = Some(format!("this comes with `.alter` number {alteration}"));
                }
                loaded.diagnostics.push(diagnostic);
            }
            if version.is_none() && self.context.cancel.check().is_err() {
                return None;
            }
            is_complete &= version.is_some();
            elements += version.as_ref().map_or(0, |version| version.deck.elements);
            if elements > limit {
                let message = format!(
                    "the netlist and its `.alter` blocks have more than {limit} elements together"
                );
                let start = Span::new(SourceId(0), 0, 0);
                loaded.diagnostics.push(Diagnostic::error(CIRCUIT_LIMIT, message, start));
                return None;
            }
            versions.altered.extend(version.map(|version| version.deck));
        }
        for spec in std::iter::once(&self.deck).chain(&versions.altered).flat_map(|d| &d.analyses) {
            if !versions.analyses.contains(&spec.name()) {
                versions.analyses.push(spec.name());
            }
        }
        self.versions = Arc::new(versions);
        is_complete.then_some(self)
    }

    /// The session with other values of parameters, and with other analyses if
    /// there are `statements` such as `.tran 1u 1m`. This one stays as it is.
    ///
    /// Unlike [`at`](Self::at), which gives one point of a sweep, this compiles the `.alter`
    /// blocks again too, so that the new session can be swept in turn. With `statements` only the
    /// netlist above the first block counts. They also take the place of those that a script added.
    /// Altered devices stay altered.
    ///
    /// `cancel` stops the compiling, now and whenever a sweep of the new session compiles.
    ///
    /// ```
    /// use ohmic_base::CancelToken;
    /// use ohmic_session::Session;
    ///
    /// let netlist = "Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {r}\n.op\n.end\n".to_owned();
    /// let (session, _) = Session::parse("load.cir".into(), netlist, &[]);
    /// let session = session.ok_or("the netlist has errors")?;
    ///
    /// let sweep = [".dc V1 0 5 1".to_owned()];
    /// let values = [("r".to_owned(), 2e3)];
    /// let (changed, _) = session.reload(&values, Some(&sweep), &CancelToken::default());
    /// let changed = changed?;
    /// assert_eq!(changed.analysis_names(), ["dc"]);
    /// assert_eq!(changed.deck().parameters["r"], 2e3);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn reload(
        &self,
        parameters: &[(String, f64)],
        statements: Option<&[String]>,
        cancel: &CancelToken,
    ) -> (SimResult<Self>, Loaded) {
        let overrides = variation::merged(&self.overrides, parameters);
        let mut changes = self.changes.clone();
        if let Some(statements) = statements {
            changes.replace_analyses = true;
            changes.statements = statements.to_vec();
        }
        let context = LoadContext { cancel: cancel.clone(), ..self.context.clone() };
        let parsed = statements.is_none().then(|| Arc::clone(&self.parsed));
        let source = Arc::clone(&self.source);
        let (session, mut loaded) =
            Self::compile_version(source, overrides, changes, context, parsed);
        let session = session.and_then(|session| session.with_versions(&mut loaded));
        let session =
            session.ok_or_else(|| SimError::Request("the changed netlist has errors".to_owned()));
        let altered = session.and_then(|mut session| {
            self.repeat_changes(&mut session)?;
            Ok(session)
        });
        (altered, loaded)
    }

    /// The netlist with these changes, which have the same statements as those of the session,
    /// compiled with these overrides.
    fn version(&self, changes: Changes, overrides: Vec<(String, f64)>) -> (Option<Self>, Loaded) {
        // Every block has other statements.
        let is_same = changes.alteration == self.changes.alteration;
        let parsed = if changes.sections == self.changes.sections {
            Arc::clone(&self.parsed)
        } else {
            self.libraries.with(&changes.sections)
        };
        let (session, loaded) = Self::compile_version(
            Arc::clone(&self.source),
            overrides,
            changes,
            self.context.clone(),
            is_same.then_some(parsed),
        );
        let session = session.map(|session| Self {
            versions: Arc::clone(&self.versions),
            // Those of another block are texts of that block.
            libraries: if is_same { Arc::clone(&self.libraries) } else { Arc::default() },
            ..session
        });
        (session, loaded)
    }

    /// The netlist above the first `.alter`, and after each of them.
    fn decks(&self) -> impl Iterator<Item = &Deck> {
        std::iter::once(&self.deck).chain(&self.versions.altered).map(|deck| &**deck)
    }

    /// The analyses the netlist asks for, in the order written. Pass one of them to
    /// [`run`](Self::run).
    #[must_use]
    pub fn analyses(&self) -> &[AnalysisSpec] {
        &self.deck.analyses
    }

    /// The compiled netlist: its circuit, parameters, and the statements that ask
    /// for results.
    #[must_use]
    pub fn deck(&self) -> &Deck {
        &self.deck
    }

    /// Runs one analysis and sends its rows to `run.sink` as they are computed.
    ///
    /// The `.step`, `.meas` and `.four` statements have no effect here: see
    /// [`step_points`](Self::step_points), [`measure`](Self::measure) and
    /// [`fourier`](Self::fourier). When the analysis fails, the sink keeps the rows
    /// that it got before.
    ///
    /// The results get a column for each output in [`Deck::derived`] that has a
    /// value in this analysis.
    ///
    /// ```
    /// use ohmic_base::CancelToken;
    /// use ohmic_results::{MemorySink, Run, Warnings};
    /// use ohmic_session::Session;
    ///
    /// let netlist = "Load\nV1 a 0 5\nR1 a 0 1k\n.dc V1 0 5 1\n.end\n".to_owned();
    /// let (session, _) = Session::parse("load.cir".into(), netlist, &[]);
    /// let mut session = session.ok_or("the netlist has errors")?;
    /// let sweep = session.analyses()[0].clone();
    ///
    /// let (mut sink, mut warnings) = (MemorySink::default(), Warnings::default());
    /// let cancel = CancelToken::default();
    /// session.run(&sweep, &mut Run { sink: &mut sink, observer: &mut warnings, cancel: &cancel })?;
    /// assert_eq!(sink.into_tables()[0].rows(), 6);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn run(&mut self, analysis: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
        self.warn_about_external(run.observer);
        if self.deck.stops_when_measured && matches!(analysis, AnalysisSpec::Tran { .. }) {
            return self.begin_transient(analysis, &mut Pauses::default(), run).map(|_| ());
        }
        self.with_outputs(analysis, run, |session, run| session.solve(analysis, run))
    }

    /// Runs a transient analysis until it ends or `pauses` says so. `None` means that it ended.
    ///
    /// With `.option autostop` it also ends when it has every measurement. After a pause that
    /// no longer holds.
    ///
    /// The [guide](https://cyberdynecorp.github.io/ohmic/docs/library/running/#step-by-step-beside-another-program)
    /// has a program that runs a circuit in slices.
    pub fn begin_transient(
        &mut self,
        analysis: &AnalysisSpec,
        pauses: &mut Pauses<'_>,
        run: &mut Run<'_>,
    ) -> SimResult<Option<PausedTransient>> {
        let Some(watcher) = Watcher::new(&self.deck) else {
            return self.start_transient(analysis, pauses, run);
        };
        let choose = &mut pauses.after_step;
        let mut after_step = || match choose.as_mut().map_or(AfterStep::GoOn, |choose| choose()) {
            AfterStep::GoOn if watcher.is_done() => AfterStep::End,
            next => next,
        };
        let mut pauses = Pauses { after_step: Some(&mut after_step), ..*pauses };
        let mut sink = watcher.sink(&mut *run.sink);
        let mut run = Run { sink: &mut sink, observer: &mut *run.observer, cancel: run.cancel };
        self.start_transient(analysis, &mut pauses, &mut run)
    }

    fn start_transient(
        &mut self,
        analysis: &AnalysisSpec,
        pauses: &mut Pauses<'_>,
        run: &mut Run<'_>,
    ) -> SimResult<Option<PausedTransient>> {
        let mut paused = None;
        self.with_outputs(analysis, run, |session, run| {
            let circuit = &session.deck.circuit;
            paused = ohmic_engine::begin_transient(circuit, analysis, pauses, run)?;
            Ok(())
        })?;
        self.drives.has_changed = false;
        self.drives.pause_at(paused.as_ref());
        Ok(paused)
    }

    /// Goes on with an analysis that paused. The rows that follow are in a new table.
    ///
    /// The flag beside the analysis says whether the circuit has changed since. What
    /// [`alter`](Self::alter), [`drive`](Self::drive) and [`set_resistance`](Self::set_resistance)
    /// have changed in this session counts anyway, so it can be false after them.
    pub fn resume_transient(
        &mut self,
        analysis: &AnalysisSpec,
        (waiting, has_changed): (PausedTransient, bool),
        pauses: &mut Pauses<'_>,
        run: &mut Run<'_>,
    ) -> SimResult<Option<PausedTransient>> {
        let waiting = (waiting, has_changed || self.drives.has_changed);
        let mut paused = None;
        self.with_outputs(analysis, run, |session, run| {
            let circuit = &session.deck.circuit;
            paused = ohmic_engine::resume_transient(circuit, waiting, pauses, run)?;
            Ok(())
        })?;
        self.drives.has_changed = false;
        self.drives.pause_at(paused.as_ref());
        Ok(paused)
    }

    /// Lets a source written with `external`, as in `V1 a 0 external`, follow these times and values
    /// from the first of them on, with straight lines between them. Two values at one time are a
    /// jump. After the last time the source keeps its value, and before the first one it does what it
    /// was told before. In the beginning that is its DC value.
    ///
    /// Call it before an analysis, or while one waits. Every time is hit exactly. The points of the
    /// past only count for what follows. An analysis that begins again needs all points again, and
    /// only one analysis of a session can wait: a second one needs a copy of the session.
    ///
    /// ```
    /// use ohmic_base::CancelToken;
    /// use ohmic_results::{MemorySink, Run, Silent};
    /// use ohmic_session::{Pauses, Session};
    ///
    /// let netlist = "Pin\nVpin a 0 external\nR1 a b 1k\nC1 b 0 1u\n.tran 10u 1\n.end\n".to_owned();
    /// let (session, _) = Session::parse("pin.cir".into(), netlist, &[]);
    /// let mut session = session.ok_or("the netlist has errors")?;
    /// let analysis = session.analyses()[0].clone();
    /// let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    /// let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    ///
    /// // From 0 to 5 V within 1 us at 2 ms.
    /// session.drive("vpin", &[(2e-3, 0.0), (2.001e-3, 5.0)])?;
    /// let mut pauses = Pauses { until: Some(3e-3), ..Pauses::default() };
    /// let paused = session.begin_transient(&analysis, &mut pauses, &mut run)?.ok_or("it ended")?;
    /// let level = session.value(&paused, "v(b)")?;
    /// assert!((level - 5.0 * (1.0 - (-1.0f64).exp())).abs() < 0.01);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn drive(&mut self, source: &str, points: &[(f64, f64)]) -> SimResult<()> {
        self.drives.add(Arc::make_mut(&mut self.deck), source, points)
    }

    /// Warns about each source written with `external` that no program has set. [`run`](Self::run)
    /// does so itself, but [`begin_transient`](Self::begin_transient) leaves time for it.
    pub fn warn_about_external(&self, observer: &mut dyn Observer) {
        self.drives.warn_about_others(&self.deck, observer);
    }

    /// Changes the resistance in series with a voltage source written with `external`, which is
    /// that of `rser=` in the netlist or 0. `f64::INFINITY` disconnects the source.
    pub fn set_resistance(&mut self, source: &str, ohms: f64) -> SimResult<()> {
        self.alter(&driven::resistance(source, ohms))
    }

    /// A result where an analysis waits, such as `v(out)`, `v(a,b)` or `i(v1)`.
    pub fn value(&self, paused: &PausedTransient, name: &str) -> SimResult<f64> {
        let signal = Signal::resolve(&self.transient_table(), name).map_err(SimError::Request)?;
        Ok(signal.at(&self.last_row(paused))[0])
    }

    /// All results where an analysis waits, as a row of [`transient_table`](Self::transient_table).
    /// To read many of them often, resolve each [`Signal`] once for that table.
    #[must_use]
    pub fn last_row(&self, paused: &PausedTransient) -> Vec<f64> {
        let unknowns = self.deck.circuit.topology.shown().iter().zip(paused.unknowns()).skip(1);
        let shown = unknowns.filter(|(info, _)| !is_hidden(&info.name)).map(|(_, value)| *value);
        std::iter::once(paused.time()).chain(shown).collect()
    }

    /// Makes the changes to devices again in a session that was compiled anew.
    fn repeat_changes(&self, session: &mut Self) -> SimResult<()> {
        self.altered.iter().try_for_each(|setting| session.alter(setting))?;
        session.drives = self.drives.clone();
        session.drives.repeat(&mut session.deck)
    }

    /// Lets `work` write the results of `analysis`, adds the outputs in
    /// [`Deck::derived`] to them and hides the nodes that measure currents.
    fn with_outputs(
        &mut self,
        analysis: &AnalysisSpec,
        run: &mut Run<'_>,
        work: impl FnOnce(&mut Self, &mut Run<'_>) -> SimResult<()>,
    ) -> SimResult<()> {
        if self.deck.circuit.topology.meters.is_empty() {
            return self.with_derived(analysis, run, work);
        }
        let mut sink = HidingSink::new(&mut *run.sink);
        let mut run = Run { sink: &mut sink, observer: &mut *run.observer, cancel: run.cancel };
        self.with_derived(analysis, &mut run, work)
    }

    fn with_derived(
        &mut self,
        analysis: &AnalysisSpec,
        run: &mut Run<'_>,
        work: impl FnOnce(&mut Self, &mut Run<'_>) -> SimResult<()>,
    ) -> SimResult<()> {
        if self.deck.derived.is_empty() {
            return work(self, run);
        }
        let sweeps: &[DcSweep] = match analysis {
            AnalysisSpec::Dc(sweeps) => sweeps,
            AnalysisSpec::Op | AnalysisSpec::Tran { .. } => &[],
            AnalysisSpec::Ac(_) | AnalysisSpec::Distortion { .. } | AnalysisSpec::Noise { .. } => {
                let Run { sink, observer, cancel } = run;
                let sink = SmallSignalSink::new(&mut **sink, self, analysis, cancel)?;
                let Some(mut sink) = sink else { return work(self, run) };
                let mut run = Run { sink: &mut sink, observer: &mut **observer, cancel };
                return work(self, &mut run);
            }
            _ => return work(self, run),
        };
        let reader = RowReader::new(self, sweeps);
        let mut sink = DerivedSink::new(&mut *run.sink, reader);
        let mut run = Run { sink: &mut sink, observer: &mut *run.observer, cancel: run.cancel };
        work(self, &mut run)
    }

    fn solve(&mut self, analysis: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
        if let AnalysisSpec::Dc(sweeps) = analysis
            && self.deck.uses_temperature
            && sweeps.iter().any(|sweep| sweep.target == "temp")
        {
            let at = |celsius| {
                let session = self.at_temperature(celsius)?;
                Ok(Arc::unwrap_or_clone(session.deck).circuit)
            };
            return ohmic_engine::run_dc_with(&self.deck.circuit, sweeps, &at, run);
        }
        if ohmic_rf::handles(analysis) {
            return ohmic_rf::run(&self.deck.circuit, analysis, run);
        }
        ohmic_engine::run(&self.deck.circuit, analysis, run)
    }

    /// The session at another temperature in degrees Celsius. Expressions with
    /// `temper` are evaluated again.
    pub fn at_temperature(&self, celsius: f64) -> SimResult<Self> {
        self.at(&Variation::of_parameters(vec![(TEMPERATURE.to_owned(), celsius)])).0
    }

    /// The buses of the circuit that a table has all bits of.
    #[must_use]
    pub fn buses_in(&self, info: &TableInfo) -> Vec<Bus> {
        Bus::known(&self.deck.buses, info)
    }

    /// Describes the table of a transient analysis before there is one, to find mistakes in the
    /// names of signals. Outputs that the netlist derives from others are not in it.
    #[must_use]
    pub fn transient_table(&self) -> TableInfo {
        let mut info = ohmic_engine::transient_table(&self.deck.circuit);
        info.variables.retain(|variable| !is_hidden(&variable.name));
        info
    }

    /// Finds `.meas` statements that are malformed or that no analysis in the
    /// netlist can satisfy, without simulating.
    #[must_use]
    pub fn check_measures(&self) -> Vec<Diagnostic> {
        let mut found: Vec<Diagnostic> = Vec::new();
        for diagnostic in self.decks().flat_map(measures::check) {
            if !found.contains(&diagnostic) {
                found.push(diagnostic);
            }
        }
        found
    }

    /// Changes a parameter of one device in the compiled circuit.
    ///
    /// The value of a resistor, capacitor or inductor is its parameter `r`, `c` or
    /// `l`, and that of a source `dc`. Names are in lower case, with the path of the
    /// subcircuit, as in `x1.r2`. A device or parameter that does not exist is an
    /// error.
    ///
    /// Netlist expressions are not evaluated again: to change a `.param`, load
    /// the netlist with an override or use [`Variation::parameters`]. The
    /// change also holds at the points of a sweep.
    pub fn alter(&mut self, setting: &DeviceSetting) -> SimResult<()> {
        if self.deck.lines.contains(&setting.instance) {
            return self.alter_line(setting);
        }
        match self.alter_device(setting) {
            // The nodes for noise are also those of a resistance that was zero, or is now.
            Err(SimError::Device { .. }) if !self.deck.circuit.options.with_noise => {
                let changes = Changes { with_noise: true, ..self.changes.clone() };
                let mut session = self.compiled_again(changes)?;
                self.repeat_changes(&mut session)?;
                session.alter_device(setting)?;
                *self = session;
                Ok(())
            }
            result => result,
        }
    }

    fn alter_device(&mut self, setting: &DeviceSetting) -> SimResult<()> {
        let DeviceSetting { instance, parameter, value } = setting;
        let value = value * self.deck.size_factor(instance, parameter);
        let circuit = &mut Arc::make_mut(&mut self.deck).circuit;
        for batch in &mut circuit.batches {
            if batch.set_parameter(instance, parameter, value)? {
                // Values derived from temperature may depend on the parameter.
                batch.set_temperature(&circuit.options)?;
                if let Some(detached) = &mut circuit.detached {
                    detached.alter(instance, parameter, value)?;
                }
                self.altered.retain(|old| (&old.instance, &old.parameter) != (instance, parameter));
                self.altered.push(setting.clone());
                self.drives.has_changed = true;
                return Ok(());
            }
        }
        Err(SimError::Request(format!("there is no parameter `{parameter}` on `{instance}`")))
    }

    /// Changes a parameter of a transmission line. What it remembers depends on
    /// it, so the netlist is compiled again, with all other changes.
    fn alter_line(&mut self, setting: &DeviceSetting) -> SimResult<()> {
        let DeviceSetting { instance, parameter, value } = setting;
        let mut session = self.clone();
        let is_same =
            |(line, name, _): &(String, String, f64)| line == instance && name == parameter;
        session.changes.lines.retain(|known| !is_same(known));
        session.changes.lines.push((instance.clone(), parameter.clone(), *value));
        session = self.compiled_again(session.changes)?;
        let is_line = |known: &DeviceSetting| session.deck.lines.contains(&known.instance);
        let (lines, others): (Vec<_>, Vec<_>) = self.altered.iter().cloned().partition(is_line);
        others.iter().try_for_each(|known| session.alter(known))?;
        let is_other =
            |known: &DeviceSetting| (&known.instance, &known.parameter) != (instance, parameter);
        session.altered.extend(lines.into_iter().filter(is_other).chain([setting.clone()]));
        session.drives = self.drives.clone();
        session.drives.repeat(&mut session.deck)?;
        session.drives.has_changed = true;
        *self = session;
        Ok(())
    }

    /// The elements of the netlist with their pins and values, those within subcircuits included, and
    /// its random functions, all with these in the middle.
    pub fn inventory(&self) -> SimResult<Inventory> {
        let centred = Some(Centred::default());
        let changes = Changes { lists_parts: true, centred, ..self.changes.clone() };
        let mut deck = Arc::unwrap_or_clone(self.compiled_again(changes)?.deck);
        Ok(Inventory {
            parts: std::mem::take(&mut deck.changeable.parts),
            drawn: std::mem::take(&mut deck.changeable.drawn),
            parameters: std::mem::take(&mut deck.parameters),
        })
    }

    /// What holds too little after a fault opened a pin: the node that lost it, or a pin that
    /// controls the rest of the element.
    fn loose(&self, cancel: &CancelToken) -> Option<String> {
        let open = self.deck.changeable.open_pin.as_ref()?;
        let circuit = &self.deck.circuit;
        let nodes = [&[open.inner], &open.nodes[..]].concat();
        let ends = [open.inner, open.outer];
        let silent = &mut ohmic_results::Silent;
        let found = ohmic_engine::shares_between(circuit, &nodes, ends, open.ohms, silent, cancel);
        let found = match found {
            Ok(found) => found,
            Err(error) => return Some(format!("whether a node floats is not known: {error}")),
        };
        // An amplifier can drive more than that through the open pin, but hardly just as much.
        let is_loose = |share: f64| (share.abs() - 1.0).abs() < 0.5;
        let (inner, outer) = found.split_first()?;
        if open.controls && is_loose(*inner) {
            return Some("the open pin floats, and the part depends on its voltage".to_owned());
        }
        let (_, node) = outer.iter().zip(&open.nodes).find(|(share, _)| is_loose(**share))?;
        let name = circuit.topology.unknowns.get(node.index()).map(|node| node.name.as_str());
        Some(format!("nothing holds the node `{}` any more", name.unwrap_or_default()))
    }

    /// The netlist with other changes, but without what [`alter`](Self::alter) has changed.
    fn compiled_again(&self, changes: Changes) -> SimResult<Self> {
        let (compiled, loaded) = self.version(changes, self.overrides.clone());
        let Some(compiled) = compiled else {
            let is_error = |found: &&Diagnostic| found.severity == ohmic_base::Severity::Error;
            let messages = loaded.diagnostics.iter().filter(is_error);
            let messages: Vec<&str> = messages.map(|found| found.message.as_str()).collect();
            return Err(SimError::Request(messages.join("; ")));
        };
        Ok(Self { only: self.only.clone(), ..compiled })
    }

    /// The session at one point of a sweep; this one stays as it is.
    ///
    /// When there are parameters, sections or a sample, the netlist is compiled again and the second value
    /// holds what that found. Unlike [`run_points`](Self::run_points), this gives an
    /// unknown parameter back as an error of the netlist.
    pub fn at(&self, variation: &Variation) -> (SimResult<Self>, Option<Loaded>) {
        let current = self.changes.alteration;
        let alteration = variation.alteration.unwrap_or(current);
        let (session, loaded) = if variation.needs_compiling() {
            let overrides = variation::merged(&self.overrides, &variation.parameters);
            let changes = Changes {
                alteration,
                sections: variation::merged(&self.changes.sections, &variation.sections),
                sample: variation.sample.or(self.changes.sample),
                parts: [&self.changes.parts[..], &variation.parts].concat(),
                centred: variation.centred.clone().or_else(|| self.changes.centred.clone()),
                ..self.changes.clone()
            };
            let (session, loaded) = self.version(changes, overrides);
            let failure = "the netlist has errors at this point";
            (session.ok_or(failure), Some(loaded))
        } else if alteration == current {
            (Ok(self.clone()), None)
        } else {
            let deck = alteration.checked_sub(1).and_then(|block| self.versions.altered.get(block));
            let changes = Changes { alteration, ..self.changes.clone() };
            let session = |deck: &Arc<Deck>| Self {
                deck: Arc::clone(deck),
                source: Arc::clone(&self.source),
                parsed: Arc::default(),
                libraries: Arc::default(),
                overrides: self.overrides.clone(),
                changes,
                context: self.context.clone(),
                altered: Vec::new(),
                drives: Drives::default(),
                only: None,
                versions: Arc::clone(&self.versions),
            };
            (deck.map(session).ok_or("the netlist has no such `.alter` block"), None)
        };
        let result = session.map_err(|message| SimError::Request(message.to_owned()));
        let result = result.and_then(|mut session| {
            // One that is not new has these already.
            if session.altered.is_empty() {
                self.repeat_changes(&mut session)?;
            }
            session.only.clone_from(&variation.analyses);
            variation.devices.iter().try_for_each(|setting| session.alter(setting))?;
            Ok(session)
        });
        (result, loaded)
    }

    /// Runs the selected analyses at every point of the netlist and keeps all results.
    ///
    /// Without a sweep there is one point. An analysis that fails has its error in
    /// [`AnalysisOutcome::error`], and [`PointOutcome::failure`] finds the first one of a
    /// point. This itself fails only when the request makes no sense, as when
    /// the netlist asks for no analysis.
    ///
    /// For results that may not fit into memory, use
    /// [`run_points`](Self::run_points) or [`run`](Self::run).
    pub fn run_all(&self, settings: &BatchSettings<'_>) -> SimResult<Vec<PointOutcome>> {
        let mut outcomes = Vec::new();
        let mut points = self.step_points()?;
        self.retain_needed(&mut points, settings.analyses)?;
        self.run_points(&points, settings, |outcome| {
            outcomes.push(outcome);
            Ok(())
        })?;
        Ok(outcomes)
    }

    /// Runs the selected analyses at every point, on several threads.
    ///
    /// Outcomes reach `deliver` in the order of `points` and are identical for
    /// any number of threads. Only a few per thread are held at a time, so
    /// large sweeps can be written out as they run. A point that fails is
    /// delivered with its error and does not stop the others; an error from
    /// `deliver` does. Unknown analyses and parameters are errors before
    /// anything runs.
    ///
    /// ```
    /// use ohmic_base::CancelToken;
    /// use ohmic_session::{BatchSettings, Session, grid};
    ///
    /// let netlist = "Load\n.param r=1k\nV1 a 0 6\nR1 a 0 {r}\n.op\n\
    ///                .meas op current find i(v1)\n.end\n";
    /// let (session, _) = Session::parse("load.cir".into(), netlist.to_owned(), &[]);
    /// let session = session.ok_or("the netlist has errors")?;
    ///
    /// let points = grid(&[("r".to_owned(), vec![1e3, 2e3, 3e3])])?;
    /// let cancel = CancelToken::default();
    /// let mut currents = Vec::new();
    /// session.run_points(&points, &BatchSettings::new(&cancel), |outcome| {
    ///     currents.push(outcome.analyses[0].measurements[0].value.clone());
    ///     Ok(())
    /// })?;
    /// assert!((currents[2].clone()? + 2e-3).abs() < 1e-9);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn run_points(
        &self,
        points: &[Variation],
        settings: &BatchSettings<'_>,
        deliver: impl FnMut(PointOutcome) -> SimResult<()>,
    ) -> SimResult<()> {
        self.check_request(points, settings.analyses)?;
        if let Some(solver) = settings.solver {
            self.check_solver(settings.analyses)?;
            return self.run_on_solver(points, settings, solver, deliver);
        }
        let work =
            |index: usize, variation: &Variation| self.run_point(index, variation, settings, None);
        batch::execute(points, settings, points.len() == 1 && !self.shares_work(), work, deliver)
    }

    /// Runs the selected analyses at one point and gives `rows` every row while it is computed, so
    /// that a long analysis needs little memory. It works as [`run_points`](Self::run_points) does,
    /// but [`solver`](BatchSettings::solver) and [`only_named`](BatchSettings::only_named) have no
    /// effect: the tables in the outcome are as many as `rows` got and have only the columns that
    /// `.meas` and `.four` read. If there are no such statements, they are empty.
    ///
    /// The [guide](https://cyberdynecorp.github.io/ohmic/docs/library/files/#while-the-simulation-runs)
    /// tells which sinks write files. An error of `rows` ends its analysis and is in the outcome.
    ///
    /// ```
    /// use ohmic_base::CancelToken;
    /// use ohmic_results::MemorySink;
    /// use ohmic_session::{BatchSettings, Session, Variation};
    ///
    /// let netlist = "Load\nV1 a 0 5\nR1 a 0 1k\n.dc V1 0 5 1\n.end\n".to_owned();
    /// let (session, _) = Session::parse("load.cir".into(), netlist, &[]);
    /// let session = session.ok_or("the netlist has errors")?;
    /// let (mut rows, cancel) = (MemorySink::default(), CancelToken::default());
    /// let settings = BatchSettings::new(&cancel);
    /// let outcome = session.run_point_into(&Variation::default(), &settings, &mut rows)?;
    /// assert_eq!(rows.into_tables()[0].rows(), 6);
    /// assert!(outcome.analyses[0].tables[0].columns.is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn run_point_into(
        &self,
        point: &Variation,
        settings: &BatchSettings<'_>,
        rows: &mut dyn ResultSink,
    ) -> SimResult<PointOutcome> {
        self.check_request(std::slice::from_ref(point), settings.analyses)?;
        let work = || self.run_point(0, point, settings, Some(rows));
        batch::alone(settings, !self.shares_work(), work)
    }

    /// Whether analyses of this netlist give work to several threads.
    #[must_use]
    pub fn shares_work(&self) -> bool {
        // The allocator keeps what loading a large circuit has freed for this thread, so another
        // one needs new memory. Work for several threads needs those that `settings` allow, and
        // many transistors are faster side by side there than in the gaps between what is left of
        // a design kit.
        ohmic_engine::uses_threads(&self.deck.circuit)
            || self.deck.analyses.iter().any(ohmic_rf::handles)
    }

    /// The checks that [`run_points`](Self::run_points) makes first: every
    /// analysis and parameter named must exist.
    pub fn check_request(&self, points: &[Variation], analyses: &[String]) -> SimResult<()> {
        self.selected(analyses)?;
        self.check_parameters(points)?;
        self.check_sections(points)
    }

    /// Another section in place of one that the netlist does not read would change nothing.
    fn check_sections(&self, points: &[Variation]) -> SimResult<()> {
        let mut names = points.iter().flat_map(|point| &point.sections);
        match names.find(|(name, _)| !self.has_section(name)) {
            Some((name, _)) => Err(SimError::Request(format!(
                "no `.lib` statement of the netlist reads a section `{name}`"
            ))),
            None => Ok(()),
        }
    }

    /// Whether a `.lib` statement of the netlist, or of one of its `.alter` blocks, reads it.
    fn has_section(&self, name: &str) -> bool {
        self.decks().any(|deck| deck.sections.iter().any(|section| section == name))
    }

    /// Whether the netlist, or one of its `.alter` blocks, defines or steps it.
    fn has_parameter(&self, name: &str) -> bool {
        let is_stepped = |deck: &Deck, name: &str| {
            let steps = deck.steps.iter().map(|step| &step.target);
            let sweeps = deck.sweeps.iter().flat_map(|sweep| &sweep.targets);
            steps
                .chain(sweeps)
                .any(|target| matches!(target, StepTarget::Parameter(step) if step == name))
        };
        self.decks().any(|deck| deck.parameters.contains_key(name) || is_stepped(deck, name))
    }

    /// A parameter that the netlist does not define would change nothing.
    fn check_parameters(&self, points: &[Variation]) -> SimResult<()> {
        let mut names = points.iter().flat_map(|point| &point.parameters);
        match names.find(|(name, _)| !self.has_parameter(name)) {
            Some((name, _)) => {
                Err(SimError::Request(format!("the netlist has no parameter `{name}`")))
            }
            None => Ok(()),
        }
    }

    /// The analyses with these names, in netlist order. No names means all. At
    /// a point of a sweep these are the ones that run there.
    pub fn selected(&self, names: &[String]) -> SimResult<Vec<AnalysisSpec>> {
        self.check_names(names)?;
        let runs = |place| self.only.as_ref().is_none_or(|only| is_among(only, place));
        let chosen = self.chosen_from(&self.deck, names).into_iter();
        Ok(chosen.filter(|(place, _)| runs(*place)).map(|(_, spec)| spec).collect())
    }

    /// The analyses with these names, each with its place in the netlist. An
    /// operating point that the netlist does not ask for has none. There is a
    /// list for the netlist above the first `.alter`, and one after each.
    pub fn chosen(&self, names: &[String]) -> SimResult<Vec<Vec<PlacedAnalysis>>> {
        self.check_names(names)?;
        Ok(self.decks().map(|deck| self.chosen_from(deck, names)).collect())
    }

    /// The names of the analyses of the netlist, and of those that only an
    /// `.alter` block asks for.
    #[must_use]
    pub fn analysis_names(&self) -> Vec<&'static str> {
        let written = self.deck.analyses.iter().map(AnalysisSpec::name);
        let mut names: Vec<&'static str> = written.collect();
        for name in &self.versions.analyses {
            if !names.contains(name) {
                names.push(name);
            }
        }
        names
    }

    /// The operating point is the one analysis that needs no settings, so it
    /// need not be in the netlist.
    fn check_names(&self, names: &[String]) -> SimResult<()> {
        let known = &self.versions.analyses;
        let unknown = names.iter().find(|name| *name != "op" && !known.contains(&name.as_str()));
        Err(SimError::Request(match unknown {
            Some(name) => format!("the netlist has no `.{name}` analysis"),
            None if names.is_empty() && known.is_empty() => {
                "the netlist asks for no analysis".to_owned()
            }
            None => return Ok(()),
        }))
    }

    fn chosen_from(&self, deck: &Deck, names: &[String]) -> Vec<PlacedAnalysis> {
        let is_named = |name: &str| names.iter().any(|named| named == name);
        let written = deck.analyses.iter().enumerate();
        let written = written.filter(|(_, spec)| names.is_empty() || is_named(spec.name()));
        let mut chosen: Vec<_> = written.map(|(place, spec)| (Some(place), spec.clone())).collect();
        if is_named("op") && !self.versions.analyses.contains(&"op") {
            chosen.insert(0, (None, AnalysisSpec::Op));
        }
        chosen
    }

    fn run_point(
        &self,
        index: usize,
        variation: &Variation,
        settings: &BatchSettings<'_>,
        rows: Option<&mut dyn ResultSink>,
    ) -> PointOutcome {
        let (session, mut outcome) = self.prepare(index, variation);
        let source = Source { solved: None, rows };
        if let Ok(session) = &session {
            outcome.loose = session.loose(settings.cancel);
        }
        if let Err(error) = session.and_then(|s| s.run_selected(settings, source, &mut outcome)) {
            outcome.error = Some(error);
        }
        outcome
    }

    /// Runs the selected analyses in turn. One failure does not stop the
    /// others, since a `.tran` may fail where an `.ac` works.
    fn run_selected(
        mut self,
        settings: &BatchSettings<'_>,
        Source { solved, mut rows }: Source<'_>,
        outcome: &mut PointOutcome,
    ) -> SimResult<()> {
        for spec in self.selected(settings.analyses)? {
            settings.cancel.check()?;
            let names = match &rows {
                Some(_) => Some(Names::of_evaluations(&self.deck)),
                None => settings.only_named.then(|| Names::of(&self.deck)),
            };
            let mut kept = KeepSink::new(names);
            let mut sinks: Vec<&mut dyn ResultSink> = vec![&mut kept];
            if let Some(rows) = &mut rows {
                sinks.push(&mut **rows);
            }
            let mut sink = TeeSink::new(sinks);
            let mut observer = PointObserver {
                settings,
                point: outcome.index,
                analysis: spec.name(),
                notes: Notes::default(),
            };
            let mut run = Run { sink: &mut sink, observer: &mut observer, cancel: settings.cancel };
            let solved = solved.as_ref().filter(|_| matches!(spec, AnalysisSpec::Op));
            let result = match solved {
                Some(Solved { point, .. }) => self.with_outputs(&spec, &mut run, |session, run| {
                    ohmic_engine::write_operating_point(&session.deck.circuit, point, run)
                }),
                None => self.run(&spec, &mut run),
            };
            let device = solved.map(|solved| solved.device.to_owned());
            let error = result.err();
            let tables = kept.into_tables();
            let (measurements, diagnostics) = self.measure(&tables);
            for diagnostic in diagnostics {
                if !outcome.diagnostics.contains(&diagnostic) {
                    outcome.diagnostics.push(diagnostic);
                }
            }
            let complete = tables.iter().filter(|table| table.complete);
            let fourier = complete.flat_map(|table| self.fourier(table)).collect();
            outcome.analyses.push(AnalysisOutcome {
                spec,
                device,
                tables,
                measurements,
                fourier,
                warnings: observer.notes.warnings.0,
                texts: observer.notes.texts,
                error,
            });
        }
        Ok(())
    }
}

/// Where the results of a point come from and go to, apart from its outcome.
struct Source<'a> {
    /// An operating point that is known already and only has to be written.
    solved: Option<Solved<'a>>,
    /// Gets every row while it is computed.
    rows: Option<&'a mut dyn ResultSink>,
}

/// Whether the analysis at `place` is in a list of places. One without a place
/// runs everywhere.
fn is_among(places: &[usize], place: Option<usize>) -> bool {
    place.is_none_or(|place| places.contains(&place))
}

/// Passes the progress of one analysis on to the observer of its batch, and
/// keeps the warnings and texts for the outcome.
struct PointObserver<'a> {
    settings: &'a BatchSettings<'a>,
    point: usize,
    analysis: &'static str,
    notes: Notes,
}

impl Observer for PointObserver<'_> {
    fn progress(&mut self, progress: &Progress) {
        self.notes.progress(progress);
        self.settings.observer.progress(self.point, self.analysis, progress);
    }

    fn warning(&mut self, warning: &SimWarning) {
        self.notes.warning(warning);
    }

    fn file(&mut self, part: &FilePart<'_>) -> Result<(), String> {
        self.settings.observer.file(self.point, part)
    }
}

#[cfg(test)]
mod tests;
