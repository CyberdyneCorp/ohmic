//! Parameters of the diode and the equations they give at a temperature.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::Size;
use crate::dual::Dual;
use crate::junction::{Breakdown, Depletion, diffusion, exponential};
use crate::params::Reader;
use crate::physics::{
    CELSIUS, Heating, InstanceTemperature, critical_voltage, require_potential, thermal_voltage,
    varshni,
};

/// A saturation current with its emission coefficient and temperature law.
#[derive(Clone, Copy, Debug)]
struct Saturation {
    current: f64,
    emission: f64,
    /// Temperature exponent.
    exponent: f64,
    /// Factor on the activation energy.
    energy: f64,
}

/// A depletion capacitance at the nominal temperature.
#[derive(Clone, Copy, Debug)]
struct Layer {
    capacitance: f64,
    potential: f64,
    grading: f64,
    grading_drift: [f64; 2],
    knee: f64,
    /// Linear temperature coefficients of capacitance and potential, for `tlevc=1`.
    capacitance_drift: f64,
    potential_drift: f64,
}

/// Parameters of a `.model name d` card.
#[derive(Debug)]
pub(crate) struct DiodeCard {
    /// At level 3 the width and length of an instance give area and perimeter.
    pub(super) has_geometry: bool,
    pub(super) area: f64,
    pub(super) perimeter: f64,
    pub(super) resistance: f64,
    resistance_drift: [f64; 2],
    bottom: Saturation,
    side: Saturation,
    recombination: Saturation,
    tunnel: Saturation,
    tunnel_side: Saturation,
    /// Forward and reverse knee of the bottom, forward knee of the sidewall.
    knees: [Option<f64>; 3],
    /// Linear temperature coefficient of the forward knee.
    knee_drift: f64,
    breakdown: Option<f64>,
    breakdown_current: f64,
    breakdown_emission: f64,
    breakdown_drift: [f64; 2],
    /// Current at the breakdown voltage and emission coefficient of the slow
    /// rise before it.
    early_breakdown: [f64; 2],
    bottom_layer: Layer,
    side_layer: Layer,
    transit: f64,
    transit_drift: [f64; 2],
    /// Which temperature laws apply to the currents and to the capacitances.
    law: i32,
    capacitance_law: i32,
    energy: f64,
    gap: [f64; 2],
    tnom: Option<f64>,
    /// Resistance and capacitance of the path of heat to the surroundings.
    pub(super) heat_resistance: f64,
    pub(super) heat_capacitance: f64,
    pub(super) flicker: f64,
    pub(super) flicker_exponent: f64,
}

/// Parameters of ngspice that this model does not have.
const UNSUPPORTED: &[&str] = &["rsw", "vp", "qpscale"];

/// What stands for `ibv=0`, with which ngspice lets the breakdown start at the saturation current.
const NO_CURRENT: f64 = 1e-30;

/// The names of the breakdown voltage.
pub(super) const BREAKDOWN: [&str; 4] = ["bv", "vb", "vrb", "var"];

/// Sizes of metal and polysilicon over the junction, which add a capacitance.
const OVERLAPS: &[&str] = &["lm", "lp", "wm", "wp", "xm", "xp", "xw"];

