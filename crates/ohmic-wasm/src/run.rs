//! Runs a netlist point after point and tells the host about it.

use ohmic_base::{
    CancelToken, Diagnostic, Severity, SimError, SimResult, SimWarning, SourceId, Span,
};
use ohmic_device::AnalysisSpec;
use ohmic_results::{Notes, Observer, Progress, Run, Table};
use ohmic_session::{Save, Session, SourceFile, Variation};

use crate::compile::{Compiled, Plan, Request, compile};
use crate::currents::CurrentLog;
use crate::event::{Event, Message, messages};
use crate::plan::check_points;
use crate::sink::{Ledger, PATIENCE, PageSink};

/// `.save` names something that no table has.
const NOT_FOUND: &str = "W1102";

/// An analysis gave a result, and a warning about it.
const DOUBTFUL: &str = "W1103";

/// An analysis gave a result, but a test in the circuit has failed.
const FAILED_TEST: &str = "E1104";

/// The program around a simulation. It is asked from inside of analyses, so it
/// must answer quickly.
pub trait Host: Sync {
    /// Milliseconds since some fixed moment.
    fn now(&self) -> f64;

    /// Takes the next event. An error ends the simulation.
    fn emit(&self, event: Event) -> SimResult<()>;
}

/// Compiles and runs a netlist. Problems of the netlist and failed analyses are
/// events; an error means that the host refused one.
pub fn simulate(request: &Request, host: &dyn Host) -> SimResult<()> {
    let Compiled { plan, sources, report } = compile(request);
    host.emit(Event::Loaded(report))?;
    let Some(plan) = plan else { return Ok(()) };
    let saves = &plan.session.deck().saves;
    let limit = request.limits.values;
    let ledger =
        Ledger { tables: 0, room: limit, limit, found: vec![None; saves.len()], refused: false };
    let mut runner = Runner {
        host,
        ledger,
        plan: &plan,
        sources: &sources,
        analysis_points: request.limits.analysis_points,
    };
    for (index, variation) in plan.points.iter().enumerate() {
        runner.point(index, variation)?;
    }
    host.emit(Event::Finished { diagnostics: missing(&plan, &runner.ledger) })
}

/// Reports requests that no table could satisfy. An analysis that failed before
/// its first table reports that itself, and says nothing about the signals.
fn missing(plan: &Plan, ledger: &Ledger) -> Vec<Message> {
    let runs = |save: &Save| plan.analyses.iter().any(|name| save.applies_to(name));
    let saves = plan.session.deck().saves.iter().zip(&ledger.found);
    let lost = saves.filter(|(save, found)| match found {
        Some(found) => !found,
        None => !runs(save),
    });
    let message = |(save, _): (&Save, _)| {
        let message = match save.analysis {
            Some(analysis) => format!("the {analysis} results have no `{}`", save.signal.trim()),
            None => format!("the results have no `{}`", save.signal.trim()),
        };
        warning(NOT_FOUND, message)
    };
    lost.map(message).collect()
}

/// A warning that belongs to no particular text.
fn warning(code: &'static str, message: String) -> Message {
    Message::general(&Diagnostic::warning(code, message, Span::new(SourceId(0), 0, 0)))
}

/// What an analysis says about its result.
fn doubt(found: &SimWarning) -> Message {
    if !found.is_failure() {
        return warning(DOUBTFUL, found.to_string());
    }
    let nowhere = Span::new(SourceId(0), 0, 0);
    Message::general(&Diagnostic::error(FAILED_TEST, found.to_string(), nowhere))
}

struct Runner<'a> {
    host: &'a dyn Host,
    ledger: Ledger,
    plan: &'a Plan,
    /// The texts of the netlist as loaded.
    sources: &'a [SourceFile],
    analysis_points: usize,
}

