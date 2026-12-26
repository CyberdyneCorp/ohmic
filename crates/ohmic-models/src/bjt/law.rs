//! The Gummel-Poon equations of one transistor at its temperature.

use ohmic_base::SimResult;

use super::card::{BjtCard, Drift, Junction, Layer};
use super::epilayer::LayerLaw;
use crate::dual::Dual;
use crate::junction::{Depletion, diffusion, exponential};
use crate::params::device_error;
use crate::physics::{
    Heating, InstanceTemperature, critical_voltage, require_potential, thermal_voltage,
};

/// Largest base-width modulation. Beyond it the denominator of `q1` would
/// reach zero, so `q1` continues along its tangent.
const LEAST_DENOMINATOR: f64 = 0.01;

/// Smallest `rbm` as a share of `rb`. With `rbm=0` and `irb` the base
/// resistance would otherwise reach zero, and its conductance infinity.
const LEAST_BASE_SHARE: f64 = 1e-6;

/// Area factors of emitter, base and collector.
#[derive(Clone, Copy, Debug)]
pub(super) struct Areas {
    pub(super) emitter: f64,
    pub(super) base: f64,
    pub(super) collector: f64,
}

/// A junction at the device temperature: saturation current and voltage scale.
#[derive(Clone, Copy, Debug)]
struct Element {
    saturation: f64,
    scale: f64,
}

impl Element {
    fn current<const N: usize>(self, v: Dual<N>) -> Dual<N> {
        diffusion(self.saturation, self.scale, v)
    }
}

/// Static and stored quantities at one bias, as functions of `vbe` and `vbc`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Core {
    /// Forward part of the transport current, collector to emitter.
    pub(super) forward: Dual<2>,
    /// Reverse part of the transport current, emitter to collector.
    pub(super) reverse: Dual<2>,
    /// Base current into the emitter.
    pub(super) base_emitter: Dual<2>,
    /// Base current into the collector.
    pub(super) base_collector: Dual<2>,
    /// Resistance between external and internal base.
    pub(super) base_resistance: Dual<2>,
    /// Charge between base and emitter.
    pub(super) charge_be: Dual<2>,
    /// Charge between internal base and collector.
    pub(super) charge_bc: Dual<2>,
}

/// The equations of a transistor at its temperature, for one unit of `m`.
#[derive(Clone, Copy, Debug)]
pub(super) struct BjtLaw {
    pub(super) thermal: f64,
    /// Critical voltages of the transistor and substrate junctions.
    pub(super) critical: f64,
    pub(super) substrate_critical: f64,
    pub(super) collector_conductance: f64,
    pub(super) emitter_conductance: f64,
    pub(super) epilayer: Option<LayerLaw>,
    /// Delay behind the excess phase, in seconds.
    pub(super) delay: f64,
    forward: Element,
    reverse: Element,
    leakage_be: Element,
    leakage_bc: Element,
    substrate: Element,
    forward_beta: f64,
    reverse_beta: f64,
    /// Reciprocals of Early voltages and knee currents.
    inverse_early: [f64; 2],
    inverse_knee: [f64; 2],
    knee_exponent: f64,
    base_resistance: f64,
    least_base_resistance: f64,
    half_resistance_current: f64,
    layer_be: Depletion,
    layer_bc: Depletion,
    layer_bx: Depletion,
    layer_substrate: Depletion,
    forward_transit: f64,
    reverse_transit: f64,
    transit_bias: f64,
    inverse_transit_voltage: f64,
    transit_current: f64,
}

