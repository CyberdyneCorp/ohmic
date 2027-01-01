//! Passes on what devices say at the points of an analysis, and does what they ask for.

use std::collections::{HashMap, HashSet};

use ohmic_base::{SimError, SimResult, SimWarning};
use ohmic_device::{Circuit, Remark, RemarkKind, Watch};
use ohmic_results::{FilePart, Observer, Progress};

use crate::evaluate::{Conditions, Solution};
use crate::mixed::Events;

/// Texts that one analysis passes on. Models may write one at every time step.
const MOST_TEXTS: usize = 1000;

/// Characters of a text that are passed on.
const LONGEST_TEXT: usize = 1000;

/// What the devices want at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wishes {
    /// The analysis can end here.
    pub(crate) end: bool,
    /// The longest next time step, in seconds.
    pub(crate) longest_step: f64,
    /// A waveform has a corner at the point.
    pub(crate) turns: bool,
}

/// Hears the devices at every point of one analysis.
#[derive(Debug, Default)]
pub(crate) struct Listener {
    /// Texts and wishes to end belong to a part of a larger analysis and are dropped.
    is_deaf: bool,
    /// Whether time goes on, so that the files of models have something to say.
    takes_files: bool,
    /// The files that nobody takes, with the element that writes them.
    refused: HashSet<(String, String)>,
    has_begun: bool,
    /// What was seen of the ratings of devices.
    pub(crate) watch: Watch,
    /// The value of a sweep, where there is no time.
    pub(crate) swept: f64,
    texts: usize,
    warnings: usize,
    failures: usize,
    /// The last text of each device that writes one only when it changes.
    last: HashMap<(String, usize), String>,
    /// Who has said at the last point that there is a corner.
    corners: HashSet<(String, usize)>,
    /// The shortest time step that is taken, in seconds.
    shortest_step: f64,
}

impl Listener {
    /// For a transient analysis within another analysis, which repeats many points.
    pub(crate) fn deaf() -> Self {
        Self { is_deaf: true, ..Self::default() }
    }

    /// For a transient analysis, which also passes on the files of models.
    pub(crate) fn with_files() -> Self {
        Self { takes_files: true, ..Self::default() }
    }

    /// The same for steps of at least `shortest` seconds. A model that wants shorter ones would
    /// hold up the analysis nearly for ever.
    pub(crate) fn with_steps_from(self, shortest: f64) -> Self {
        Self { shortest_step: shortest, ..self }
    }

    /// Goes on with an analysis whose start was heard before.
    pub(crate) const fn go_on(&mut self) {
        self.has_begun = true;
    }

    /// Whether the analysis is one of its own and not a part of another.
    pub(crate) const fn is_on_its_own(&self) -> bool {
        !self.is_deaf
    }

    /// Asks all devices and the digital part at a solution. An error of a device ends
    /// the analysis.
    pub(crate) fn hear(
        &mut self,
        circuit: &Circuit,
        events: Option<&mut Events>,
        conditions: &Conditions,
        solution: &Solution,
        observer: &mut dyn Observer,
    ) -> SimResult<Wishes> {
        let mut remarks = Vec::new();
        for batch in circuit.batches.iter().filter(|batch| batch.has_remarks()) {
            batch.remarks(&conditions.at(solution, false), !self.has_begun, &mut remarks);
        }
        self.has_begun = true;
        if !self.is_deaf && !circuit.ratings.limits.is_empty() {
            let cx = conditions.at(solution, false);
            let place = if conditions.transient { conditions.time } else { self.swept };
            circuit.ratings.check(circuit, &cx, place, &mut self.watch, &mut remarks);
        }
        remarks.extend(events.into_iter().flat_map(|events| events.take_remarks()));
        self.pass_on(remarks, observer)
    }

    /// Hears what the digital part has to say at the end of a transient analysis.
    pub(crate) fn hear_end(
        &mut self,
        events: &mut Events,
        observer: &mut dyn Observer,
    ) -> SimResult<()> {
        events.end();
        self.pass_on(events.take_remarks(), observer).map(drop)
    }

