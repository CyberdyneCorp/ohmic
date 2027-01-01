//! What a fault does to a circuit.

use std::cmp::Ordering;

use ohmic_base::SimWarning;
use ohmic_results::{RATINGS, Table};

use crate::PointOutcome;
use crate::verify::{Finding, Judged, Requirement};

/// What is to be said about a fault in one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A limit is missed.
    Missed,
    /// Every limit holds, but a device is beyond its ratings.
    Overloaded,
    /// There are no results that mean anything, so the fault may do anything.
    Unknown,
    /// Every limit and every rating holds.
    Kept,
}

/// A limit that is missed.
#[derive(Clone, Debug)]
pub struct Missed {
    /// The limit by its place in the list.
    pub requirement: usize,
    /// The condition under which it is worst.
    pub condition: usize,
    /// The value there, or why there is none.
    pub finding: Finding,
    /// How far the value is beyond the limit, as a part of the larger one of its bounds.
    /// Infinite without a value.
    pub size: f64,
}

/// A device beyond one of its ratings.
#[derive(Clone, Debug)]
pub struct Overload {
    /// The device.
    pub device: String,
    /// The rating, such as `vds`.
    pub rating: String,
    /// The condition under which it is worst.
    pub condition: usize,
    /// How much of the rating it uses, in percent.
    pub usage: f64,
    /// How much `.ratings` allows, in percent.
    pub allowed: f64,
}

/// Everything that is known about a circuit under all conditions.
#[derive(Clone, Debug, Default)]
pub struct Consequence {
    /// The limits that are missed, in the order of the specification.
    pub missed: Vec<Missed>,
    /// The ratings that are exceeded, the worst one first.
    pub overloads: Vec<Overload>,
    /// The conditions without results that mean anything, with the reasons.
    pub unknown: Vec<(usize, String)>,
    /// The devices that have no ratings, if others are compared with theirs.
    pub unchecked: Vec<String>,
}

impl Consequence {
    /// The worst of what was found. A limit that is missed under one condition counts more than
    /// that nothing is known under another one.
    #[must_use]
    pub const fn outcome(&self) -> Outcome {
        if !self.missed.is_empty() {
            Outcome::Missed
        } else if !self.unknown.is_empty() {
            Outcome::Unknown
        } else if !self.overloads.is_empty() {
            Outcome::Overloaded
        } else {
            Outcome::Kept
        }
    }

    /// How bad it is: the largest distance beyond a limit or a rating, as a part of it.
    #[must_use]
    pub fn size(&self) -> f64 {
        let missed = self.missed.iter().map(|missed| missed.size);
        let overloads = self.overloads.iter().map(|over| over.usage / over.allowed - 1.0);
        missed.chain(overloads).fold(0.0, f64::max)
    }

    /// Worse is greater. What breaks a limit or a rating comes before what is not known.
    pub(super) fn order(&self, other: &Self) -> Ordering {
        let class = |found: &Self| {
            if !found.missed.is_empty() || !found.overloads.is_empty() {
                2
            } else {
                usize::from(!found.unknown.is_empty())
            }
        };
        class(self).cmp(&class(other)).then(self.size().total_cmp(&other.size()))
    }

    /// The results under one condition.
    pub(super) fn of(
        requirements: &[Requirement],
        limits: &[usize],
        condition: usize,
        outcome: &PointOutcome,
    ) -> Self {
        let mut found = Self::default();
        let judged = Judged::new(requirements, limits, condition, outcome);
        if let Some(reason) = judged.failure.or_else(|| loose(outcome)) {
            found.unknown.push((condition, reason));
            return found;
        }
        for (requirement, finding) in judged.findings {
            if !finding.holds() {
                let size = miss(&requirements[requirement], &finding);
                found.miss(Missed { requirement, condition, finding, size });
            }
        }
        for table in outcome.analyses.iter().flat_map(|run| &run.tables) {
            if table.info.analysis == RATINGS {
                found.rate(table, condition);
            }
        }
        found
    }

    /// Joins the results of an open pin that leaks to where it was with those of one that leaks to
    /// ground. If only one of them keeps all limits, the leakage decides, and nobody knows it.
    pub(super) fn or_leaking(self, other: Self, condition: usize) -> Self {
        let has_results = self.unknown.is_empty() && other.unknown.is_empty();
        if has_results && self.missed.is_empty() == other.missed.is_empty() {
            let mut both = self;
            both.absorb(other);
            return both;
        }
        let reason = "the leakage of the open pin decides whether the limits hold".to_owned();
        let unknown = self.unknown.into_iter().chain(other.unknown).next();
        Self { unknown: vec![unknown.unwrap_or((condition, reason))], ..Self::default() }
    }

    /// Adds the results under another condition, and keeps the worst ones.
    pub(super) fn absorb(&mut self, other: Self) {
        other.missed.into_iter().for_each(|missed| self.miss(missed));
        other.overloads.into_iter().for_each(|over| self.overload(over));
        self.overloads.sort_by(|a, b| b.usage.total_cmp(&a.usage));
        self.unknown.extend(other.unknown);
        for name in other.unchecked {
            if !self.unchecked.contains(&name) {
                self.unchecked.push(name);
            }
        }
    }

    /// Keeps the worst condition of each limit.
    fn miss(&mut self, new: Missed) {
        match self.missed.iter_mut().find(|known| known.requirement == new.requirement) {
            Some(known) if known.size >= new.size => {}
            Some(known) => *known = new,
            None => self.missed.push(new),
        }
        self.missed.sort_by_key(|missed| missed.requirement);
    }

    /// Reads the table of `.ratings`.
    fn rate(&mut self, table: &Table, condition: usize) {
        let columns = table.info.variables.iter().zip(&table.columns);
        let values = columns.filter_map(|(v, column)| Some((v.name.as_str(), *column.first()?)));
        let allowed = values.clone().find(|(name, _)| *name == "allowed");
        let allowed = allowed.map_or(100.0, |(_, value)| value);
        let inside = |name| -> Option<&str> { str::strip_prefix(name, "use(")?.strip_suffix(')') };
        for (name, usage) in values.filter_map(|(name, usage)| Some((inside(name)?, usage))) {
            let Some((device, rating)) = name.split_once(',') else {
                if usage.is_nan() && !self.unchecked.iter().any(|known| known == name) {
                    self.unchecked.push(name.to_owned());
                }
                continue;
            };
            if usage > allowed {
                let (device, rating) = (device.to_owned(), rating.to_owned());
                self.overload(Overload { device, rating, condition, usage, allowed });
            }
        }
    }

    fn overload(&mut self, new: Overload) {
        let is_same =
            |known: &&mut Overload| (&known.device, &known.rating) == (&new.device, &new.rating);
        match self.overloads.iter_mut().find(is_same) {
            Some(known) if known.usage >= new.usage => {}
            Some(known) => *known = new,
            None => self.overloads.push(new),
        }
    }
}

/// How far a value is beyond its limit. A limit of zero has no size of its own.
fn miss(requirement: &Requirement, finding: &Finding) -> f64 {
    let Finding::Value { value, margin } = finding else { return f64::INFINITY };
    let size = requirement.bounds.size();
    -margin / if size > 0.0 { size } else { value.abs() }
}

/// Why voltages are not what the circuit decides, if a part of it floats.
fn loose(outcome: &PointOutcome) -> Option<String> {
    let mut warnings = outcome.analyses.iter().flat_map(|run| &run.warnings);
    let floating = warnings.find(|warning| matches!(warning, SimWarning::Floating { .. }));
    outcome.loose.clone().or_else(|| floating.map(ToString::to_string))
}
