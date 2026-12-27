//! Parameters of the IGBT, and what they become at a temperature.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::law::IgbtLaw;
use crate::junction::Depletion;
use crate::params::{Reader, check_kind, device_error};
use crate::physics::{CELSIUS, CHARGE, Heating, thermal_voltage};

/// The type of the model card.
const KIND: &str = "nigbt";
/// Permittivity of silicon in farads per centimetre, as Hefner gives it.
const SILICON: f64 = 1.05e-12;
/// Built-in potential of both junctions in volts, which the model fixes.
pub(super) const BUILT_IN: f64 = 0.6;
/// Square centimetres in a square metre, and centimetres in a metre.
const AREA_UNIT: f64 = 1e4;
const LENGTH_UNIT: f64 = 1e2;
/// Where the depletion layer at the emitter stops following the square-root
/// law, as a share of the built-in potential. Hefner's formula ends at 1, but
/// the base charge is larger than that of the layer long before.
const EMITTER_FRACTION: f64 = 0.9;
/// The same for the layer between drain and source, which is forward biased
/// only while the device blocks in reverse.
const DRAIN_FRACTION: f64 = 0.5;
/// Widest base in diffusion lengths. No carrier crosses one that is far narrower.
const LONGEST_BASE: f64 = 300.0;

/// The five parameters that an element may give in place of its model.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Own {
    pub(super) area: Option<f64>,
    pub(super) base_width: Option<f64>,
    pub(super) overlap: Option<f64>,
    pub(super) gain: Option<f64>,
    pub(super) lifetime: Option<f64>,
}

impl Own {
    pub(super) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            area: reader.number(&["area"])?,
            base_width: reader.number(&["wb"])?,
            overlap: reader.number(&["agd"])?,
            gain: reader.number(&["kp"])?,
            lifetime: reader.number(&["tau"])?,
        })
    }

    /// The place of the parameter `name`.
    pub(super) fn place(&mut self, name: &str) -> Option<&mut Option<f64>> {
        match name {
            "area" => Some(&mut self.area),
            "wb" => Some(&mut self.base_width),
            "agd" => Some(&mut self.overlap),
            "kp" => Some(&mut self.gain),
            "tau" => Some(&mut self.lifetime),
            _ => None,
        }
    }
}

/// Parameters of a `.model` card of type `nigbt`, in the units of the guide.
#[derive(Debug)]
pub(crate) struct IgbtCard {
    /// `area`, `agd` in square metres and `wb` in metres.
    area: f64,
    overlap: f64,
    base_width: f64,
    /// `kp` and `kf`.
    gain: f64,
    triode: f64,
    lifetime: f64,
    /// `vt` and `theta`.
    threshold: f64,
    transverse: f64,
    /// `mun` and `mup` in cm²/Vs.
    mobility: [f64; 2],
    /// `nb` per cubic centimetre.
    doping: f64,
    /// `jsne` in amperes per square centimetre.
    emitter_saturation: f64,
    /// `cgs` and `coxd` in farads per square centimetre.
    gate_source: f64,
    oxide: f64,
    /// `vtd`.
    overlap_threshold: f64,
    /// `bvf` and `bvn`.
    uniformity: f64,
    exponent: f64,
    /// `tnom` in kelvin.
    pub(super) tnom: Option<f64>,
    /// `kfn` and `afn` of `LTspice`.
    pub(super) flicker: f64,
    pub(super) flicker_exponent: f64,
}

/// Why a parameter of the card has no effect.
pub(crate) fn why_ignored(name: &str) -> Option<&'static str> {
    (name == "subthres").then_some("there is no current below the threshold voltage")
}

