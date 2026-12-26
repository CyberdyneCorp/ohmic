//! Parameters of the power MOSFET and what they mean at a temperature.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::body::Body;
use super::law::{GateDrain, VdmosLaw};
use super::temperature::Warmth;
use crate::dual::Dual;
use crate::params::{Reader, check_kind};
use crate::physics::CELSIUS;

/// Model types: n-channel and p-channel.
pub(crate) const KINDS: [&str; 2] = ["vdmosn", "vdmosp"];

/// Temperatures between which a transistor that heats itself follows its
/// laws, in kelvin. Newton iteration may ask for any.
const RANGE: [f64; 2] = [100.0, 5000.0];

/// Why a parameter of a card has no effect here, if it has none.
pub(crate) fn why_ignored(card: &ModelCard, name: &str) -> Option<&'static str> {
    let given = |name: &str| card.params.get(name).is_some();
    match name {
        "ron" => Some("it describes the part and not the model"),
        "phi" => Some("the model has no body effect"),
        "derating" | "rth_ext" => Some("ratings are not checked"),
        "qpscale" => Some("the result does not depend on it"),
        "rq" if !given("vq") => Some("quasi-saturation needs `vq` as well"),
        "vq" | "texp1" if !given("rq") => Some("there is no quasi-saturation without `rq`"),
        "texp1" if !given("vq") => Some("quasi-saturation needs `vq` as well"),
        "vp" if !given("tt") => Some("the body diode stores no charge without `tt`"),
        "trd1" | "trd2" if given("texp0") => Some("`texp0` replaces it"),
        _ => None,
    }
}

/// The resistance of a lead with its linear and quadratic temperature coefficients.
#[derive(Clone, Copy, Debug)]
struct Lead {
    ohms: f64,
    drift: [f64; 2],
}

impl Lead {
    fn read(r: &mut Reader<'_>, name: &'static str, drift: [&'static str; 2]) -> SimResult<Self> {
        let [first, second] = drift;
        Ok(Self {
            ohms: r.magnitude(&[name], 0.0)?,
            drift: [r.or(&[first], 0.0)?, r.or(&[second], 0.0)?],
        })
    }

    fn conductance(self, warmth: Warmth, multiplier: f64) -> Dual<1> {
        if self.ohms == 0.0 {
            return Dual::constant(0.0);
        }
        multiplier / (warmth.polynomial(self.drift) * self.ohms)
    }
}

/// Thermal resistances from junction to case and from case to ambient, and
/// the thermal capacitance of the junction.
#[derive(Clone, Copy, Debug)]
pub(super) struct HeatPath {
    pub(super) to_case: f64,
    pub(super) to_ambient: f64,
    pub(super) capacitance: f64,
}

/// Which internal nodes and paths a card needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Parts {
    pub(super) drain: bool,
    pub(super) source: bool,
    pub(super) gate: bool,
    pub(super) body: bool,
    pub(super) shunt: bool,
    pub(super) soft: bool,
}

/// Parameters of a `.model name vdmos` card.
#[derive(Debug)]
pub(crate) struct VdmosCard {
    /// 1 for n-channel, -1 for p-channel.
    pub(super) polarity: f64,
    /// Threshold and its drift with the sign of an n-channel device.
    threshold: f64,
    threshold_drift: f64,
    gain: f64,
    gain_exponent: f64,
    modulation: f64,
    mobility: f64,
    triode: f64,
    shift: f64,
    slope: f64,
    slope_drift: [f64; 2],
    drain: Lead,
    /// Temperature exponent of the drain resistance, in place of its coefficients.
    drain_exponent: Option<f64>,
    source: Lead,
    gate: Lead,
    body_lead: Lead,
    /// Resistance and voltage of quasi-saturation.
    quasi: Option<[f64; 2]>,
    quasi_exponent: f64,
    shunt: f64,
    gate_source: f64,
    gate_drain: GateDrain,
    body: Body,
    pub(super) heat: HeatPath,
    pub(super) tnom: Option<f64>,
    pub(super) flicker: f64,
    pub(super) flicker_exponent: f64,
}