impl DiodeCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        let has_geometry = r.choice(&["level"], &[1, 3])? == 3;
        let law = r.choice(&["tlev"], &[0, 1, 2])?;
        let exponent = r.or(&["xti"], 3.0)?;
        let emission = r.positive(&["n"], 1.0)?;
        let junction = |current, emission| Saturation { current, emission, exponent, energy: 1.0 };
        let bottom = junction(r.positive(&["is", "js"], 1e-14)?, emission);
        let side = junction(r.magnitude(&["jsw", "isw"], 0.0)?, r.positive(&["ns"], emission)?);
        let recombination = junction(r.magnitude(&["isr"], 0.0)?, r.positive(&["nr"], 2.0)?);
        let tunnel = Saturation {
            current: r.magnitude(&["jtun"], 0.0)?,
            emission: r.positive(&["ntun"], 30.0)?,
            exponent: r.or(&["xtitun"], 3.0)?,
            energy: r.or(&["keg"], 1.0)?,
        };
        let tunnel_side = Saturation { current: r.magnitude(&["jtunsw"], 0.0)?, ..tunnel };
        let bottom_layer = Layer {
            capacitance: r.magnitude(&["cjo", "cj0", "cj"], 0.0)?,
            potential: r.positive(&["vj", "pb"], 1.0)?,
            grading: r.fraction(&["m", "mj"], 0.5)?,
            grading_drift: [r.or(&["tm1"], 0.0)?, r.or(&["tm2"], 0.0)?],
            knee: r.fraction(&["fc"], 0.5)?,
            capacitance_drift: r.or(&["cta", "ctc"], 0.0)?,
            potential_drift: r.or(&["tpb", "tvj"], 0.0)?,
        };
        let side_layer = Layer {
            capacitance: r.magnitude(&["cjp", "cjsw"], 0.0)?,
            potential: r.positive(&["php", "vjsw"], 1.0)?,
            grading: r.fraction(&["mjsw"], 0.33)?,
            // `tm1` and `tm2` belong to the bottom alone.
            grading_drift: [0.0; 2],
            knee: r.fraction(&["fcs"], 0.5)?,
            capacitance_drift: r.or(&["ctp"], 0.0)?,
            potential_drift: r.or(&["tphp"], 0.0)?,
        };
        let card = Self {
            has_geometry,
            area: r.positive(&["area"], 1.0)?,
            perimeter: r.magnitude(&["pj"], 0.0)?,
            resistance: r.magnitude(&["rs"], 0.0)?,
            resistance_drift: [r.or(&["trs", "trs1"], 0.0)?, r.or(&["trs2"], 0.0)?],
            bottom,
            side,
            recombination,
            tunnel,
            tunnel_side,
            knees: [knee(r, &["ikf", "ik"])?, knee(r, &["ikr"])?, knee(r, &["ikp"])?],
            knee_drift: r.or(&["tikf"], 0.0)?,
            breakdown: breakdown(r)?,
            breakdown_current: r.magnitude(&["ibv", "ib"], 1e-3)?.max(NO_CURRENT),
            breakdown_emission: r.positive(&["nbv", "nz"], emission)?,
            breakdown_drift: [r.or(&["tcv", "tbv1"], 0.0)?, r.or(&["tbv2"], 0.0)?],
            early_breakdown: [r.magnitude(&["ibvl"], 0.0)?, r.positive(&["nbvl"], 1.0)?],
            bottom_layer,
            side_layer,
            transit: r.magnitude(&["tt"], 0.0)?,
            transit_drift: [r.or(&["ttt1"], 0.0)?, r.or(&["ttt2"], 0.0)?],
            law,
            capacitance_law: r.choice(&["tlevc"], &[0, 1])?,
            energy: r.or(&["eg"], if law == 2 { 1.16 } else { 1.11 })?,
            gap: [r.or(&["gap1"], 7.02e-4)?, r.or(&["gap2"], 1108.0)?],
            tnom: r.number(&["tnom", "tref"])?.map(|celsius| celsius + CELSIUS),
            heat_resistance: r.magnitude(&["rth0"], 0.0)?,
            heat_capacitance: r.magnitude(&["cth0"], 0.0)?,
            flicker: r.magnitude(&["kf"], 0.0)?,
            flicker_exponent: r.or(&["af"], 1.0)?,
        };
        reader.only_zero(OVERLAPS)?;
        // Without an overlap the thickness of the oxides does not matter.
        for thickness in ["xom", "xoi"] {
            reader.number(&[thickness])?;
        }
        reader.finish(UNSUPPORTED)?;
        Ok(card)
    }

    /// A saturation current at the device temperature.
    fn saturation(&self, heating: Heating, parameter: Saturation) -> f64 {
        let energy = parameter.energy
            * if self.law == 2 {
                let reduced = |kelvin: f64| {
                    varshni(self.energy, self.gap[0], self.gap[1], kelvin) / thermal_voltage(kelvin)
                };
                reduced(heating.nominal) - reduced(heating.actual)
            } else {
                heating.saturation_log(self.energy, 0.0)
            };
        let growth = energy + parameter.exponent * heating.ratio().ln();
        parameter.current * (growth / parameter.emission).exp()
    }

    /// A depletion layer at the device temperature, `size` times the unit.
    fn layer(&self, name: &str, heating: Heating, layer: Layer, size: f64) -> SimResult<Depletion> {
        let [first, second] = layer.grading_drift;
        let grading = layer.grading * heating.polynomial(first, second);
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
        let potential = require_potential(name, "the junction potential", potential)?;
        if !(0.0..1.0).contains(&grading) {
            let message = format!("the grading coefficient is {grading} at the device temperature");
            return Err(crate::params::device_error(name, message));
        }
        Ok(Depletion::new(capacitance * size, potential, grading, layer.knee))
    }

    /// The breakdown voltage at the device temperature.
    fn breakdown_at(&self, heating: Heating, voltage: f64) -> f64 {
        let [first, second] = self.breakdown_drift;
        // `tcv` lowers the voltage, by volts or by a share of it.
        let fall = if self.law == 0 { first } else { first * voltage };
        voltage * heating.polynomial(0.0, second) - fall * heating.rise()
    }

    /// The equations of an instance.
    pub(super) fn at(
        &self,
        name: &str,
        temperature: &InstanceTemperature,
        size: Size,
    ) -> SimResult<DiodeLaw> {
        self.with_layers_at(name, temperature, temperature.kelvin(), size)
    }

    /// The same with the depletion layers at a temperature of their own, in kelvin. A hot junction
    /// still conducts where the formula of its built-in potential has come to zero.
    pub(super) fn with_layers_at(
        &self,
        name: &str,
        temperature: &InstanceTemperature,
        layers: f64,
        size: Size,
    ) -> SimResult<DiodeLaw> {
        let heating = temperature.heating(name, self.tnom)?;
        let of_layers = Heating { actual: layers, ..heating };
        let vt = thermal_voltage(heating.actual);
        let area = size.area * size.multiplier;
        let edge = size.perimeter * size.multiplier;
        let element = |parameter: Saturation, size: f64| Element {
            saturation: size * self.saturation(heating, parameter),
            scale: parameter.emission * vt,
        };
        let (bottom, side) = (element(self.bottom, area), element(self.side, edge));
        let total = bottom.saturation + side.saturation;
        let voltage = self.breakdown.map(|voltage| self.breakdown_at(heating, voltage));
        let breakdown = voltage.map(|voltage| {
            let scale = self.breakdown_emission * vt;
            Breakdown::new(voltage, self.breakdown_current * area, total, scale)
        });
        let [current, emission] = self.early_breakdown;
        let early_breakdown = voltage.filter(|_| current > 0.0).map(|voltage| EarlyBreakdown {
            voltage,
            current: current * area,
            scale: emission * vt,
        });
        let knee = heating.polynomial(self.knee_drift, 0.0);
        if knee <= 0.0 && self.knees[0].is_some() {
            let message = "`tikf` leaves no knee current at the device temperature";
            return Err(crate::params::device_error(name, message));
        }
        let [first, second] = self.transit_drift;
        let [rs1, rs2] = self.resistance_drift;
        let series = area / (self.resistance * heating.polynomial(rs1, rs2));
        Ok(DiodeLaw {
            scale: bottom.scale,
            critical: critical_voltage(bottom.scale, total),
            bottom,
            side,
            recombination: element(self.recombination, area),
            tunnel: [element(self.tunnel, area), element(self.tunnel_side, edge)],
            knees: [
                self.knees[0].map(|current| current * knee * area),
                self.knees[1].map(|knee| knee * area),
                self.knees[2].map(|knee| knee * edge),
            ],
            breakdown,
            early_breakdown,
            layers: [
                self.layer(name, of_layers, self.bottom_layer, area)?,
                self.layer(name, of_layers, self.side_layer, edge)?,
            ],
            // A negative transit time would make the diode generate power.
            transit: self.transit * heating.polynomial(first, second).max(1e-3),
            series: if self.resistance > 0.0 { series } else { 0.0 },
        })
    }
}

