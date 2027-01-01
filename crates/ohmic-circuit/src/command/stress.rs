//! `.losses`, `.ratings` and `.soa`: the heat of every device, and what it stands.

use std::sync::Arc;

use ohmic_base::{SourceId, Span};
use ohmic_device::{Area, AreaCurve};
use ohmic_syntax::{Command, Value};

use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::ratings;
use crate::scope::ScopeId;

/// What [`set_ratings`](Elaborator::set_ratings) reads.
const RATINGS: &str = "[derate=share]";
/// What [`set_losses`](Elaborator::set_losses) reads.
const LOSSES: &str = "[from=time] [to=time]";
/// What [`operating_area`](Elaborator::operating_area) reads.
const AREA: &str = "model dc|length volts,amperes volts,amperes ...";

/// The curves of one model, which several statements give.
pub(crate) struct AreaDraft {
    /// The first statement.
    span: Span,
    forever: Option<AreaCurve>,
    pulses: Vec<(f64, AreaCurve)>,
}

impl Elaborator {
    /// `.losses from=1m to=2m`.
    pub(super) fn set_losses(&mut self, scope: ScopeId, command: &Command) {
        // `None` means that an error was reported.
        if let Some(window) = self.loss_window(scope, command) {
            self.requests.losses = Some(window);
        }
    }

    fn loss_window(&mut self, scope: ScopeId, command: &Command) -> Option<[Option<f64>; 2]> {
        if self.requests.losses.is_some() {
            return self.given_twice(".losses", command.name.span);
        }
        let flat = Flat::new(&command.args);
        if flat.positional.len() > 0 {
            return self.refuse(command, LOSSES);
        }
        let mut window = [None; 2];
        for (key, values) in &flat.assigned {
            let (place, [value]) = (&*key.name.text, values) else {
                return self.refuse(command, LOSSES);
            };
            let Some(place) = ["from", "to"].iter().position(|name| *name == place) else {
                return self.refuse(command, LOSSES);
            };
            let time = self.scopes.number(scope, value)?;
            if window[place].replace(time).is_some() {
                return self.given_twice(&key.name.text, key.name.span);
            }
        }
        let [from, to] = window;
        if from.is_some_and(|from| from < 0.0) || from.zip(to).is_some_and(|(from, to)| from >= to)
        {
            let message =
                "`.losses` needs times of which the second is the later one, from zero on";
            self.scopes.error(code::BAD_VALUE, message, command.name.span);
            return None;
        }
        Some(window)
    }

    /// `.ratings derate=0.8`.
    pub(super) fn set_ratings(&mut self, scope: ScopeId, command: &Command) {
        // `None` means that an error was reported.
        if let Some(share) = self.derating(scope, command) {
            self.scopes.reported_ratings = Some(share);
        }
    }

    fn derating(&mut self, scope: ScopeId, command: &Command) -> Option<f64> {
        if self.scopes.reported_ratings.is_some() {
            return self.given_twice(".ratings", command.name.span);
        }
        let flat = Flat::new(&command.args);
        match (flat.positional.len(), &flat.assigned[..]) {
            (0, []) => Some(1.0),
            (0, [(key, [value])]) if key.name.text == "derate" => {
                // A sign for percent would be read as a unit and lost.
                let is_percent = matches!(value, Value::Word(word) if word.text.ends_with('%'));
                let share = if is_percent { None } else { Some(self.scopes.number(scope, value)?) };
                let share = share.filter(|share| *share > 0.0 && *share <= 1.0);
                if share.is_none() {
                    let message = "`derate` is the share of every limit that may be used, above 0 and up \
                                   to 1: 0.8 for 80 %";
                    self.scopes.error(code::BAD_VALUE, message, value.span());
                }
                share
            }
            _ => self.refuse(command, RATINGS),
        }
    }