impl BjtCard {
    /// The equations of an instance.
    pub(super) fn at(
        &self,
        name: &str,
        temperature: &InstanceTemperature,
        areas: Areas,
    ) -> SimResult<BjtLaw> {
        let heating = temperature.heating(name, self.tnom)?;
        let thermal = thermal_voltage(heating.actual);
        let (collector_area, substrate_area) = if self.vertical {
            (areas.base, areas.collector)
        } else {
            (areas.collector, areas.base)
        };
        let [forward, reverse] = self.transport_at(heating, areas.emitter, collector_area);
        let substrate_split = if self.split.is_some() { substrate_area } else { areas.emitter };
        let substrate = self.junction(heating, self.substrate, substrate_split, 1.0);
        let beta = self.beta_growth(heating);
        let beta_at = |beta_nominal: Drift| match beta_nominal.drifts() {
            true => beta_nominal.at(heating),
            false => beta_nominal.nominal * beta,
        };
        let layer_bc = self.layer(name, heating, self.layer_bc, collector_area)?;
        let base_resistance = self.base_resistance.at(heating);
        let least_base_resistance =
            self.least_base_resistance.at(heating).max(LEAST_BASE_SHARE * base_resistance);
        let outside = 1.0 - self.internal_fraction;
        let conductance = |resistance: Drift| match resistance.nominal > 0.0 {
            true => areas.emitter / resistance.at(heating),
            false => 0.0,
        };
        Ok(BjtLaw {
            thermal,
            critical: critical_voltage(thermal, forward.saturation),
            substrate_critical: match substrate.saturation > 0.0 {
                true => critical_voltage(thermal, substrate.saturation),
                false => f64::INFINITY,
            },
            collector_conductance: conductance(self.collector_resistance),
            emitter_conductance: conductance(self.emitter_resistance),
            epilayer: self.epilayer.map(|layer| layer.at(heating, areas.emitter)),
            delay: self.excess_phase.to_radians() * self.forward_transit.nominal,
            forward,
            reverse,
            leakage_be: self.junction(heating, self.leakage_be, areas.emitter, 1.0 / beta),
            leakage_bc: self.junction(heating, self.leakage_bc, collector_area, 1.0 / beta),
            substrate,
            forward_beta: beta_at(self.forward_beta),
            reverse_beta: beta_at(self.reverse_beta),
            inverse_early: [self.forward_early, self.reverse_early]
                .map(|voltage| inverse(voltage.at(heating))),
            inverse_knee: [self.forward_knee, self.reverse_knee]
                .map(|current| inverse(current.at(heating) * areas.emitter)),
            knee_exponent: self.knee_exponent,
            base_resistance: base_resistance / areas.emitter,
            least_base_resistance: least_base_resistance / areas.emitter,
            half_resistance_current: self.half_resistance_current.at(heating) * areas.emitter,
            layer_be: self.layer(name, heating, self.layer_be, areas.emitter)?,
            layer_bc: layer_bc.scaled(self.internal_fraction),
            layer_bx: layer_bc.scaled(outside),
            layer_substrate: self.layer_with_knee(
                name,
                heating,
                self.layer_substrate,
                substrate_area,
                // The capacitance is linear from zero volts upwards.
                0.0,
            )?,
            forward_transit: self.forward_transit.at(heating),
            reverse_transit: self.reverse_transit.at(heating),
            transit_bias: self.transit_bias,
            inverse_transit_voltage: inverse(self.transit_voltage),
            transit_current: self.transit_current.at(heating) * areas.emitter,
        })
    }

    /// Growth of the current gain, which leakage currents share inversely.
    fn beta_growth(&self, heating: Heating) -> f64 {
        match self.current_law {
            0 => heating.ratio().powf(self.beta_exponent),
            1 => 1.0 + self.beta_exponent * heating.rise(),
            _ => 1.0,
        }
    }

    /// A junction whose current follows the temperature law of the model.
    fn junction(&self, heating: Heating, junction: Junction, area: f64, factor: f64) -> Element {
        // The exponent uses the nominal emission coefficient, as in ngspice.
        let growth = self.growth(heating, junction.current, junction.emission.nominal);
        let emission = junction.emission.at(heating);
        Element {
            saturation: growth * factor * area,
            scale: emission * thermal_voltage(heating.actual),
        }
    }

    /// A saturation current at the device temperature, for one unit of area.
    fn growth(&self, heating: Heating, current: Drift, emission: f64) -> f64 {
        if self.current_law == 3 {
            return current.nominal.powf(heating.polynomial(current.first, current.second));
        }
        let log = heating.saturation_log(self.energy, self.saturation_exponent);
        current.nominal * (log / emission).exp()
    }