/// A knee current; zero switches the effect off, as in SPICE.
fn knee(reader: &mut Reader<'_>, names: &[&'static str]) -> SimResult<Option<f64>> {
    Ok(Some(reader.magnitude(names, 0.0)?).filter(|&current| current > 0.0))
}

/// The breakdown voltage. Some cards write it as a negative number.
fn breakdown(reader: &mut Reader<'_>) -> SimResult<Option<f64>> {
    let voltage = reader.number(&BREAKDOWN)?;
    Ok(voltage.map(f64::abs).filter(|&voltage| voltage > 0.0))
}

/// A saturation current with its emission coefficient times the thermal voltage.
#[derive(Clone, Copy, Debug)]
struct Element {
    saturation: f64,
    scale: f64,
}

/// A second exponential, by which the current rises before the breakdown.
#[derive(Clone, Copy, Debug)]
struct EarlyBreakdown {
    voltage: f64,
    /// Current at that voltage.
    current: f64,
    scale: f64,
}

impl EarlyBreakdown {
    /// The current from anode to cathode, which is zero at rest.
    fn current(self, v: Dual<1>) -> Dual<1> {
        let growth = |v: Dual<1>| exponential((v + self.voltage) * (-1.0 / self.scale));
        (growth(Dual::constant(0.0)) - growth(v)) * self.current
    }
}

