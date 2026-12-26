//! Parameters of the MOS transistor and what they mean at a temperature.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::charge::GateOxide;
use super::law::MosLaw;
use crate::channel_noise::ChannelNoise;
use crate::junction::Depletion;
use crate::params::{Reader, check_kind, device_error};
use crate::physics::{
    CELSIUS, CHARGE, Heating, InstanceTemperature, OXIDE_PERMITTIVITY, VACUUM_PERMITTIVITY,
    band_gap, critical_voltage, require_potential, thermal_voltage,
};

/// Intrinsic carrier density of silicon at 27 °C, per cubic metre.
const INTRINSIC: f64 = 1.45e16;
/// Relative permittivity of silicon.
const SILICON: f64 = 11.7;
/// Electron affinity of silicon, and work function of aluminium, in volts.
const AFFINITY: f64 = 3.25;
const ALUMINIUM: f64 = 3.2;
/// Oxide thickness that flicker noise assumes when `tox` is not given.
const NOISE_OXIDE: f64 = 1e-7;

/// The levels whose models are in another crate, for messages.
const OTHER_LEVELS: &str = "8 or 49 for BSIM3, or 14 or 54 for BSIM4";

/// Geometry of an instance, in metres and square metres.
#[derive(Clone, Copy, Debug)]
pub(super) struct Geometry {
    pub(super) width: f64,
    pub(super) length: f64,
    pub(super) drain_area: f64,
    pub(super) source_area: f64,
    pub(super) drain_perimeter: f64,
    pub(super) source_perimeter: f64,
    pub(super) drain_squares: f64,
    pub(super) source_squares: f64,
    pub(super) multiplier: f64,
}

/// Parameters of a `.model` card of type `nmos` or `pmos`.
#[derive(Debug)]
pub(crate) struct MosCard {
    /// 1 for n-channel, -1 for p-channel.
    pub(super) polarity: f64,
    /// Threshold with the sign of an n-channel device.
    threshold: f64,
    transconductance: f64,
    body_effect: f64,
    surface_potential: f64,
    modulation: f64,
    drain_resistance: Option<f64>,
    source_resistance: Option<f64>,
    sheet: Option<f64>,
    drain_capacitance: Option<f64>,
    source_capacitance: Option<f64>,
    saturation: f64,
    saturation_density: f64,
    junction_potential: f64,
    overlaps: [f64; 3],
    bottom: f64,
    bottom_grading: f64,
    side: f64,
    side_grading: f64,
    knee: f64,
    /// Oxide capacitance per area, if `tox` is given.
    oxide: Option<f64>,
    lateral: f64,
    tnom: Option<f64>,
    pub(super) flicker: f64,
    pub(super) flicker_exponent: f64,
    pub(super) flicker_law: i32,
    pub(super) noise: ChannelNoise,
}