impl IgbtCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &[KIND])?;
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        r.ignore(&["subthres"])?;
        let card = Self {
            area: r.positive(&["area"], 1e-5)?,
            overlap: r.positive(&["agd"], 5e-6)?,
            base_width: r.positive(&["wb"], 9e-5)?,
            gain: r.positive(&["kp"], 0.38)?,
            triode: r.positive(&["kf"], 1.0)?,
            lifetime: r.positive(&["tau"], 7.1e-6)?,
            threshold: r.or(&["vt"], 4.7)?,
            transverse: r.magnitude(&["theta"], 0.02)?,
            mobility: [r.positive(&["mun"], 1.5e3)?, r.positive(&["mup"], 4.5e2)?],
            doping: r.positive(&["nb"], 2e14)?,
            emitter_saturation: r.magnitude(&["jsne"], 6.5e-13)?,
            gate_source: r.magnitude(&["cgs"], 1.24e-8)?,
            oxide: r.positive(&["coxd"], 3.5e-8)?,
            overlap_threshold: r.or(&["vtd"], 1e-3)?,
            uniformity: r.positive(&["bvf"], 1.0)?,
            exponent: r.positive(&["bvn"], 4.0)?,
            tnom: r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS),
            flicker: r.magnitude(&["kfn"], 0.0)?,
            flicker_exponent: r.or(&["afn"], 1.0)?,
        };
        reader.finish(&[])?;
        Ok(card)
    }

    /// The value of an instance parameter that the element does not give.
    pub(super) fn default_of(&self, name: &str) -> Option<f64> {
        match name {
            "area" => Some(self.area),
            "wb" => Some(self.base_width),
            "agd" => Some(self.overlap),
            "kp" => Some(self.gain),
            "tau" => Some(self.lifetime),
            _ => None,
        }
    }

    /// The equations of an instance. `multiplier` devices lie in parallel.
    pub(super) fn at(
        &self,
        name: &str,
        own: &Own,
        heating: Heating,
        multiplier: f64,
    ) -> SimResult<IgbtLaw> {
        let given = |parameter: &str, own: Option<f64>, default: f64| {
            let value = own.unwrap_or(default);
            if value > 0.0 && value.is_finite() {
                return Ok(value);
            }
            Err(device_error(name, format!("`{parameter}` = {value} must be greater than zero")))
        };
        let area = given("area", own.area, self.area)? * AREA_UNIT;
        let overlap = given("agd", own.overlap, self.overlap)? * AREA_UNIT;
        let base_width = given("wb", own.base_width, self.base_width)? * LENGTH_UNIT;
        let gain = given("kp", own.gain, self.gain)?;
        let lifetime = given("tau", own.lifetime, self.lifetime)?;
        if overlap >= area {
            return Err(device_error(name, "`agd` must be smaller than `area`"));
        }
        let ratio = heating.ratio();
        let thermal = thermal_voltage(heating.actual);
        let intrinsic = intrinsic_density(heating.actual);
        if intrinsic >= self.doping {
            let message = "`nb` is below the intrinsic carrier density at the device temperature";
            return Err(device_error(name, message));
        }
        let [electrons, holes] = self.mobility.map(|value| value * ratio.powf(-2.5));
        let lifetime = lifetime * ratio.powf(1.5);
        let ambipolar = 2.0 * thermal * electrons * holes / (electrons + holes);
        let diffusion_length = (ambipolar * lifetime).sqrt();
        if base_width > LONGEST_BASE * diffusion_length {
            let message = format!("`tau` = {lifetime} s is too short for a base of this width");
            return Err(device_error(name, message));
        }
        let (area, overlap) = (area * multiplier, overlap * multiplier);
        let body = area - overlap;
        let charge_density = CHARGE * self.doping;
        // Width of a depletion layer without a voltage across it.
        let layer = (2.0 * SILICON * BUILT_IN / charge_density).sqrt();
        let emitter_saturation = self.emitter_saturation
            * area
            * ratio.sqrt()
            * (14_000.0 / heating.nominal - 14_000.0 / heating.actual).exp();
        Ok(IgbtLaw {
            thermal,
            threshold: self.threshold - 9e-3 * heating.rise(),
            gain: gain * multiplier * ratio.powf(-0.8),
            triode: self.triode,
            transverse: self.transverse,
            mobility_ratio: electrons / holes,
            hole_share: holes / electrons,
            transit: 4.0 * holes * thermal,
            lifetime,
            diffusion_length,
            density: (self.doping / intrinsic).powi(2).ln(),
            base_width,
            layer,
            base_charge: charge_density * area,
            conductance: charge_density * electrons * area,
            injection: 4.0 * (self.doping / intrinsic).powi(2) * emitter_saturation,
            generation: CHARGE * intrinsic * area / lifetime,
            breakdown: self.uniformity
                * 5.34e13
                * self.doping.powf(-0.75)
                * (heating.actual / 300.0).powf(0.35),
            exponent: self.exponent,
            emitter_layer: Depletion::new(SILICON * area / layer, BUILT_IN, 0.5, EMITTER_FRACTION),
            drain_layer: Depletion::new(SILICON * body / layer, BUILT_IN, 0.5, DRAIN_FRACTION),
            gate_source: self.gate_source * body,
            oxide: self.oxide * overlap,
            overlap_threshold: self.overlap_threshold,
            overlap_charge: charge_density * SILICON * overlap / self.oxide,
            overlap_voltage: charge_density * SILICON / (self.oxide * self.oxide),
        })
    }
}

/// Free carriers per cubic centimetre in pure silicon, by Hefner's formula.
fn intrinsic_density(kelvin: f64) -> f64 {
    3.88e16 * kelvin.powf(1.5) * (-7000.0 / kelvin).exp()
}

#[cfg(test)]
mod tests {
    use super::intrinsic_density;

    #[test]
    fn silicon_has_the_carriers_of_the_paper() {
        // Table III of Hefner and Diebolt: 1.45e10 at 25 °C, by another formula.
        assert!((intrinsic_density(298.15) / 1.45e10 - 1.0).abs() < 0.15);
    }
}