/// The diode at its temperature and size.
#[derive(Clone, Copy, Debug)]
pub(super) struct DiodeLaw {
    /// Emission coefficient times thermal voltage of the bottom junction.
    pub(super) scale: f64,
    /// Critical voltage for limiting.
    pub(super) critical: f64,
    pub(super) breakdown: Option<Breakdown>,
    early_breakdown: Option<EarlyBreakdown>,
    /// Series conductance.
    pub(super) series: f64,
    bottom: Element,
    side: Element,
    recombination: Element,
    tunnel: [Element; 2],
    knees: [Option<f64>; 3],
    layers: [Depletion; 2],
    transit: f64,
}

impl DiodeLaw {
    /// Current from anode to cathode.
    pub(super) fn current(&self, v: Dual<1>) -> Dual<1> {
        let junction = |element: Element| match self.breakdown {
            Some(breakdown) => breakdown.diffusion(element.saturation, element.scale, v),
            None => diffusion(element.saturation, element.scale, v),
        };
        // Tunnelling grows in reverse: an exponential of the opposite voltage.
        let tunnel = |element: Element| -diffusion(element.saturation, element.scale, -v);
        let bottom = junction(self.bottom) + self.recombination(v) + tunnel(self.tunnel[0]);
        let side = junction(self.side) + tunnel(self.tunnel[1]);
        let current = high_injection(bottom, self.knees[0], self.knees[1])
            + high_injection(side, self.knees[2], None);
        match self.early_breakdown {
            Some(early) => current + early.current(v),
            None => current,
        }
    }

    /// Recombination in the depletion layer, which narrows in forward bias.
    fn recombination(&self, v: Dual<1>) -> Dual<1> {
        if self.recombination.saturation == 0.0 {
            return Dual::constant(0.0);
        }
        let layer = &self.layers[0];
        let distance = v * (-1.0 / layer.potential) + 1.0;
        let width = (distance * distance + 0.005).powf(layer.grading / 2.0);
        let growth = exponential(v * (1.0 / self.recombination.scale)) - 1.0;
        growth * width * self.recombination.saturation
    }

    /// Charge on the anode side, given the current at the same voltage.
    pub(super) fn charge(&self, v: Dual<1>, current: Dual<1>) -> Dual<1> {
        self.layers[0].charge(v) + self.layers[1].charge(v) + current * self.transit
    }
}

/// Bends a current towards a square root above its knee.
fn high_injection(current: Dual<1>, forward: Option<f64>, reverse: Option<f64>) -> Dual<1> {
    let knee = if current.value > 0.0 { forward } else { reverse };
    let Some(knee) = knee else { return current };
    let root = (current.value.abs() / knee).sqrt();
    let slope = (1.0 + 0.5 * root) / ((1.0 + root) * (1.0 + root));
    current.chain(current.value / (1.0 + root), slope)
}