impl MosCard {
    /// Reads a model card for `instance`. `nominal` is the default of `tnom` in kelvin.
    pub(crate) fn read(instance: &str, card: &ModelCard, nominal: f64) -> SimResult<Self> {
        check_kind(instance, card, &["nmos", "pmos"])?;
        let polarity = if card.kind == "nmos" { 1.0 } else { -1.0 };
        let has_level = card.params.get("level").is_some();
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        check_level(r)?;
        let tnom = r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS);
        let oxide = match r.magnitude(&["tox"], 0.0)? {
            0.0 => None,
            thickness => Some(OXIDE_PERMITTIVITY / thickness),
        };
        let process = Process::read(r, polarity, oxide, tnom.unwrap_or(nominal))?;
        let flicker_law = r.choice(&["nlev"], &[2, 0, 1, 3])?;
        let mobility = r.positive(&["uo", "u0"], 600.0)?;
        let card = Self {
            polarity,
            threshold: polarity * process.threshold,
            // The mobility is in cm²/Vs.
            transconductance: r.magnitude(&["kp"], oxide.map_or(2e-5, |c| mobility * 1e-4 * c))?,
            body_effect: process.body_effect,
            surface_potential: process.surface_potential,
            modulation: r.magnitude(&["lambda"], 0.0)?,
            drain_resistance: optional(r, "rd")?,
            source_resistance: optional(r, "rs")?,
            sheet: optional(r, "rsh")?,
            drain_capacitance: optional(r, "cbd")?,
            source_capacitance: optional(r, "cbs")?,
            saturation: r.positive(&["is"], 1e-14)?,
            saturation_density: r.magnitude(&["js"], 0.0)?,
            junction_potential: r.positive(&["pb"], 0.8)?,
            overlaps: [
                r.magnitude(&["cgso"], 0.0)?,
                r.magnitude(&["cgdo"], 0.0)?,
                r.magnitude(&["cgbo"], 0.0)?,
            ],
            bottom: r.magnitude(&["cj"], 0.0)?,
            bottom_grading: r.fraction(&["mj"], 0.5)?,
            side: r.magnitude(&["cjsw"], 0.0)?,
            side_grading: r.fraction(&["mjsw"], 0.5)?,
            knee: r.fraction(&["fc"], 0.5)?,
            oxide,
            lateral: r.or(&["ld"], 0.0)?,
            tnom,
            flicker: r.magnitude(&["kf"], 0.0)?,
            flicker_exponent: r.or(&["af"], 1.0)?,
            flicker_law,
            noise: ChannelNoise {
                by_region: flicker_law == 3,
                coefficient: r.or(&["gdsnoi"], 1.0)?,
            },
        };
        if let (Some(name), false) = (reader.leftover().first(), has_level) {
            return Err(reader.error(format!(
                "unknown parameter `{name}`; a card without `level` is level 1, use {OTHER_LEVELS}"
            )));
        }
        reader.finish(&[])?;
        Ok(card)
    }

    /// Resistance in series with drain and source; `None` where there is no node to add.
    pub(super) fn series(&self, geometry: &Geometry) -> [Option<f64>; 2] {
        let each = |given: Option<f64>, squares: f64| {
            let ohms = given.or(self.sheet.map(|sheet| sheet * squares));
            ohms.filter(|&ohms| ohms > 0.0)
        };
        [
            each(self.drain_resistance, geometry.drain_squares),
            each(self.source_resistance, geometry.source_squares),
        ]
    }

    /// Channel length after lateral diffusion.
    pub(super) fn effective_length(&self, name: &str, geometry: &Geometry) -> SimResult<f64> {
        let length = geometry.length - 2.0 * self.lateral;
        if length > 0.0 {
            return Ok(length);
        }
        Err(device_error(name, format!("the effective channel length is {length:e} m")))
    }

    /// Oxide capacitance per area for flicker noise.
    pub(super) fn noise_oxide(&self) -> f64 {
        self.oxide.unwrap_or(OXIDE_PERMITTIVITY / NOISE_OXIDE)
    }

    /// The equations of an instance.
    pub(super) fn at(
        &self,
        name: &str,
        temperature: &InstanceTemperature,
        geometry: &Geometry,
    ) -> SimResult<MosLaw> {
        let heating = temperature.heating(name, self.tnom)?;
        let vt = thermal_voltage(heating.actual);
        let length = self.effective_length(name, geometry)?;
        let area = geometry.width * length * geometry.multiplier;
        let surface = heating.potential(self.surface_potential);
        let surface = require_potential(name, "the surface potential", surface)?;
        // The flat-band voltage moves with the band gap, the threshold also with the potential.
        let built_in = self.threshold - self.body_effect * self.surface_potential.sqrt()
            + self.polarity * 0.5 * (band_gap(heating.nominal) - band_gap(heating.actual))
            + 0.5 * (surface - self.surface_potential);
        let threshold = built_in + self.body_effect * surface.sqrt();
        let saturation = self.saturations(heating, geometry);
        let [source_series, drain_series] = {
            let [drain, source] = self.series(geometry);
            [source, drain].map(|ohms| ohms.map_or(0.0, |ohms| geometry.multiplier / ohms))
        };
        Ok(MosLaw {
            thermal: vt,
            built_in,
            threshold,
            body_effect: self.body_effect,
            surface_potential: surface,
            gain: self.transconductance / heating.ratio().powf(1.5) * geometry.width / length
                * geometry.multiplier,
            modulation: self.modulation,
            saturation,
            critical: saturation.map(|saturation| critical_voltage(vt, saturation)),
            layers: self.layers(name, heating, geometry)?,
            gate: GateOxide {
                oxide: self.oxide.unwrap_or(0.0) * area,
                surface_potential: surface,
                threshold,
                overlaps: [
                    self.overlaps[0] * geometry.width * geometry.multiplier,
                    self.overlaps[1] * geometry.width * geometry.multiplier,
                    self.overlaps[2] * length * geometry.multiplier,
                ],
            },
            drain_conductance: drain_series,
            source_conductance: source_series,
        })
    }

    /// Saturation currents of the source and drain junctions.
    fn saturations(&self, heating: Heating, geometry: &Geometry) -> [f64; 2] {
        let areas = [geometry.source_area, geometry.drain_area];
        let by_area = self.saturation_density > 0.0 && areas.iter().all(|&area| area > 0.0);
        let growth = heating.band_gap_factor() * geometry.multiplier;
        areas.map(|area| {
            growth * if by_area { self.saturation_density * area } else { self.saturation }
        })
    }

    /// Bottom and sidewall layers of the source and drain junctions.
    fn layers(
        &self,
        name: &str,
        heating: Heating,
        geometry: &Geometry,
    ) -> SimResult<[[Depletion; 2]; 2]> {
        let nominal = self.junction_potential;
        let potential =
            require_potential(name, "the junction potential", heating.potential(nominal))?;
        let layer = |capacitance: f64, grading: f64| {
            let capacitance = heating.capacitance(capacitance, nominal, grading);
            Depletion::new(capacitance * geometry.multiplier, potential, grading, self.knee)
        };
        let junction = |total: Option<f64>, area: f64, perimeter: f64| {
            [
                layer(total.unwrap_or(self.bottom * area), self.bottom_grading),
                layer(self.side * perimeter, self.side_grading),
            ]
        };
        Ok([
            junction(self.source_capacitance, geometry.source_area, geometry.source_perimeter),
            junction(self.drain_capacitance, geometry.drain_area, geometry.drain_perimeter),
        ])
    }
}

