//! Sources whose value a program sets while an analysis waits: `V1 a 0 external`.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::{SimError, SimResult, SimWarning};
use ohmic_circuit::Deck;
use ohmic_engine::PausedTransient;
use ohmic_results::Observer;

use crate::DeviceSetting;

/// Times with a value each, with straight lines between them.
type Points = Arc<[(f64, f64)]>;

/// What was set for each source, and how far the analysis has come.
#[derive(Clone, Default)]
pub(crate) struct Drives {
    points: HashMap<String, Points>,
    /// The time of the last pause. Nobody asks for the values before it any more.
    now: f64,
    /// Whether the circuit has changed since the analysis paused.
    pub(crate) has_changed: bool,
}

impl Drives {
    /// Notes that an analysis begins, or where it waits.
    pub(crate) fn pause_at(&mut self, paused: Option<&PausedTransient>) {
        self.now = paused.map_or(0.0, PausedTransient::time);
    }

    /// Lets a source follow `new` from the first of these points on. Until then it does what it
    /// was told before.
    pub(crate) fn add(
        &mut self,
        deck: &mut Deck,
        source: &str,
        new: &[(f64, f64)],
    ) -> SimResult<()> {
        check(source, new)?;
        let old = self.points.get(source).map_or(&[][..], |points| points);
        let points: Points = joined(old, new, self.now).into();
        follow(deck, source, &points)?;
        if new.is_empty() {
            return Ok(());
        }
        self.points.insert(source.to_owned(), points);
        self.has_changed = true;
        Ok(())
    }

    /// Repeats everything in a circuit that was compiled again.
    pub(crate) fn repeat(&self, deck: &mut Arc<Deck>) -> SimResult<()> {
        if self.points.is_empty() {
            return Ok(());
        }
        let deck = Arc::make_mut(deck);
        self.points.iter().try_for_each(|(source, points)| follow(deck, source, points))
    }

    /// Warns about the sources that no program has set, for an analysis that gives none a chance.
    pub(crate) fn warn_about_others(&self, deck: &Deck, observer: &mut dyn Observer) {
        let external = deck.waveforms.keys().filter(|(_, function)| function == "external");
        let mut idle: Vec<_> = external
            .map(|(name, _)| name)
            .filter(|name| !self.points.contains_key(*name))
            .collect();
        idle.sort_unstable();
        for name in idle {
            let message = "the source is `external`, but no program has set its value, so it \
                           keeps its DC value";
            let (instance, message) = (name.clone(), message.to_owned());
            observer.warning(&SimWarning::Model { instance, message });
        }
    }
}

/// The setting of the resistance in series with a source.
pub(crate) fn resistance(source: &str, value: f64) -> DeviceSetting {
    DeviceSetting { instance: source.to_owned(), parameter: "rser".to_owned(), value }
}

fn check(source: &str, points: &[(f64, f64)]) -> SimResult<()> {
    let refuse = |problem: String| Err(SimError::Request(format!("`{source}`: {problem}")));
    if points.iter().any(|(time, value)| !time.is_finite() || !value.is_finite()) {
        return refuse("a time or a value is not finite".to_owned());
    }
    match points.windows(2).find(|pair| pair[1].0 < pair[0].0) {
        Some(pair) => refuse(format!("the time {} comes after {}", pair[1].0, pair[0].0)),
        None => Ok(()),
    }
}

fn follow(deck: &mut Deck, source: &str, points: &Points) -> SimResult<()> {
    let circuit = &mut deck.circuit;
    if !circuit.batches.iter_mut().any(|batch| batch.drive(source, points)) {
        let message = format!("the netlist has no source `{source}` with `external`");
        return Err(SimError::Request(message));
    }
    if let Some(detached) = &mut circuit.detached {
        detached.circuit.batches.iter_mut().any(|batch| batch.drive(source, points));
    }
    Ok(())
}

/// The old points up to the first new one, but nothing that is over at `now`, and the new ones.
fn joined(old: &[(f64, f64)], new: &[(f64, f64)], now: f64) -> Vec<(f64, f64)> {
    let Some(&(first, _)) = new.first() else { return old.to_vec() };
    let over = old.partition_point(|point| point.0 <= now).saturating_sub(1);
    let end = old.partition_point(|point| point.0 < first);
    let mut points = old[over.min(end)..end].to_vec();
    // The value that the old points have where the new ones begin.
    match (points.last(), old.get(end)) {
        (Some(&(t0, v0)), Some(&(t1, v1))) => {
            points.push((first, v0 + (v1 - v0) * (first - t0) / (t1 - t0)));
        }
        (Some(&(_, last)), None) => points.push((first, last)),
        (None, _) => {}
    }
    points.extend(new);
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_points_replace_those_after_them() {
        let old = [(1.0, 0.0), (2.0, 4.0), (3.0, 4.0)];
        assert_eq!(joined(&[], &[(5.0, 1.0)], 0.0), [(5.0, 1.0)]);
        assert_eq!(joined(&old, &[], 9.0), old);
        let cut = [(1.0, 0.0), (1.5, 2.0), (1.5, 9.0)];
        assert_eq!(joined(&old, &[(1.5, 9.0)], 0.0), cut);
        assert_eq!(joined(&old, &[(2.0, 9.0)], 0.0), [(1.0, 0.0), (2.0, 4.0), (2.0, 9.0)]);
        assert_eq!(joined(&old, &[(1.0, 9.0)], 0.0), [(1.0, 9.0)]);
        let later = [(1.0, 0.0), (2.0, 4.0), (3.0, 4.0), (4.0, 4.0), (4.0, 9.0)];
        assert_eq!(joined(&old, &[(4.0, 9.0)], 0.5), later);
    }

    #[test]
    fn what_is_over_is_forgotten() {
        let old = [(1.0, 0.0), (2.0, 4.0), (3.0, 4.0)];
        assert_eq!(
            joined(&old, &[(4.0, 9.0)], 2.5),
            [(2.0, 4.0), (3.0, 4.0), (4.0, 4.0), (4.0, 9.0)]
        );
        assert_eq!(joined(&old, &[(8.0, 9.0)], 7.0), [(3.0, 4.0), (8.0, 4.0), (8.0, 9.0)]);
        // Points of the past count for what follows.
        assert_eq!(joined(&old, &[(2.2, 9.0)], 2.5), [(2.0, 4.0), (2.2, 4.0), (2.2, 9.0)]);
    }
}
