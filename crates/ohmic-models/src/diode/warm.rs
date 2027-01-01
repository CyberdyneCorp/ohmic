//! `D` with a third node and `thermal`: a diode that heats itself.
//!
//! The voltage of the third node is how far the junction is above the
//! temperature of the element. The power of junction and series resistance
//! flows into it, and `rth0` and `cth0` lie from there to ground.
//!
//! The laws are those of the usual diode. Their slope by the temperature is a
//! difference between two temperatures close by; it only steers the iteration
//! and the small signals.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Stamps, Tunable,
};

use super::card::DiodeLaw;
use super::{Diode, DiodeCard};
use crate::dual::Dual;
use crate::limit;
use crate::params::device_error;
use crate::physics::{CELSIUS, thermal_voltage};
use crate::stamp::{Controls, Flow, NoiseList};
use crate::tune::Written;

/// Half the distance between the temperatures of a slope, in kelvin.
const STEP: f64 = 0.01;

/// Largest ratio of two temperatures from one iteration to the next.
const WARMING: f64 = 1.05;

/// How far the search for the range of the laws goes, in kelvin.
const RANGE: [f64; 2] = [50.0, 5000.0];

/// The steps of that search.
const SEARCH: f64 = 25.0;

/// How often the last step is halved, which finds the end to a millionth of a kelvin.
const HALVINGS: usize = 25;

/// A diode whose temperature is an unknown of the circuit.
#[derive(Clone, Debug)]
pub(crate) struct WarmDiode {
    /// The diode without its own heat. Its equations are not used.
    cold: Diode,
    warmth: Unknown,
    controls: Controls<2>,
    current: Flow<2>,
    charge: Flow<2>,
    heat: Flow<2>,
    leak: Flow<1>,
    lead: Option<Lead>,
    /// Temperatures between which the parameters of the card make sense.
    range: [f64; 2],
    /// The same for the depletion layers, which end earlier. Beyond that they stay as they are.
    range_of_layers: [f64; 2],
}

/// The series resistance.
#[derive(Clone, Debug)]
struct Lead {
    ends: [Unknown; 2],
    current: Flow<2>,
    heat: Flow<2>,
}

/// The equations at a temperature and at two beside it.
struct Laws {
    here: DiodeLaw,
    beside: Option<[DiodeLaw; 2]>,
}

impl Laws {
    /// A value and its slope by the temperature.
    fn follow(&self, value: impl Fn(&DiodeLaw) -> f64) -> Dual<1> {
        let slope = self
            .beside
            .as_ref()
            .map_or(0.0, |[below, above]| (value(above) - value(below)) / (2.0 * STEP));
        Dual { value: value(&self.here), slope: [slope] }
    }

    /// Current and charge of the junction by its voltage and the temperature.
    fn junction(&self, volts: f64, leak: f64) -> [Dual<2>; 2] {
        let at = |law: &DiodeLaw| {
            let [v] = Dual::variables([volts]);
            let current = law.current(v);
            [current + v * leak, law.charge(v, current)]
        };
        let here = at(&self.here);
        [0, 1].map(|index| {
            let by_warmth = self.follow(|law| at(law)[index].value).slope[0];
            Dual { value: here[index].value, slope: [here[index].slope[0], by_warmth] }
        })
    }
}

impl WarmDiode {
    /// Builds a diode with the terminals anode, cathode and temperature.
    pub(crate) fn new(
        spec: &ElementSpec,
        [anode, cathode, warmth]: [Unknown; 3],
        card: Written<DiodeCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let cold = Diode::new(spec, [anode, cathode], card, options, layout)?;
        layout.other_quantity(warmth);
        let rise = [warmth, Unknown::GROUND];
        let into = [Unknown::GROUND, warmth];
        let lead = cold.series.ends().map(|ends| Lead {
            ends,
            current: Flow::new(layout, ends, &[ends, rise]),
            heat: Flow::new(layout, into, &[ends, rise]),
        });
        let controls = [cold.junction, rise];
        let mut diode = Self {
            warmth,
            controls: Controls::new(layout, controls, 1.0),
            current: Flow::new(layout, cold.junction, &controls),
            charge: Flow::storing(layout, cold.junction, &controls),
            heat: Flow::new(layout, into, &controls),
            leak: Flow::storing(layout, rise, &[rise]),
            lead,
            range: [0.0; 2],
            range_of_layers: [0.0; 2],
            cold,
        };
        diode.refresh()?;
        Ok(diode)
    }