    /// The forward and reverse transport junctions.
    fn transport_at(&self, heating: Heating, emitter: f64, collector: f64) -> [Element; 2] {
        let vt = thermal_voltage(heating.actual);
        let emission = [self.transport.emission, self.reverse_emission];
        let currents = match self.split {
            None => [self.growth(heating, self.transport.current, 1.0); 2],
            Some(split) => std::array::from_fn(|side| {
                let current = Drift { nominal: split[side], ..self.transport.current };
                self.growth(heating, current, emission[side].nominal)
            }),
        };
        let areas = [emitter, collector];
        std::array::from_fn(|side| Element {
            saturation: currents[side] * areas[side],
            scale: emission[side].at(heating) * vt,
        })
    }

    fn layer(&self, name: &str, heating: Heating, layer: Layer, area: f64) -> SimResult<Depletion> {
        self.layer_with_knee(name, heating, layer, area, self.knee)
    }

    fn layer_with_knee(
        &self,
        name: &str,
        heating: Heating,
        layer: Layer,
        area: f64,
        knee: f64,
    ) -> SimResult<Depletion> {
        let grading = layer.grading.at(heating);
        if !(0.0..1.0).contains(&grading) {
            let message = format!("a grading coefficient is {grading} at the device temperature");
            return Err(device_error(name, message));
        }
        let (capacitance, potential) = if self.capacitance_law == 0 {
            (
                heating.capacitance(layer.capacitance, layer.potential, grading),
                heating.potential(layer.potential),
            )
        } else {
            (
                layer.capacitance * heating.polynomial(layer.capacitance_drift, 0.0),
                layer.potential - layer.potential_drift * heating.rise(),
            )
        };
        let potential = require_potential(name, "a junction potential", potential)?;
        Ok(Depletion::new(capacitance * area, potential, grading, knee))
    }
}

/// The reciprocal, or zero for an effect that is switched off by zero.
fn inverse(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { 1.0 / value }
}

impl BjtLaw {
    /// Everything that depends on the internal voltages. The charges are zero
    /// if they are not wanted.
    pub(super) fn core(&self, [vbe, vbc]: [f64; 2], gmin: f64, with_charges: bool) -> Core {
        let [vbe, vbc] = Dual::variables([vbe, vbc]);
        let (ideal_be, ideal_bc) = (self.forward.current(vbe), self.reverse.current(vbc));
        let base_charge = self.base_charge(vbe, vbc, ideal_be, ideal_bc);
        let base_emitter =
            ideal_be * (1.0 / self.forward_beta) + self.leakage_be.current(vbe) + vbe * gmin;
        let base_collector =
            ideal_bc * (1.0 / self.reverse_beta) + self.leakage_bc.current(vbc) + vbc * gmin;
        let forward = ideal_be / base_charge;
        let [charge_be, charge_bc] = if with_charges {
            let stored = self.transit_time(ideal_be, vbc) * forward;
            [
                stored + self.layer_be.charge(vbe),
                ideal_bc * self.reverse_transit + self.layer_bc.charge(vbc),
            ]
        } else {
            [Dual::constant(0.0); 2]
        };
        Core {
            forward,
            reverse: ideal_bc / base_charge,
            base_emitter,
            base_collector,
            base_resistance: self.base_resistance_at(base_charge, base_emitter + base_collector),
            charge_be,
            charge_bc,
        }
    }

    /// Normalised majority charge in the base, `qb`.
    fn base_charge(
        &self,
        vbe: Dual<2>,
        vbc: Dual<2>,
        ideal_be: Dual<2>,
        ideal_bc: Dual<2>,
    ) -> Dual<2> {
        let [forward_early, reverse_early] = self.inverse_early;
        let [forward_knee, reverse_knee] = self.inverse_knee;
        let width = vbc * -forward_early - vbe * reverse_early + 1.0;
        let early = if width.value > LEAST_DENOMINATOR {
            Dual::constant(1.0) / width
        } else {
            (width * (-1.0 / LEAST_DENOMINATOR) + 2.0) * (1.0 / LEAST_DENOMINATOR)
        };
        if forward_knee == 0.0 && reverse_knee == 0.0 {
            return early;
        }
        let injection = (ideal_be * forward_knee + ideal_bc * reverse_knee) * 4.0 + 1.0;
        // Reverse saturation currents above a quarter of the knee would drive this below zero.
        let root = if injection.value > f64::EPSILON {
            injection.powf(self.knee_exponent)
        } else {
            Dual::constant(0.0)
        };
        early * (root + 1.0) * 0.5
    }