/// Fails for any level that has no model.
fn check_level(reader: &mut Reader<'_>) -> SimResult<()> {
    let level = reader.or(&["level"], 1.0)?;
    if level == 1.0 {
        return Ok(());
    }
    Err(reader.error(format!("`level` = {level} is not supported; use 1, {OTHER_LEVELS}")))
}

/// A number that is zero or more, if given.
fn optional(reader: &mut Reader<'_>, name: &'static str) -> SimResult<Option<f64>> {
    Ok(match reader.number(&[name])? {
        None => None,
        Some(_) => Some(reader.magnitude(&[name], 0.0)?),
    })
}

/// Electrical parameters that may follow from the substrate doping.
struct Process {
    /// With the sign of the device.
    threshold: f64,
    body_effect: f64,
    surface_potential: f64,
}

impl Process {
    fn read(
        reader: &mut Reader<'_>,
        polarity: f64,
        oxide: Option<f64>,
        kelvin: f64,
    ) -> SimResult<Self> {
        let threshold = reader.number(&["vto", "vt0"])?;
        let body_effect = optional(reader, "gamma")?;
        let surface_potential = match reader.number(&["phi"])? {
            None => None,
            Some(_) => Some(reader.positive(&["phi"], 0.6)?),
        };
        let gate = reader.choice(&["tpg"], &[1, 0, -1])?;
        // Densities are given per cm³ and cm².
        let trapped = reader.or(&["nss"], 0.0)? * 1e4 * CHARGE;
        let doping = reader.number(&["nsub"])?.map(|doping| doping * 1e6);
        let (Some(oxide), Some(doping)) = (oxide, doping) else {
            return Ok(Self {
                threshold: threshold.unwrap_or(0.0),
                body_effect: body_effect.unwrap_or(0.0),
                surface_potential: surface_potential.unwrap_or(0.6),
            });
        };
        if doping <= INTRINSIC {
            return Err(reader.error("`nsub` must exceed the intrinsic density 1.45e10 per cm³"));
        }
        let strong = 2.0 * thermal_voltage(kelvin) * (doping / INTRINSIC).ln();
        let surface_potential = surface_potential.unwrap_or(strong.max(0.1));
        let depletion = 2.0 * SILICON * VACUUM_PERMITTIVITY * CHARGE * doping;
        let body_effect = body_effect.unwrap_or(depletion.sqrt() / oxide);
        let gap = band_gap(kelvin);
        let gate_work = match gate {
            0 => ALUMINIUM,
            kind => AFFINITY + 0.5 * gap * (1.0 - polarity * f64::from(kind)),
        };
        let substrate_work = AFFINITY + 0.5 * gap + polarity * 0.5 * surface_potential;
        let flat_band = gate_work - substrate_work - trapped / oxide;
        let inversion = body_effect * surface_potential.sqrt() + surface_potential;
        Ok(Self {
            threshold: threshold.unwrap_or(flat_band + polarity * inversion),
            body_effect,
            surface_potential,
        })
    }
}