    /// Finds the ranges of temperatures around that of the element.
    fn refresh(&mut self) -> SimResult<()> {
        if self.cold.card.heat_resistance <= 0.0 {
            let message = "a diode with `thermal` needs `rth0` above zero in its model";
            return Err(device_error(&self.cold.name, message));
        }
        self.cold.refresh()?;
        let own = self.cold.temperature.kelvin();
        self.range_of_layers = range_around(own, |kelvin| self.law_with(own, kelvin).is_ok());
        self.range = range_around(own, |kelvin| self.law_at(kelvin).is_ok());
        Ok(())
    }

    fn law_at(&self, kelvin: f64) -> SimResult<DiodeLaw> {
        let [least, most] = self.range_of_layers;
        self.law_with(kelvin, kelvin.clamp(least, most))
    }

    /// The equations with the depletion layers at a temperature of their own.
    fn law_with(&self, kelvin: f64, layers: f64) -> SimResult<DiodeLaw> {
        let mut temperature = self.cold.temperature;
        temperature.set("temp", kelvin - CELSIUS);
        self.cold.card.with_layers_at(&self.cold.name, &temperature, layers, self.cold.size)
    }

    /// The equations when the junction is `rise` above the element.
    fn laws(&self, rise: f64) -> Laws {
        let [least, most] = self.range;
        let kelvin = self.cold.temperature.kelvin() + rise;
        let beside = |shift: f64| self.law_at(kelvin + shift).ok();
        let is_within = least < kelvin && kelvin < most;
        Laws {
            here: self.law_at(kelvin.clamp(least, most)).unwrap_or(self.cold.law),
            beside: is_within
                .then(|| beside(-STEP).zip(beside(STEP)).map(<[_; 2]>::from))
                .flatten(),
        }
    }

    /// Limits a step of voltage and temperature. The temperature waits until
    /// the voltage has settled, because before that it can stand for any power.
    fn limit(&self, [volts, rise]: [f64; 2], [old_volts, old_rise]: [f64; 2]) -> [f64; 2] {
        let law = self.laws(old_rise).here;
        let breakdown = law.breakdown.map(|breakdown| (breakdown.knee, breakdown.scale));
        let limited = limit::diode(volts, old_volts, law.scale, law.critical, breakdown);
        let own = self.cold.temperature.kelvin();
        let before = (own + old_rise).clamp(self.range[0], self.range[1]);
        let wanted = own + rise;
        let kelvin = wanted.clamp(before / WARMING, before * WARMING);
        let is_settled = (limited - old_volts).abs() < thermal_voltage(before);
        let rise = match (kelvin == wanted, is_settled) {
            (true, _) => rise,
            (false, true) => kelvin - own,
            (false, false) => old_rise,
        };
        [limited, rise]
    }

    /// The current of the series resistance and its power, if there is one.
    fn lead_at(&self, cx: &EvalContext<'_>, laws: &Laws, rise: f64) -> Option<[Dual<2>; 2]> {
        let [plus, minus] = self.lead.as_ref()?.ends;
        let [drop, _] = Dual::variables([cx.across(plus, minus), rise]);
        let current = drop * laws.follow(|law| law.series).lift([1]);
        Some([current, current * drop])
    }