    /// Forward transit time, which grows with current and falls with reverse `vbc`.
    fn transit_time(&self, ideal_be: Dual<2>, vbc: Dual<2>) -> Dual<2> {
        let base = Dual::constant(self.forward_transit);
        if self.transit_bias == 0.0 || ideal_be.value <= 0.0 {
            return base;
        }
        let mut growth = Dual::constant(self.transit_bias);
        if self.inverse_transit_voltage != 0.0 {
            growth = growth * exponential(vbc * self.inverse_transit_voltage);
        }
        if self.transit_current != 0.0 {
            let saturation = ideal_be / (ideal_be + self.transit_current);
            growth = growth * saturation * saturation;
        }
        (growth + 1.0) * self.forward_transit
    }

    /// Base resistance, which falls as the base fills with charge or, when
    /// `irb` is given, as the base current crowds at the emitter edge.
    fn base_resistance_at(&self, base_charge: Dual<2>, base_current: Dual<2>) -> Dual<2> {
        let least = self.least_base_resistance;
        let variable = self.base_resistance - least;
        if self.half_resistance_current == 0.0 {
            return Dual::constant(variable) / base_charge + least;
        }
        let ratio = base_current * (1.0 / self.half_resistance_current);
        let (fraction, slope) = crowding(ratio.value);
        ratio.chain(fraction * variable + least, slope * variable)
    }

    /// Charge between the external base and the collector.
    pub(super) fn external_charge(&self, vbx: f64) -> Dual<1> {
        self.layer_bx.charge(Dual::variables([vbx])[0])
    }

    /// Current and charge of the substrate junction.
    pub(super) fn substrate(&self, volts: f64, gmin: f64) -> (Dual<1>, Dual<1>) {
        let [v] = Dual::variables([volts]);
        (self.substrate.current(v) + v * gmin, self.layer_substrate.charge(v))
    }
}

/// Fraction of the variable base resistance left at a base current of `ratio`
/// times `irb`, and its derivative. Published as
/// `3 (tan z - z) / (z tan² z)` with `z` from the approximation below.
fn crowding(ratio: f64) -> (f64, f64) {
    /// Below this `z²` the published form loses digits and its series is exact.
    const SERIES: f64 = 1e-3;
    // Base current out of the device leaves the resistance at its largest.
    // Far above `irb` the fraction is zero to within rounding.
    if !(0.0..1e12).contains(&ratio) {
        return (if ratio < 0.0 { 1.0 } else { 0.0 }, 0.0);
    }
    let [x] = Dual::variables([ratio]);
    let root = (x * 14.59025 + 1.0).sqrt() + 1.0;
    // z = (sqrt(1 + 14.59025 x) - 1) / (2.4317 sqrt x), squared and without cancellation.
    let square = x * (14.59025f64 / 2.4317).powi(2) / (root * root);
    let fraction = if square.value < SERIES {
        square * (square * (-12.0 / 315.0) - 4.0 / 15.0) + 1.0
    } else {
        let z = square.sqrt();
        let tangent = z.value.tan();
        let t = z.chain(tangent, 1.0 + tangent * tangent);
        (t - z) * 3.0 / (z * t * t)
    };
    (fraction.value, fraction.slope[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_resistance_halves_at_irb() {
        assert!((crowding(1e-9).0 - 1.0).abs() < 1e-6);
        assert!((crowding(1.0).0 - 0.5).abs() < 0.01, "{}", crowding(1.0).0);
        assert!(crowding(1e6).0 < 0.01);
        assert_eq!((crowding(0.0).0, crowding(-1.0).0, crowding(1e30).0), (1.0, 1.0, 0.0));
        // The series and the closed form meet.
        let edge = 1e-3 * 4.0 * (2.4317f64 / 14.59025).powi(2);
        let (below, above) = (crowding(edge * 0.99), crowding(edge * 1.01));
        assert!((below.0 + (below.1 + above.1) / 2.0 * 0.02 * edge - above.0).abs() < 1e-9);
        let mut last = f64::INFINITY;
        for exponent in -10..10 {
            let (fraction, slope) = crowding(10f64.powi(exponent));
            assert!(fraction <= last && slope <= 0.0 && fraction.is_finite(), "10^{exponent}");
            last = fraction;
        }
    }
}
