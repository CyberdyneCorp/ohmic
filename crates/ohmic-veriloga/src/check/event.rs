//! The events in `@(...)`.

use super::Checker;
use super::builtin::{self, Builtin};
use crate::border::{CHANGE, MOVED};
use crate::form::{Event, ExprId, Tolerances, Type};
use crate::problem::{Checked, Problem, code, warn};
use crate::source::Place;
use crate::tree::{NodeId, NodeKind, Word};

impl Checker<'_> {
    /// Events with `or` or commas between them.
    pub(super) fn events(&mut self, events: &[NodeId]) -> Checked<Vec<Event>> {
        let mut found = Vec::new();
        for id in events {
            let tree = self.tree;
            let node = tree.node(*id);
            let (name, arguments): (_, &[Option<NodeId>]) = match &node.kind {
                NodeKind::Name(name) => (*name, &[]),
                NodeKind::Call(word, arguments) => (word.name, arguments),
                _ => {
                    let message = "expected an event such as `initial_step`";
                    return Err(Problem::error(code::SYNTAX, node.place, message).into());
                }
            };
            found.extend(self.event(Word { name, place: node.place }, arguments)?);
        }
        Ok(found)
    }

    /// One event, or none if it can never happen.
    fn event(&mut self, word: Word, arguments: &[Option<NodeId>]) -> Checked<Option<Event>> {
        let place = word.place;
        let text = self.text(word);
        Ok(Some(match text {
            "initial_step" | "final_step" => {
                return self.end_of_analysis(word, arguments, text == "initial_step");
            }
            "cross" => {
                let [value, direction, time, distance, enable] =
                    self.with_gaps(word, arguments, 1)?;
                Event::Cross {
                    value: self.given(value, word)?,
                    direction: self.side(direction)?,
                    tolerances: self.tolerances(time, distance)?,
                    enable: self.enable(enable)?,
                }
            }
            "above" => {
                let [value, time, distance, enable] = self.with_gaps(word, arguments, 1)?;
                Event::Above {
                    value: self.given(value, word)?,
                    tolerances: self.tolerances(time, distance)?,
                    enable: self.enable(enable)?,
                }
            }
            "timer" => {
                let [start, period, time, enable] = self.with_gaps(word, arguments, 1)?;
                Event::Timer {
                    start: self.given(start, word)?,
                    period: self.optional(period.as_ref())?,
                    tolerance: self.optional(time.as_ref())?,
                    enable: self.enable(enable)?,
                }
            }
            MOVED => {
                let [value, delta, time, distance, enable] = self.with_gaps(word, arguments, 2)?;
                Event::Moved {
                    value: self.given(value, word)?,
                    delta: self.given(delta, word)?,
                    tolerances: self.tolerances(time, distance)?,
                    enable: self.enable(enable)?,
                }
            }
            CHANGE => {
                let [value] = self.with_gaps(word, arguments, 1)?;
                Event::Change(self.given(value, word)?)
            }
            _ if matches!(builtin::find(text), Some(Builtin::Event)) => {
                let what = format!("the event `{text}`, which belongs into digital blocks,");
                return Err(Problem::unsupported(place, what).into());
            }
            _ => {
                let message = format!("there is no event `{text}`");
                return Err(Problem::error(code::UNKNOWN_NAME, place, message).into());
            }
        }))
    }

    fn end_of_analysis(
        &mut self,
        word: Word,
        arguments: &[Option<NodeId>],
        is_first: bool,
    ) -> Checked<Option<Event>> {
        let names = self.arguments(word, arguments, 0, usize::MAX)?;
        let analyses = self.analyses(&names)?;
        if analyses.is_empty() && !names.is_empty() {
            // Only unknown analyses, about which there was a warning.
            return Ok(None);
        }
        if is_first {
            return Ok(Some(Event::InitialStep(analyses)));
        }
        let message = "`final_step` never comes, so this has no effect";
        warn(self.problems, Problem::warning(code::NO_EFFECT, word.place, message));
        Ok(Some(Event::FinalStep(analyses)))
    }

    /// Up to `N` arguments, of which all but the first `needed` may be left out, also by
    /// a comma with nothing before it.
    pub(super) fn with_gaps<const N: usize>(
        &self,
        name: Word,
        arguments: &[Option<NodeId>],
        needed: usize,
    ) -> Checked<[Option<NodeId>; N]> {
        let mut all = [None; N];
        let is_complete =
            arguments.len() >= needed && arguments.iter().take(needed).all(Option::is_some);
        if !is_complete || arguments.len() > N {
            let message = format!("`{}` takes {needed} to {N} arguments", self.text(name));
            return Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into());
        }
        all[..arguments.len()].copy_from_slice(arguments);
        Ok(all)
    }

    /// A real argument that [`with_gaps`](Self::with_gaps) has found to be there.
    pub(super) fn given(&mut self, value: Option<NodeId>, name: Word) -> Checked<ExprId> {
        self.optional(value.as_ref())?.ok_or_else(|| missing(name.place))
    }

    pub(super) fn side(&mut self, value: Option<NodeId>) -> Checked<Option<ExprId>> {
        value.map(|value| self.expression_as(value, Type::Integer)).transpose()
    }

    fn enable(&mut self, value: Option<NodeId>) -> Checked<Option<ExprId>> {
        value.map(|value| self.condition(value)).transpose()
    }

    fn tolerances(&mut self, time: Option<NodeId>, value: Option<NodeId>) -> Checked<Tolerances> {
        Ok(Tolerances {
            time: self.optional(time.as_ref())?,
            value: self.tolerance(value.as_ref())?,
        })
    }
}

fn missing(place: Place) -> Box<Problem> {
    Box::new(Problem::error(code::BAD_ARGUMENTS, place, "an argument is missing"))
}