    /// The power at the finished point.
    fn power(&self, cx: &EvalContext<'_>) -> f64 {
        let [volts, rise] = self.controls.voltages(cx);
        let laws = self.laws(rise);
        let [current, _] = laws.junction(volts, cx.gmin * self.cold.size.multiplier);
        let lead = self.lead_at(cx, &laws, rise).map_or(0.0, |[_, power]| power.value);
        current.value * volts + lead
    }
}

/// How far from `start` something holds in both directions.
fn range_around(start: f64, holds: impl Fn(f64) -> bool) -> [f64; 2] {
    let last = |step: f64| {
        let path = (1..).map(|count| start + step * f64::from(count));
        let within = path.take_while(|kelvin| (RANGE[0]..RANGE[1]).contains(kelvin));
        let mut last = start;
        for kelvin in within {
            if !holds(kelvin) {
                return nearest_end(last, kelvin, &holds);
            }
            last = kelvin;
        }
        last
    };
    [last(-SEARCH), last(SEARCH)]
}

/// The end of what holds at `inside` and no longer at `outside`, on the side where it holds.
fn nearest_end(mut inside: f64, mut outside: f64, holds: impl Fn(f64) -> bool) -> f64 {
    for _ in 0..HALVINGS {
        let middle = f64::midpoint(inside, outside);
        *(if holds(middle) { &mut inside } else { &mut outside }) = middle;
    }
    inside
}

impl DeviceModel for WarmDiode {
    fn name(&self) -> &str {
        &self.cold.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.cold.temperature.update(&self.cold.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let cold = &self.cold;
        let start = if cold.off { 0.0 } else { cold.initial.unwrap_or(cold.law.critical) };
        let bias = self.controls.bias(
            cx,
            out,
            [start, 0.0],
            |[volts, rise]| [cold.initial.unwrap_or(volts), rise],
            |new, old| self.limit(new, old),
        );
        let [volts, rise] = bias.at;
        let laws = self.laws(rise);
        let [current, charge] = laws.junction(volts, cx.gmin * cold.size.multiplier);
        let [across, _] = Dual::variables(bias.at);
        self.current.current(out, 1.0, current.linearised(&bias.offset));
        self.charge.charge(out, 1.0, charge.linearised(&bias.offset));
        self.heat.current(out, 1.0, (current * across).linearised(&bias.offset));
        if let (Some(lead), Some([current, power])) = (&self.lead, self.lead_at(cx, &laws, rise)) {
            let offset = [0.0, bias.offset[1]];
            lead.current.current(out, 1.0, current.linearised(&offset));
            lead.heat.current(out, 1.0, power.linearised(&offset));
        }
        let [rise] = Dual::variables([cx.at(self.warmth)]);
        self.leak.current(out, 1.0, rise * cold.card.heat_resistance.recip());
        self.leak.charge(out, 1.0, rise * cold.card.heat_capacitance);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let [volts, rise] = self.controls.voltages(cx);
        let laws = self.laws(rise);
        let current = laws.junction(volts, cx.gmin * self.cold.size.multiplier)[0].value;
        let mut temperature = self.cold.temperature;
        let [least, most] = self.range;
        temperature.set("temp", (temperature.kelvin() + rise).clamp(least, most) - CELSIUS);
        let thermal = temperature.thermal_noise() * laws.here.series;
        self.cold.noises(&mut NoiseList::new(&self.cold.name, out), current, thermal);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        if !next.cold.set_parameter(name, value)? {
            return Ok(false);
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        self.cold.tunables()
    }

    fn junction(&self) -> Option<(Unknown, f64)> {
        Some((self.warmth, 0.0))
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let [volts, rise] = self.controls.voltages(cx);
        let leak = cx.gmin * self.cold.size.multiplier;
        let [current, charge] = self.laws(rise).junction(volts, leak);
        match name {
            "id" | "i" | "c" => Some(current.value),
            "gd" => Some(current.slope[0]),
            "cd" => Some(charge.slope[0]),
            "charge" | "q" => Some(charge.value),
            "p" => Some(self.power(cx)),
            _ => self.cold.query(name, cx),
        }
    }
}