impl VdmosCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &KINDS)?;
        let polarity = if card.kind == "vdmosn" { 1.0 } else { -1.0 };
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        r.choice(&["level"], &[1])?;
        let parsed = Self {
            polarity,
            threshold: polarity * r.or(&["vto", "vth0"], 3.0 * polarity)?,
            threshold_drift: polarity * r.or(&["tcvth", "vtotc"], 0.0)?,
            gain: r.magnitude(&["kp"], if polarity > 0.0 { 20.0 } else { 10.0 })?,
            gain_exponent: r.or(&["mu", "bex"], -1.5)?,
            modulation: r.magnitude(&["lambda"], 0.0)?,
            mobility: r.magnitude(&["theta"], 0.0)?,
            triode: r.positive(&["mtriode"], 1.0)?,
            shift: r.or(&["subshift"], 0.0)?,
            slope: r.magnitude(&["ksubthres"], 0.1)?,
            slope_drift: [r.or(&["tksubthres1"], 0.0)?, r.or(&["tksubthres2"], 0.0)?],
            drain: Lead::read(r, "rd", ["trd1", "trd2"])?,
            drain_exponent: r.number(&["texp0"])?,
            source: Lead::read(r, "rs", ["trs1", "trs2"])?,
            gate: Lead::read(r, "rg", ["trg1", "trg2"])?,
            body_lead: Lead::read(r, "rb", ["trb1", "trb2"])?,
            quasi: quasi_saturation(r)?,
            quasi_exponent: r.or(&["texp1"], 0.3)?,
            shunt: r.magnitude(&["rds"], 0.0)?,
            gate_source: r.magnitude(&["cgs"], 1.4e-9)?,
            gate_drain: GateDrain::new(
                r.magnitude(&["cgdmin"], 20e-12)?,
                r.magnitude(&["cgdmax"], 2e-9)?,
                r.magnitude(&["a"], 1.0)?,
            ),
            body: Body::read(r)?,
            heat: HeatPath {
                to_case: r.positive(&["rthjc"], 1.0)?,
                to_ambient: r.positive(&["rthca"], 23.0)?,
                capacitance: r.magnitude(&["cthj"], 10e-6)?,
            },
            tnom: r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS),
            flicker: r.magnitude(&["kf"], 0.0)?,
            flicker_exponent: r.or(&["af"], 1.0)?,
        };
        // These have no effect, about which `why_ignored` warns.
        for name in ["phi", "ron", "derating", "rth_ext", "qpscale"] {
            r.number(&[name])?;
        }
        if parsed.quasi.is_some() && parsed.drain.ohms == 0.0 {
            return Err(reader.error("quasi-saturation (`rq`) needs a drain resistance `rd`"));
        }
        reader.finish(&[])?;
        Ok(parsed)
    }

    pub(super) fn parts(&self) -> Parts {
        Parts {
            drain: self.drain.ohms > 0.0,
            source: self.source.ohms > 0.0,
            gate: self.gate.ohms > 0.0,
            body: self.body_lead.ohms > 0.0,
            shunt: self.shunt > 0.0,
            soft: self.body.is_soft(),
        }
    }

    /// Fails when a parameter has no meaning at the temperature of the circuit.
    pub(super) fn check(&self, name: &str, heating: crate::physics::Heating) -> SimResult<()> {
        self.body.check(name, heating)
    }

    /// The equations of `multiplier` transistors in parallel. The slope of
    /// `actual` is that by the control that stands for the temperature.
    pub(super) fn at(&self, nominal: f64, actual: Dual<1>, multiplier: f64) -> VdmosLaw {
        let warmth = Warmth { nominal, actual };
        let ohms = self.drain.ohms / multiplier;
        VdmosLaw {
            threshold: warmth.rise() * self.threshold_drift + self.threshold,
            gain: warmth.power(self.gain_exponent) * (self.gain * multiplier),
            modulation: self.modulation,
            mobility: self.mobility,
            triode: self.triode,
            shift: self.shift,
            slope: warmth.polynomial(self.slope_drift) * self.slope,
            drain: match self.drain_exponent {
                Some(exponent) => warmth.power(exponent) * ohms,
                None => warmth.polynomial(self.drain.drift) * ohms,
            },
            quasi: self.quasi.map(|[most, half]| {
                (warmth.power(self.quasi_exponent) * (most / multiplier), half)
            }),
            source_conductance: self.source.conductance(warmth, multiplier),
            gate_conductance: self.gate.conductance(warmth, multiplier),
            body_conductance: self.body_lead.conductance(warmth, multiplier),
            shunt_conductance: if self.shunt > 0.0 { multiplier / self.shunt } else { 0.0 },
            gate_source: self.gate_source * multiplier,
            gate_drain: self.gate_drain.scaled(multiplier),
            body: self.body.at(warmth, multiplier),
        }
    }
}

/// The resistance and voltage of quasi-saturation, when the card gives both.
fn quasi_saturation(r: &mut Reader<'_>) -> SimResult<Option<[f64; 2]>> {
    let most = r.magnitude(&["rq"], 0.0)?;
    let half = r.magnitude(&["vq"], 0.0)?;
    let is_given = r.number(&["vq"])?.is_some();
    Ok((most > 0.0 && is_given).then_some([most, half]))
}

/// A temperature in the range where the laws of the model hold. `slope` is
/// the derivative by the control that stands for it.
pub(super) fn within_range(kelvin: f64, slope: f64) -> Dual<1> {
    let [least, most] = RANGE;
    let clamped = kelvin.clamp(least, most);
    Dual { value: clamped, slope: [if clamped == kelvin { slope } else { 0.0 }] }
}
