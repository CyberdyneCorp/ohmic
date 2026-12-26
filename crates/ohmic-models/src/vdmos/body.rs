//! The body diode: a junction from source to drain with its own lead resistance.

use ohmic_base::SimResult;

use super::temperature::Warmth;
use crate::dual::Dual;
use crate::junction::{Depletion, diffusion, exponential};
use crate::limit;
use crate::params::Reader;
use crate::physics::{Heating, critical_voltage, require_potential};

/// Least built-in potential in volts. Self-heating can take the junction to
/// temperatures where the law for it falls below zero.
const LEAST_POTENTIAL: f64 = 1e-3;

/// Parameters of the body diode.
#[derive(Debug)]
pub(super) struct Body {
    saturation: f64,
    emission: f64,
    energy: f64,
    exponent: f64,
    breakdown: Option<f64>,
    breakdown_current: f64,
    breakdown_emission: f64,
    capacitance: f64,
    potential: f64,
    /// The depletion layer of one farad and one volt.
    layer: Depletion,
    grading: f64,
    transit: f64,
    /// The part of the transit time by which the stored charge lags (`vp`).
    lag: f64,
}

impl Body {
    pub(super) fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let grading = r.fraction(&["m"], 0.5)?;
        // Some cards write the breakdown voltage as a negative number.
        let breakdown = r.number(&["bv"])?.map(f64::abs).filter(|&voltage| voltage > 0.0);
        Ok(Self {
            saturation: r.positive(&["is"], 1e-14)?,
            emission: r.positive(&["n"], 1.0)?,
            energy: r.or(&["eg"], 1.11)?,
            exponent: r.or(&["xti"], 3.0)?,
            breakdown,
            breakdown_current: r.positive(&["ibv"], 1e-10)?,
            breakdown_emission: r.positive(&["nbv"], 1.0)?,
            capacitance: r.magnitude(&["cjo"], 0.5e-9)?,
            potential: r.positive(&["vj"], 0.8)?,
            layer: Depletion::new(1.0, 1.0, grading, r.fraction(&["fc"], 0.5)?),
            grading,
            transit: r.magnitude(&["tt"], 0.0)?,
            lag: r.magnitude(&["vp"], 0.0)?,
        })
    }

    /// Whether the diffusion charge follows the current with a delay, so that
    /// it needs an unknown of its own.
    pub(super) fn is_soft(&self) -> bool {
        self.lag > 0.0 && self.transit > 0.0
    }

    /// Fails when the junction has no built-in potential at the temperature of
    /// the circuit.
    pub(super) fn check(&self, name: &str, heating: Heating) -> SimResult<()> {
        let potential = heating.potential(self.potential);
        require_potential(name, "the potential of the body diode", potential).map(|_| ())
    }

    /// The equations of `size` diodes in parallel.
    pub(super) fn at(&self, warmth: Warmth, size: f64) -> BodyLaw {
        let vt = warmth.thermal_voltage();
        let growth = warmth.saturation_log(self.energy, self.exponent) / self.emission;
        let potential = warmth.potential(self.potential);
        let scale = vt * self.emission;
        let saturation = growth.exp() * self.saturation;
        let breakdown = self.breakdown.map(|voltage| {
            let scale = vt * self.breakdown_emission;
            // The knee is where the exponential must start so that `ibv` flows
            // at `bv`. A current below the saturation current leaves it there.
            let decades = -growth + (self.breakdown_current / self.saturation).ln();
            let shift = if decades.value > 0.0 { scale * decades } else { Dual::constant(0.0) };
            let knee = -shift + voltage;
            (if knee.value > 0.0 { knee } else { Dual::constant(0.0) }, scale)
        });
        BodyLaw {
            saturation: saturation * size,
            scale,
            critical: critical_voltage(scale.value, saturation.value * size),
            breakdown,
            potential: if potential.value > LEAST_POTENTIAL {
                potential
            } else {
                Dual::constant(LEAST_POTENTIAL)
            },
            capacitance: warmth.capacitance(self.potential, self.grading)
                * (self.capacitance * size),
            layer: self.layer,
            transit: self.transit,
            lag: self.lag,
        }
    }
}

/// The body diode at its temperature and size. Every slope is by the control
/// that stands for the temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct BodyLaw {
    saturation: Dual<1>,
    scale: Dual<1>,
    /// Critical voltage for limiting.
    critical: f64,
    /// Knee and slope of the avalanche.
    breakdown: Option<(Dual<1>, Dual<1>)>,
    potential: Dual<1>,
    capacitance: Dual<1>,
    layer: Depletion,
    pub(super) transit: f64,
    pub(super) lag: f64,
}

impl BodyLaw {
    /// Current from source to drain by the junction voltage and the temperature.
    pub(super) fn current(&self, volts: f64) -> Dual<2> {
        let v = junction_voltage(volts);
        let ideal = diffusion(1.0, 1.0, v / by_temperature(self.scale));
        let current = match self.breakdown {
            Some((knee, scale)) if volts < -knee.value => {
                let past = -(v + by_temperature(knee)) / by_temperature(scale);
                ideal - (exponential(past) - 1.0)
            }
            _ => ideal,
        };
        current * by_temperature(self.saturation)
    }

    /// Charge of the depletion layer.
    pub(super) fn depletion(&self, volts: f64) -> Dual<2> {
        let potential = by_temperature(self.potential);
        self.layer.charge(junction_voltage(volts) / potential)
            * by_temperature(self.capacitance)
            * potential
    }

    /// Limits a step of the junction voltage.
    pub(super) fn limit(&self, new: f64, old: f64) -> f64 {
        let breakdown = self.breakdown.map(|(knee, scale)| (knee.value, scale.value));
        limit::diode(new, old, self.scale.value, self.critical, breakdown)
    }
}

/// The voltage of the junction as the first of two variables, of which the
/// second is the temperature.
pub(super) fn junction_voltage(volts: f64) -> Dual<2> {
    Dual { value: volts, slope: [1.0, 0.0] }
}

fn by_temperature(quantity: Dual<1>) -> Dual<2> {
    quantity.lift([1])
}