    fn pass_on(&mut self, remarks: Vec<Remark>, observer: &mut dyn Observer) -> SimResult<Wishes> {
        let mut wishes = Wishes { end: false, longest_step: f64::INFINITY, turns: false };
        let corners = std::mem::take(&mut self.corners);
        for Remark { instance, kind } in remarks {
            match kind {
                RemarkKind::Text(text) => self.say(&text, observer),
                RemarkKind::Change(number, text) => {
                    let last = self.last.entry((instance, number)).or_default();
                    if *last != text {
                        last.clone_from(&text);
                        self.say(&text, observer);
                    }
                }
                RemarkKind::File { name, is_first, text } => {
                    let part = FilePart { instance: &instance, name: &name, is_first, text: &text };
                    self.write(&part, observer);
                }
                RemarkKind::Warning(message) => self.warn(instance, &message, observer),
                RemarkKind::Failure(message) => self.fail(instance, &message, observer),
                RemarkKind::Error(message) => return Err(SimError::Device { instance, message }),
                RemarkKind::Finish if self.is_deaf => {}
                RemarkKind::Finish => {
                    self.say(&format!("{instance}: the model ends the analysis"), observer);
                    wishes.end = true;
                }
                RemarkKind::Turn(number) => {
                    let own = (instance, number);
                    wishes.turns |= !corners.contains(&own);
                    self.corners.insert(own);
                }
                RemarkKind::LongestStep(step) if step > 0.0 && step >= self.shortest_step => {
                    wishes.longest_step = wishes.longest_step.min(step);
                }
                RemarkKind::LongestStep(step) => {
                    let mut message = format!("the model asks for time steps of {step} s");
                    if step > 0.0 {
                        let shortest = self.shortest_step;
                        message = format!(
                            "the model asks for time steps of {step:e} s, shorter than any that \
                             this analysis takes, {shortest:.1e} s"
                        );
                    }
                    return Err(SimError::Device { instance, message });
                }
            }
        }
        Ok(wishes)
    }

    /// Passes on a part of a file. If nobody takes it, the user learns why, but only once.
    fn write(&mut self, part: &FilePart<'_>, observer: &mut dyn Observer) {
        let file = (part.instance.to_owned(), part.name.to_owned());
        if !self.takes_files || self.refused.contains(&file) {
            return;
        }
        if let Err(reason) = observer.file(part) {
            self.refused.insert(file);
            let message = format!("the file `{}` is not written: {reason}", part.name);
            self.warn(part.instance.to_owned(), &message, observer);
        }
    }

    fn warn(&mut self, instance: String, message: &str, observer: &mut dyn Observer) {
        if self.warnings < MOST_TEXTS {
            self.warnings += 1;
            observer.warning(&SimWarning::Model { instance, message: shortened(message) });
        }
    }

    /// Failures have a count of their own, so that many warnings do not hide them.
    fn fail(&mut self, instance: String, message: &str, observer: &mut dyn Observer) {
        if self.failures < MOST_TEXTS {
            self.failures += 1;
            observer.warning(&SimWarning::Failure { instance, message: shortened(message) });
        }
    }

    fn say(&mut self, text: &str, observer: &mut dyn Observer) {
        if self.is_deaf || self.texts > MOST_TEXTS {
            return;
        }
        self.texts += 1;
        let text = if self.texts > MOST_TEXTS {
            format!(
                "the models of this analysis wrote more than {MOST_TEXTS} texts; no more follow"
            )
        } else {
            shortened(text)
        };
        observer.progress(&Progress::Text(text));
    }
}

/// A text without the end of its line, and without what is too long to be read.
fn shortened(text: &str) -> String {
    let text = text.trim_end_matches('\n');
    match text.char_indices().nth(LONGEST_TEXT) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}
