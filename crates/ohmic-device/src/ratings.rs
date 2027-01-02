//! What devices stand, and whether they are asked for more.

use std::sync::Arc;

use ohmic_base::Unknown;

use crate::area::{Area, Stay, Stress};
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
    /// The share of every limit that a device may use, if a table of all of them is wanted.
    pub report: Option<f64>,
    /// The devices of that table, those without limits included.
    pub devices: Vec<String>,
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
#[derive(Clone, Debug, PartialEq)]
pub enum Rated {
    /// The voltage between two terminals, in either direction.
    Voltage([Unknown; 2]),
    /// The same in the direction from the first to the second only.
    Forward([Unknown; 2]),
    /// A current over this many devices in parallel, in either direction.
    Current(Flow, f64),
    /// The same in its own direction only.
    OneWay(Flow, f64),
    /// The power that turns into heat, over this many devices in parallel.
    Power {
        /// How many devices in parallel share it.
        copies: f64,
        /// How it falls with the temperature.
        derating: Option<Derating>,
        /// The resistances between terminals and device, which its own power leaves out.
        leads: Option<Leads>,
    },
    /// The temperature, whose limit is in degrees Celsius.
    Temperature(Warmth),
    /// The voltage between two terminals together with a current.
    Area {
        /// The terminals.
        ends: [Unknown; 2],
        /// The current.
        current: Flow,
        /// How many devices in parallel share it.
        copies: f64,
        /// Whether only a voltage from the first to the second terminal counts.
        is_forward: bool,
        /// The curves.
        area: Arc<Area>,
    },
}

/// The resistances in series with a device. With them its power is the voltage between two
/// terminals times the current from the first to the second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leads {
    /// The terminals.
    pub ends: [Unknown; 2],
    /// The current.
    pub current: Flow,
}

/// A current at a terminal, from the results that a device has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flow {
    /// The current, as the device reports it.
    pub name: &'static str,
    /// A current in the other direction beside it, such as that of a body diode.
    pub reverse: Option<&'static str>,
}

impl Flow {
    /// The value, where `query` asks the device.
    fn value(self, query: impl Fn(&str) -> Option<f64>) -> Option<f64> {
        Some(query(self.name)? - self.reverse.map_or(Some(0.0), query)?)
    }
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

/// What was seen of the ratings so far in one analysis.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    /// For each limit.
    seen: Vec<Seen>,
}

#[derive(Clone, Debug, Default)]
struct Seen {
    /// How often it was reported.
    count: usize,
    highest: Option<(Stress, f64)>,
    /// The same in pulses beyond the curve for a steady state.
    highest_pulse: Option<(Stress, f64)>,
    stay: Stay,
}

impl Watch {
    /// The highest stress of the limit with this number, and the time or the value of a sweep
    /// at which it was first there.
    #[must_use]
    pub fn highest(&self, limit: usize) -> Option<(Stress, f64)> {
        self.seen.get(limit)?.highest
    }

    /// The same for a safe operating area in pulses, whose currents [`highest`](Self::highest)
    /// leaves out. On its way to each of them a device comes close to the curve for a steady state.
    #[must_use]
    pub fn highest_pulse(&self, limit: usize) -> Option<(Stress, f64)> {
        self.seen.get(limit)?.highest_pulse
    }

