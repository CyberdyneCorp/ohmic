//! Quasi-saturation: the epitaxial layer between the collector and its junction.
//!
//! The layer is a resistance that shrinks when the junction floods it with
//! charge, and whose current saturates with the drift velocity. The model is that
//! of G. M. Kull and others, "A Unified Circuit Model for Bipolar Transistors
//! Including Quasi-Saturation Effects", IEEE Transactions on Electron Devices 32,
//! 1985, in the form that the `PSpice` Reference Guide prints.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{EvalContext, Layout, ModelCard, Stamps};

use crate::dual::Dual;
use crate::junction::exponential;
use crate::limit;
use crate::params::Reader;
use crate::physics::{Heating, thermal_voltage};
use crate::stamp::{Controls, Flow};

/// Parameters that count only together with `rco`.
const OF_THE_LAYER: [&str; 7] = ["vo", "gamma", "qco", "quasimod", "vg", "cn", "d"];
/// Those among them that count only with `quasimod=1`.
const OF_TEMPERATURE: [&str; 3] = ["vg", "cn", "d"];

/// Why a parameter of the layer has no effect on this card.
pub(crate) fn why_ignored(card: &ModelCard, name: &str) -> Option<&'static str> {
    let is_zero = |name: &str| card.params.number(name).unwrap_or(0.0) == 0.0;
    if OF_THE_LAYER.contains(&name) && is_zero("rco") {
        return Some("quasi-saturation needs the resistance `rco`");
    }
    (OF_TEMPERATURE.contains(&name) && is_zero("quasimod"))
        .then_some("quasi-saturation follows the temperature only with `quasimod=1`")
}

/// How the layer follows the temperature with `quasimod=1`.
#[derive(Clone, Copy, Debug)]
struct Drift {
    /// Band gap in volts.
    gap: f64,
    /// Exponents of the mobility and of the drift velocity.
    mobility: f64,
    velocity: f64,
}

/// The parameters of the layer.
#[derive(Clone, Copy, Debug)]
pub(super) struct LayerCard {
    resistance: f64,
    knee_voltage: f64,
    doping: f64,
    charge: f64,
    drift: Option<Drift>,
}

impl LayerCard {
    /// Reads the layer of a card that has one. `polarity` is 1 for npn.
    pub(super) fn read(r: &mut Reader<'_>, polarity: f64) -> SimResult<Option<Self>> {
        // The defaults for npn, and those for pnp transistors.
        let [mobility, velocity] = if polarity > 0.0 { [2.42, 0.87] } else { [2.2, 0.52] };
        let resistance = r.magnitude(&["rco"], 0.0)?;
        let drift = Drift {
            gap: r.or(&["vg"], 1.206)?,
            mobility: r.or(&["cn"], mobility)?,
            velocity: r.or(&["d"], velocity)?,
        };
        let layer = Self {
            resistance,
            knee_voltage: r.positive(&["vo"], 10.0)?,
            doping: r.magnitude(&["gamma"], 1e-11)?,
            charge: r.magnitude(&["qco"], 0.0)?,
            drift: (r.choice(&["quasimod"], &[0, 1])? == 1).then_some(drift),
        };
        Ok((resistance > 0.0).then_some(layer))
    }

    /// The equations at the temperature of the device.
    pub(super) fn at(&self, heating: Heating, area: f64) -> LayerLaw {
        let thermal = thermal_voltage(heating.actual);
        let [resistance, knee, doping] = self.drift.map_or([1.0; 3], |drift| {
            let growth = heating.saturation_log(drift.gap, 3.0).exp();
            let power = |exponent| heating.ratio().powf(exponent);
            [power(drift.mobility), power(drift.mobility - drift.velocity), growth]
        });
        LayerLaw {
            thermal,
            conductance: area / (self.resistance * resistance),
            knee_voltage: self.knee_voltage * knee,
            doping: self.doping * doping,
            charge: self.charge * area,
        }
    }
}

/// The equations of the layer of one transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct LayerLaw {
    thermal: f64,
    /// Without charge from the junction, at a small voltage.
    conductance: f64,
    knee_voltage: f64,
    doping: f64,
    charge: f64,
}

impl LayerLaw {
    /// Carriers that the junction adds at an end of the layer, relative to its
    /// doping, where the base is `volts` above that end.
    fn carriers<const N: usize>(&self, volts: Dual<N>) -> Dual<N> {
        let injected = exponential(volts * (1.0 / self.thermal)) * self.doping;
        // `sqrt(1 + x) - 1` without cancellation.
        injected / ((injected + 1.0).sqrt() + 1.0)
    }

    /// Current towards the junction, from the voltages of the base above the
    /// junction and above the outer end.
    fn current(&self, [junction, outer]: [Dual<2>; 2]) -> Dual<2> {
        let [inside, outside] = [junction, outer].map(|volts| self.carriers(volts));
        let volts = junction - outer;
        let flooded = inside - outside - ((inside + 2.0) / (outside + 2.0)).ln();
        let size = if volts.value < 0.0 { -volts } else { volts };
        (flooded * self.thermal + volts) * self.conductance
            / (size * (1.0 / self.knee_voltage) + 1.0)
    }

    /// Charge between the base and one end of the layer.
    fn stored(&self, volts: f64) -> Dual<1> {
        let [volts] = Dual::variables([volts]);
        (self.carriers(volts) - 0.5 * self.doping) * self.charge
    }
}

/// Where the current and the charges of the layer flow.
#[derive(Clone, Debug)]
pub(super) struct Epilayer {
    /// Base above the junction, and above the outer end.
    controls: Controls<2>,
    current: Flow<2>,
    charges: [Flow<1>; 2],
}

impl Epilayer {
    /// Puts the layer between `outer` and `junction`, below the internal base.
    pub(super) fn new(
        layout: &mut dyn Layout,
        base: Unknown,
        junction: Unknown,
        outer: Unknown,
        polarity: f64,
    ) -> Self {
        let pairs = [[base, junction], [base, outer]];
        Self {
            controls: Controls::new(layout, pairs, polarity),
            current: Flow::new(layout, [outer, junction], &pairs),
            charges: pairs.map(|pair| Flow::storing(layout, pair, &[pair])),
        }
    }

    /// Voltage from the outer end to the junction, with the sign of an npn transistor.
    pub(super) fn across(&self, cx: &EvalContext<'_>) -> f64 {
        let [junction, outer] = self.controls.voltages(cx);
        junction - outer
    }

    /// Adds the current and the charges of `multiplier` transistors. `critical`
    /// is the critical voltage of the junction.
    pub(super) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        law: &LayerLaw,
        critical: f64,
        multiplier: f64,
    ) {
        let limit = |new: [f64; 2], old: [f64; 2]| {
            std::array::from_fn(|end| limit::junction(new[end], old[end], law.thermal, critical))
        };
        let bias = self.controls.bias(cx, out, [0.0; 2], |nodes| nodes, limit);
        let polarity = self.controls.polarity;
        let current = law.current(Dual::variables(bias.at)) * multiplier;
        self.current.current(out, polarity, current.linearised(&bias.offset));
        if cx.at_rest {
            return;
        }
        for (end, flow) in self.charges.iter().enumerate() {
            let charge = law.stored(bias.at[end]) * multiplier;
            flow.charge(out, polarity, charge.linearised(&[bias.offset[end]]));
        }
    }
}
