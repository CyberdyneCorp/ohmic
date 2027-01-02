//! What can change in a circuit, and by how much.

use std::collections::HashMap;

use ohmic_base::SimResult;
use ohmic_circuit::{Centred, Distribution, DrawPlace, Drawn, Moved, Part};

use super::Tolerance;
use crate::Variation;
use crate::verify::Verification;

/// The change of a part that nobody gave a tolerance.
const ASSUMED: f64 = 0.01;

/// The elements whose value may change without a statement that names them.
const WITH_VALUE: [char; 5] = ['r', 'c', 'l', 'v', 'i'];

/// Who gave a tolerance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A random function of the netlist, such as `agauss`.
    Netlist,
    /// `.tolerance` in the specification.
    Specification,
    /// Nobody, so it is 1 %.
    Assumed,
}

/// Something with a tolerance.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// The element, the parameter, or what uses a random function, such as `xu1[vref]`. A number
    /// in parentheses tells several functions of the same one apart.
    pub name: String,
    /// The value in the middle, under the first condition where it is not zero. That of a random
    /// function can be zero.
    pub nominal: f64,
    /// The distance to both ends, in the unit of the value.
    pub reach: f64,
    /// The standard deviation as a part of `reach`.
    pub deviation: f64,
    /// The fourth moment as a multiple of that of the standard deviation: 3 for a normal
    /// distribution, 1.8 for an even one and 1 if there are only both ends.
    pub kurtosis: f64,
    /// Who gave the tolerance.
    pub origin: Origin,
}

/// How to change a source.
enum Handle {
    Draw(DrawPlace),
    Part(String, f64),
    Parameter(String, f64),
}

/// All sources, with what the conditions make of them.
pub(super) struct Sources {
    pub(super) list: Vec<Source>,
    pub(super) unchanged: Vec<String>,
    handles: Vec<Handle>,
    /// Each condition with random functions in the middle, and the values of its parameters.
    points: HashMap<usize, (Variation, HashMap<String, f64>)>,
}

/// Adds the parts under another condition. The value of a part is the first one that is not zero.
fn join(parts: &mut Vec<Part>, others: Vec<Part>) {
    let places: HashMap<String, usize> =
        parts.iter().enumerate().map(|(at, part)| (part.name.clone(), at)).collect();
    for other in others {
        match places.get(&other.name) {
            Some(&at) if parts[at].value.is_none_or(|value| value == 0.0) => parts[at] = other,
            Some(_) => {}
            None => parts.push(other),
        }
    }
}

impl Sources {
    pub(super) fn new(verification: &Verification, conditions: &[usize]) -> SimResult<Self> {
        let mut sources = Self {
            list: Vec::new(),
            unchanged: Vec::new(),
            handles: Vec::new(),
            points: HashMap::new(),
        };
        let mut drawn: Vec<Drawn> = Vec::new();
        let mut parts: Vec<Part> = Vec::new();
        for &condition in conditions {
            let point = verification.point(condition, None);
            let point = Variation { centred: Some(Centred::default()), ..point };
            let mut inventory = verification.session.at(&point).0?.inventory()?;
            for draw in inventory.drawn.drain(..).filter(|draw| draw.distribution.reach > 0.0) {
                if !drawn.iter().any(|known| known.place == draw.place) {
                    drawn.push(draw);
                }
            }
            let parameters = std::mem::take(&mut inventory.parameters);
            sources.points.insert(condition, (point, parameters));
            join(&mut parts, inventory.parts);
        }
        sources.add_parameters(verification, conditions);
        // What the specification says about an element goes before the netlist.
        let tolerance = |name: &str| {
            let mut latest = verification.tolerances.iter().rev();
            latest.find(|known| known.names.iter().any(|pattern| pattern.fits(name)))
        };
        drawn.retain(|draw| !sources.has(&draw.owner) && tolerance(&draw.owner).is_none());
        for part in &parts {
            let value = part.value.filter(|value| *value != 0.0);
            let is_drawn = drawn.iter().any(|draw| {
                let inside = draw.owner.strip_prefix(&part.name);
                inside.is_some_and(|rest| rest.is_empty() || rest.starts_with(['[', '.']))
            });
            let is_top = part.instance.is_empty();
            match (value, tolerance(&part.name)) {
                (Some(value), Some(given)) => sources.add_part(&part.name, value, given),
                (Some(value), None) if is_top && !is_drawn && WITH_VALUE.contains(&part.letter) => {
                    sources.add_assumed(&part.name, value);
                }
                (None, _) if is_top && !is_drawn => sources.unchanged.push(part.name.clone()),
                _ => {}
            }
        }
        sources.add_draws(drawn);
        Ok(sources)
    }