impl Runner<'_> {
    fn point(&mut self, index: usize, variation: &Variation) -> SimResult<()> {
        let (session, loaded) = self.plan.session.at(variation);
        let mut error = session.as_ref().err().map(ToString::to_string);
        let mut diagnostics = Vec::new();
        if let Some(loaded) = &loaded {
            let mut found = loaded.diagnostics.iter();
            let first = found.find(|found| found.severity == Severity::Error);
            error = first.map(|found| found.message.clone()).or(error);
            diagnostics = messages(&loaded.diagnostics, &loaded.sources);
        }
        self.host.emit(Event::Point {
            index,
            label: variation.to_string(),
            values: variation.values().collect(),
            diagnostics,
            error,
        })?;
        let Ok(mut session) = session else { return Ok(()) };
        let sources = loaded.map_or_else(|| self.sources.to_vec(), |loaded| loaded.sources);
        let places = self.plan.places.get(variation.alteration.unwrap_or(0));
        for (analysis, slot) in places.into_iter().flatten().enumerate() {
            let place = slot.filter(|place| variation.runs(*place));
            let written = session.analyses();
            let spec = match place {
                Some(None) => Some(AnalysisSpec::Op),
                Some(Some(place)) => written.get(place).cloned(),
                None => None,
            };
            match spec {
                Some(spec) => self.analysis(&mut session, &sources, (index, analysis), &spec)?,
                None => self.skip(index, analysis)?,
            }
        }
        Ok(())
    }

    /// Tells the page that an analysis has nothing at this point, so that it
    /// finds the others by their position.
    fn skip(&self, point: usize, analysis: usize) -> SimResult<()> {
        self.host.emit(Event::AnalysisEnd {
            point,
            analysis,
            measurements: Vec::new(),
            fourier: Vec::new(),
            diagnostics: Vec::new(),
            texts: Vec::new(),
            error: None,
        })
    }

    /// Runs one analysis. If it fails, the others still run.
    fn analysis(
        &mut self,
        session: &mut Session,
        sources: &[SourceFile],
        (point, analysis): (usize, usize),
        spec: &AnalysisSpec,
    ) -> SimResult<()> {
        let deck = session.deck();
        let (saves, keep) =
            (deck.saves.clone(), !deck.measures.is_empty() || !deck.fourier.is_empty());
        let buses = deck.buses.clone();
        let detached = deck.circuit.detached.as_deref().filter(|_| point == 0);
        let currents = detached.map(|detached| CurrentLog::new(&detached.terminals));
        let place = (point, analysis);
        let shown = (&saves[..], &buses[..]);
        let mut sink = PageSink::new(self.host, &mut self.ledger, shown, place, keep, currents);
        let mut watcher = Watcher {
            host: self.host,
            point,
            analysis,
            fraction: 0.0,
            reported: f64::MIN,
            notes: Notes::default(),
        };
        let result = check_points(spec, self.analysis_points).and_then(|()| {
            let cancel = CancelToken::default();
            session.run(spec, &mut Run { sink: &mut sink, observer: &mut watcher, cancel: &cancel })
        });
        let tables = sink.finish()?;
        if self.ledger.refused {
            return result;
        }
        let (measurements, malformed) = session.measure(&tables);
        let doubts = watcher.notes.warnings.0.iter().map(doubt);
        let diagnostics = doubts.chain(messages(&malformed, sources)).collect();
        let complete = tables.iter().filter(|table: &&Table| table.complete);
        let fourier = complete.flat_map(|table| session.fourier(table));
        self.host.emit(Event::AnalysisEnd {
            point,
            analysis,
            measurements: measurements.into_iter().map(Into::into).collect(),
            fourier: fourier.map(Into::into).collect(),
            diagnostics,
            texts: watcher.notes.texts,
            error: result.err().as_ref().map(SimError::to_string),
        })
    }
}

/// Passes progress on, but not at every step, and keeps the warnings and texts.
struct Watcher<'a> {
    host: &'a dyn Host,
    point: usize,
    analysis: usize,
    fraction: f64,
    reported: f64,
    notes: Notes,
}

impl Observer for Watcher<'_> {
    fn progress(&mut self, progress: &Progress) {
        self.notes.progress(progress);
        let mut fallback = None;
        match progress {
            Progress::Fraction(fraction) => self.fraction = *fraction,
            Progress::Fallback(name) => fallback = Some(*name),
            _ => return,
        }
        let now = self.host.now();
        if fallback.is_none() && now - self.reported < PATIENCE {
            return;
        }
        self.reported = now;
        let Self { point, analysis, fraction, .. } = *self;
        // A page that refuses this will refuse the rows too, which ends the run.
        let _refused = self.host.emit(Event::Progress { point, analysis, fraction, fallback });
    }

    fn warning(&mut self, warning: &SimWarning) {
        self.notes.warning(warning);
    }
}