    /// `.soa irf540 dc 1,23 10,15 100,0.3` and `.soa irf540 1m 1,110 100,1.5`.
    pub(super) fn operating_area(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let flat = Flat::new(&command.args);
        let values: Vec<&Value> = flat.positional.iter().collect();
        let [Value::Word(model), length, points @ ..] = &values[..] else {
            return self.bad_command(command, AREA);
        };
        if !flat.assigned.is_empty() || points.is_empty() || points.len() % 2 == 1 {
            return self.bad_command(command, AREA);
        }
        let Some(place) = self.scopes.model_scope(scope, &model.text) else {
            let message = format!("there is no model `{}`", model.text);
            self.scopes.error(code::UNKNOWN_MODEL, message, model.span);
            return None;
        };
        let card = self.scopes.card(place, &model.text)?;
        if !ratings::has_area(&card) {
            let message = "`.soa` is for diodes, bipolar transistors and MOS transistors";
            self.scopes.error(code::BAD_COMMAND, message, model.span);
            return None;
        }
        let name = card.name.clone();
        let is_steady = matches!(length, Value::Word(word) if word.text == "dc");
        let length = if is_steady {
            None
        } else {
            Some(self.above_zero(scope, length, "the length of a pulse")?)
        };
        let numbers = points.iter().map(|value| self.scopes.number(scope, value));
        let numbers: Vec<f64> = numbers.collect::<Option<_>>()?;
        let curve = match AreaCurve::new(numbers.as_chunks().0.to_vec()) {
            Ok(curve) => curve,
            Err(message) => {
                self.scopes.error(code::BAD_VALUE, message, command.name.span);
                return None;
            }
        };
        if !self.scopes.reads_ratings() {
            let message = "`.soa` counts only with `.ratings` or `.option warn=1`";
            self.scopes.warn(code::COMMAND_IGNORED, message, command.name.span);
        }
        let span = command.name.span;
        let empty = || AreaDraft { span, forever: None, pulses: Vec::new() };
        let draft = self.requests.area_drafts.entry(name).or_insert_with(empty);
        match length {
            Some(length) => draft.pulses.push((length, curve)),
            None if draft.forever.replace(curve).is_some() => {
                return self.given_twice("dc", span);
            }
            None => {}
        }
        Some(())
    }

    /// Warns if no analysis makes the table of a statement.
    pub(super) fn check_stress(&mut self) {
        let analyses = &self.requests.analyses;
        let has = |names: &[&str]| analyses.iter().any(|spec| names.contains(&spec.name()));
        let has_losses = self.requests.losses.is_some();
        let has_ratings = self.scopes.reported_ratings.is_some();
        let mut lacking = Vec::new();
        // Without any analysis the operating point can still be asked for.
        if !analyses.is_empty() && has_losses && !has(&["op", "tran"]) {
            lacking.push("`.losses` has no effect without `.op` or `.tran`");
        }
        if !analyses.is_empty() && has_ratings && !has(&["op", "dc", "tran"]) {
            lacking.push("`.ratings` has no effect without `.op`, `.dc` or `.tran`");
        }
        for message in lacking {
            self.scopes.warn(code::COMMAND_IGNORED, message, Span::new(SourceId(0), 0, 0));
        }
    }

    /// Puts the curves of every model together once all statements are read.
    pub(super) fn finish_areas(&mut self) {
        let mut drafts: Vec<_> =
            std::mem::take(&mut self.requests.area_drafts).into_iter().collect();
        drafts.sort_by_key(|(_, draft)| (draft.span.source.0, draft.span.start));
        for (name, AreaDraft { span, forever, pulses }) in drafts {
            let without = || "the curve for `dc` is missing".to_owned();
            match forever.ok_or_else(without).and_then(|forever| Area::new(forever, pulses)) {
                Ok(area) => {
                    self.requests.areas.insert(name, Arc::new(area));
                }
                Err(message) => {
                    let message = format!("in `.soa {name}`, {message}");
                    self.scopes.error(code::BAD_VALUE, message, span);
                }
            }
        }
    }
}