    fn has(&self, name: &str) -> bool {
        self.list.iter().any(|source| source.name == name)
    }

    fn add(&mut self, name: &str, nominal: f64, given: &Tolerance, origin: Origin) {
        // An even distribution within the tolerance has this deviation.
        let even = (3.0_f64.sqrt().recip(), Distribution::EVEN);
        let (deviation, kurtosis) =
            given.sigma.map_or(even, |sigma| (sigma.recip(), Distribution::NORMAL));
        self.list.push(Source {
            name: name.to_owned(),
            nominal,
            reach: given.reach * nominal.abs(),
            deviation,
            kurtosis,
            origin,
        });
    }

    fn add_part(&mut self, name: &str, value: f64, given: &Tolerance) {
        self.add(name, value, given, Origin::Specification);
        self.handles.push(Handle::Part(name.to_owned(), given.reach));
    }

    fn add_assumed(&mut self, name: &str, value: f64) {
        let assumed = Tolerance { names: Vec::new(), reach: ASSUMED, sigma: None };
        self.add(name, value, &assumed, Origin::Assumed);
        self.handles.push(Handle::Part(name.to_owned(), ASSUMED));
    }

    /// Adds the parameters that the specification names. A parameter goes before an element of
    /// the same name, as in `.variable`.
    fn add_parameters(&mut self, verification: &Verification, conditions: &[usize]) {
        let mut values: HashMap<String, f64> = HashMap::new();
        for (_, own) in conditions.iter().filter_map(|at| self.points.get(at)) {
            for (name, value) in own {
                let known = values.entry(name.clone()).or_default();
                *known = if *known == 0.0 { *value } else { *known };
            }
        }
        for given in verification.tolerances.iter().rev() {
            for name in given.names.iter().map(|name| &name.text) {
                if let Some(value) = values.get(name)
                    && !self.has(name)
                {
                    self.add(name, *value, given, Origin::Specification);
                    self.handles.push(Handle::Parameter(name.clone(), given.reach));
                }
            }
        }
    }

    fn add_draws(&mut self, drawn: Vec<Drawn>) {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for Drawn { owner, .. } in &drawn {
            *counts.entry(owner.clone()).or_default() += 1;
        }
        let mut numbers: HashMap<String, usize> = HashMap::new();
        for Drawn { place, owner, distribution } in drawn {
            let number = numbers.entry(owner.clone()).or_default();
            *number += 1;
            let is_single = counts.get(&owner) == Some(&1);
            self.list.push(Source {
                name: if is_single { owner } else { format!("{owner} ({number})") },
                nominal: distribution.nominal,
                reach: distribution.reach,
                deviation: distribution.deviation / distribution.reach,
                kurtosis: distribution.kurtosis,
                origin: Origin::Netlist,
            });
            self.handles.push(Handle::Draw(place));
        }
    }

    /// The point without any change.
    pub(super) fn point(&self, condition: usize) -> Variation {
        self.points.get(&condition).map(|(point, _)| point.clone()).unwrap_or_default()
    }

    /// The point with one source at one of its ends.
    pub(super) fn moved(&self, source: usize, condition: usize, by: f64) -> Variation {
        let point = self.point(condition);
        match &self.handles[source] {
            Handle::Draw(place) => {
                let moved = vec![Moved { place: place.clone(), by }];
                Variation { centred: Some(Centred { moved }), ..point }
            }
            Handle::Part(name, reach) => point.scaled(name, by.mul_add(*reach, 1.0)),
            Handle::Parameter(name, reach) => {
                let values = self.points.get(&condition).map(|(_, values)| values);
                let value = values.and_then(|values| values.get(name)).copied().unwrap_or_default();
                let value = value * by.mul_add(*reach, 1.0);
                point.combined(&Variation::of_parameters(vec![(name.clone(), value)]))
            }
        }
    }
}
