//! What devices stand, and whether they are asked for more.

use std::sync::Arc;

use ohmic_base::Unknown;

use crate::{Circuit, EvalContext, Remark, RemarkKind};

/// 0 °C in kelvins.
const CELSIUS: f64 = 273.15;

/// The ratings of all devices whose models have some.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ratings {
    /// Each limit of each device.
    pub limits: Vec<Rating>,
    /// How often each of them is reported in one analysis.
    pub most: usize,
}

/// One limit of one device.
#[derive(Clone, Debug, PartialEq)]
pub struct Rating {
    /// The full name of the device.
    pub device: String,
    /// The name of its model, if the limit is there.
    pub model: Option<Arc<str>>,
    /// The parameter, such as `vds_max`.
    pub parameter: String,
    /// What is limited.
    pub quantity: Rated,
    /// Its largest magnitude.
    pub limit: f64,
}

/// What a rating limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rated {
    /// The voltage between two terminals, in either direction.
    Voltage([Unknown; 2]),
    /// The same in the direction from the first to the second only.
    Forward([Unknown; 2]),
    /// A current that the device reports by this name, over this many devices in parallel.
    Current(&'static str, f64),
    /// The power that turns into heat, over this many devices in parallel.
    Power(f64, Option<Derating>),
    /// The temperature, whose limit is in degrees Celsius.
    Temperature(Warmth),
}

/// How much less power a hot device stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Derating {
    /// Kelvins per watt between the junction and its surroundings.
    pub resistance: f64,
    /// The temperature up to which the full power holds, in kelvins.
    pub nominal: f64,
    /// How hot it is.
    pub warmth: Warmth,
}

/// What the temperature of a device follows from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Warmth {
    /// Its own temperature, if it has one, in kelvins.
    pub own: Option<f64>,
    /// How much warmer it is than the circuit, in kelvins.
    pub rise: f64,
    /// The node whose voltage is what its power adds. Ground if that is not simulated.
    pub node: Unknown,
}

impl Warmth {
    /// The temperature in kelvins.
    fn kelvin(&self, circuit: &Circuit, cx: &EvalContext<'_>) -> f64 {
        let cold = self.own.unwrap_or(circuit.options.temperature + self.rise);
        cold + cx.across(self.node, Unknown::GROUND)
    }
}

impl Rating {
    /// The value and the limit at a solution, and the unit.
    fn compare(&self, circuit: &Circuit, cx: &EvalContext<'_>) -> Option<(f64, f64, &'static str)> {
        let query = |name| circuit.batches.iter().find_map(|it| it.query(&self.device, name, cx));
        Some(match self.quantity {
            Rated::Voltage([a, b]) => (cx.across(a, b), self.limit, "V"),
            Rated::Forward([a, b]) => (cx.across(a, b).max(0.0), self.limit, "V"),
            Rated::Current(name, copies) => (query(name)? / copies, self.limit, "A"),
            Rated::Power(copies, derating) => {
                let limit = derating.map_or(self.limit, |derating| {
                    let excess = derating.warmth.kelvin(circuit, cx) - derating.nominal;
                    let loss = excess / derating.resistance;
                    (self.limit - loss).clamp(0.0, self.limit)
                });
                (query("p")? / copies, limit, "W")
            }
            Rated::Temperature(warmth) => (warmth.kelvin(circuit, cx) - CELSIUS, self.limit, "°C"),
        })
    }
}

impl Ratings {
    /// Adds what is exceeded at a solution. `counts` has how often each limit was reported.
    pub fn check(
        &self,
        circuit: &Circuit,
        cx: &EvalContext<'_>,
        counts: &mut Vec<usize>,
        out: &mut Vec<Remark>,
    ) {
        counts.resize(self.limits.len(), 0);
        for (rating, count) in self.limits.iter().zip(counts) {
            if *count == self.most {
                continue;
            }
            let Some((value, limit, unit)) = rating.compare(circuit, cx) else { continue };
            let is_exceeded = match rating.quantity {
                Rated::Temperature(_) => value > limit,
                _ => value.abs() > limit,
            };
            if !is_exceeded {
                continue;
            }
            *count += 1;
            let model = rating.model.as_ref().map_or(String::new(), |name| format!(" of `{name}`"));
            let time = if cx.transient { format!(" at {:.6e} s", cx.time) } else { String::new() };
            let last = if *count == self.most { "; no more follow in this analysis" } else { "" };
            let message = format!(
                "{value:.4e} {unit} exceed the rating `{}`{model}, {limit:.4e} {unit}{time}{last}",
                rating.parameter
            );
            let kind = RemarkKind::Warning(message);
            out.push(Remark { instance: rating.device.clone(), kind });
        }
    }
}