    /// Whether nothing was seen yet.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

impl Rating {
    /// The value and the limit at a solution, and those of a pulse beyond a safe operating area.
    fn compare(
        &self,
        circuit: &Circuit,
        cx: &EvalContext<'_>,
        stay: &mut Stay,
        allowed: f64,
    ) -> Option<(Stress, Option<Stress>)> {
        let query =
            |name: &str| circuit.batches.iter().find_map(|it| it.query(&self.device, name, cx));
        let stress = match &self.quantity {
            Rated::Voltage([a, b]) => Stress::new(cx.across(*a, *b), self.limit, "V"),
            Rated::Forward([a, b]) => Stress::new(cx.across(*a, *b).max(0.0), self.limit, "V"),
            Rated::Current(flow, copies) => {
                Stress::new(flow.value(query)? / copies, self.limit, "A")
            }
            Rated::OneWay(flow, copies) => {
                Stress::new(flow.value(query)?.max(0.0) / copies, self.limit, "A")
            }
            Rated::Power { copies, derating, leads } => {
                let limit = derating.map_or(self.limit, |derating| {
                    let excess = derating.warmth.kelvin(circuit, cx) - derating.nominal;
                    let loss = excess / derating.resistance;
                    (self.limit - loss).clamp(0.0, self.limit)
                });
                // The device turns its signs if it is of the other type. While charges flow through
                // the resistances, the device itself can have more.
                let whole = leads.map_or(Some(0.0), |leads| {
                    Some(cx.across(leads.ends[0], leads.ends[1]) * leads.current.value(query)?)
                });
                Stress::new(query("p")?.max(whole?.abs()) / copies, limit, "W")
            }
            Rated::Temperature(warmth) => {
                let celsius = warmth.kelvin(circuit, cx) - CELSIUS;
                // Cold is no stress.
                Stress { value: celsius, ..Stress::new(celsius.max(0.0), self.limit, "°C") }
            }
            Rated::Area { ends: [a, b], current, copies, is_forward, area } => {
                let amperes = current.value(query)? / copies;
                let volts = cx.across(*a, *b);
                let blocks = *is_forward && volts <= 0.0;
                let point = if blocks { [0.0; 2] } else { [volts.abs(), amperes.abs()] };
                return Some(stay.judge(area, point, cx.transient.then_some(cx.time), allowed));
            }
        };
        Some((stress, None))
    }
}

/// Keeps the first of the highest stresses.
fn note(highest: &mut Option<(Stress, f64)>, stress: Stress, place: f64) {
    if highest.is_none_or(|(highest, _)| stress.share > highest.share) {
        *highest = Some((stress, place));
    }
}

impl Ratings {
    /// Compares every limit with a solution and adds what is exceeded to `out`. `place` is the
    /// time or the value of a sweep.
    pub fn check(
        &self,
        circuit: &Circuit,
        cx: &EvalContext<'_>,
        place: f64,
        watch: &mut Watch,
        out: &mut Vec<Remark>,
    ) {
        if watch.is_empty() {
            watch.seen.resize(self.limits.len(), Seen::default());
            if cx.transient && cx.time > 0.0 {
                // With `uic` nothing is known of the time before the first step.
                watch.seen.iter_mut().for_each(|seen| seen.stay.begin_at(0.0));
            }
        }
        for (rating, seen) in self.limits.iter().zip(&mut watch.seen) {
            if seen.count == self.most && self.report.is_none() {
                continue;
            }
            let allowed = self.report.unwrap_or(1.0);
            let found = rating.compare(circuit, cx, &mut seen.stay, allowed);
            let Some((stress, pulse)) = found else { continue };
            note(&mut seen.highest, stress, place);
            if let Some(pulse) = pulse {
                note(&mut seen.highest_pulse, pulse, place);
            }
            let stress = pulse.filter(|pulse| pulse.share > stress.share).unwrap_or(stress);
            // Written this way, a value that is not a number exceeds nothing.
            if stress.share > 1.0 && seen.count < self.most {
                seen.count += 1;
                out.push(rating.remark(&stress, cx, seen.count == self.most));
            }
        }
    }
}

impl Rating {
    fn remark(&self, stress: &Stress, cx: &EvalContext<'_>, is_last: bool) -> Remark {
        let Stress { value, limit, unit, .. } = stress;
        let model = self.model.as_ref().map_or(String::new(), |name| format!(" of `{name}`"));
        let time = if cx.transient { format!(" at {:.6e} s", cx.time) } else { String::new() };
        let last = if is_last { "; no more follow in this analysis" } else { "" };
        let parameter = &self.parameter;
        let message = format!(
            "{value:.4e} {unit} exceed the rating `{parameter}`{model}, {limit:.4e} {unit}{time}{last}"
        );
        Remark { instance: self.device.clone(), kind: RemarkKind::Warning(message) }
    }
}
