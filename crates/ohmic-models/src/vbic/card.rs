//! Parameters of VBIC and their temperature laws.

use ohmic_base::SimResult;
use ohmic_device::{ElementSpec, ModelCard};

use super::law::{Avalanche, Breakdown, Collector, Exponential, Layer, Transit, VbicLaw};
use crate::dual::Dual;
use crate::params::{Reader, check_kind};
use crate::physics::CELSIUS;
use crate::warmth::Warmth;

/// The levels of a bipolar transistor that stand for this model.
const LEVELS: [f64; 2] = [4.0, 9.0];
/// Ratio of `vtf` and the voltage in the published transit-time formula.
const TRANSIT_VOLTAGE_SCALE: f64 = 1.44;
/// The version whose equations these are.
const VERSION: f64 = 1.2;

/// Whether a card of type `npn` or `pnp` describes this model.
pub(crate) fn is_vbic(card: &ModelCard) -> bool {
    matches!(card.kind.as_str(), "npn" | "pnp")
        && card.params.number("level").is_some_and(|level| LEVELS.contains(&level))
}

/// Why a parameter of the card of `spec` has no effect there, if it has none.
pub(crate) fn why_ignored(
    spec: &ElementSpec,
    card: &ModelCard,
    name: &str,
) -> Option<&'static str> {
    let number = |name: &str| card.params.number(name).unwrap_or(0.0);
    match name {
        "vers" if number("vers") == VERSION => None,
        "vers" | "vref" => Some("the equations are those of version 1.2"),
        "bvbe" | "bvbc" | "bvce" | "bvsub" | "vbefwd" | "vbcfwd" | "vsubfwd" => {
            Some("only some ratings are checked, and only with `.option warn=1` or `.ratings`")
        }
        "ebbe" => Some("it follows from `vbbe` and `nbbe`"),
        "art" => Some("there is no reach-through without `vrt`"),
        "rth" | "selft" if number(name) == 0.0 => None,
        "selft" if number("rth") == 0.0 => Some("self-heating needs the resistance `rth`"),
        "rth" if card.params.number("selft") == Some(0.0) => {
            Some("`selft=0` turns off self-heating")
        }
        "rth" | "selft" if spec.terminals.len() < 5 => {
            Some("self-heating needs a fifth node, for the temperature")
        }
        "cth" if number("cth") > 0.0 && number("rth") == 0.0 => {
            Some("self-heating needs the resistance `rth`")
        }
        _ => None,
    }
}

/// A current that grows exponentially with a junction voltage.
#[derive(Clone, Copy, Debug)]
struct Saturation {
    amperes: f64,
    emission: f64,
    /// Linear temperature coefficient of the emission coefficient.
    emission_drift: f64,
    /// Activation energy in volts and exponent of the temperature.
    energy: f64,
    exponent: f64,
}

impl Saturation {
    fn at(self, warmth: Warmth) -> Exponential {
        let growth = (warmth.saturation_log(self.energy, self.exponent) / self.emission).exp();
        let emission = warmth.polynomial([self.emission_drift, 0.0]) * self.emission;
        Exponential::new(growth * self.amperes, emission * warmth.thermal_voltage())
    }
}

/// A resistance that grows with a power of the temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct Resistance {
    ohms: f64,
    exponent: f64,
}

impl Resistance {
    fn read(r: &mut Reader<'_>, name: &'static str, exponent: &[&'static str]) -> SimResult<Self> {
        Ok(Self { ohms: r.magnitude(&[name], 0.0)?, exponent: r.or(exponent, 0.0)? })
    }

    pub(super) fn exists(self) -> bool {
        self.ohms > 0.0
    }

    /// Siemens at the temperature of the device; zero without a resistance.
    fn conductance(self, warmth: Warmth) -> Dual<1> {
        if self.exists() { warmth.power(-self.exponent) / self.ohms } else { Dual::constant(0.0) }
    }
}

/// The depletion layer of a junction, for one farad at zero volts.
#[derive(Clone, Copy, Debug)]
struct Depletion {
    potential: f64,
    grading: f64,
    /// How smoothly the capacitance stops growing in forward bias. Without a
    /// positive value it goes on as a straight line.
    smoothing: f64,
    energy: f64,
}

impl Depletion {
    fn read(
        r: &mut Reader<'_>,
        [potential, grading, smoothing]: [&'static str; 3],
        energy: f64,
    ) -> SimResult<Self> {
        Ok(Self {
            potential: r.positive(&[potential], 0.75)?,
            grading: r.fraction(&[grading], 0.33)?,
            smoothing: r.or(&[smoothing], -0.5)?,
            energy,
        })
    }

    /// The layer at the temperature of the device, and the factor on every
    /// capacitance of it.
    fn at(self, warmth: Warmth, knee: f64) -> (Layer, Dual<1>) {
        let potential = built_in(self.potential, self.energy, warmth);
        let factor = (self.potential / potential).powf(self.grading);
        (Layer::new(potential, self.grading, knee, self.smoothing), factor)
    }
}

/// Built-in potential that never falls to zero, after R. V. H. Booth and
/// C. C. McAndrew, "Built-in Potential Temperature Mapping".
fn built_in(nominal: f64, energy: f64, warmth: Warmth) -> Dual<1> {
    let (vt, ratio) = (warmth.thermal_voltage(), warmth.ratio());
    // ln(exp(x) - exp(-x)) without an overflow.
    let half = 0.5 * nominal / crate::physics::thermal_voltage(warmth.nominal);
    let doping = 2.0 * (half + (-(-2.0 * half).exp()).ln_1p());
    let ideal = vt * (doping - 3.0 * ratio.ln()) - (ratio - 1.0) * energy;
    let intrinsic = ((-ideal / vt).exp() * 4.0 + 1.0).sqrt();
    ideal + vt * ((intrinsic + 1.0) * 0.5).ln() * 2.0
}

/// The resistances and what else decides which nodes a transistor has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Parts {
    pub(super) collector: bool,
    pub(super) base: bool,
    pub(super) emitter: bool,
    pub(super) substrate: bool,
    /// Resistance of the epitaxial collector, inside the extrinsic one.
    pub(super) epitaxial: bool,
    pub(super) inner_base: bool,
    pub(super) parasitic_base: bool,
    pub(super) delayed: bool,
}

/// How a transistor gets rid of its heat.
#[derive(Clone, Copy, Debug)]
pub(super) struct HeatPath {
    /// Kelvin per watt; nothing turns off self-heating.
    pub(super) resistance: Option<f64>,
    /// Joules per kelvin.
    pub(super) capacitance: f64,
}

/// Coefficient and exponents of the flicker noise.
#[derive(Clone, Copy, Debug)]
pub(super) struct Flicker {
    pub(super) coefficient: f64,
    pub(super) current: f64,
    pub(super) frequency: f64,
}

/// Parameters of a `.model` card of type `npn` or `pnp` with level 4 or 9.
#[derive(Debug)]
pub(crate) struct VbicCard {
    /// 1 for npn, -1 for pnp.
    pub(super) polarity: f64,
    /// Kelvin above the temperature of the circuit.
    pub(super) offset: f64,
    pub(super) tnom: Option<f64>,
    collector: Resistance,
    base: Resistance,
    emitter: Resistance,
    substrate: Resistance,
    epitaxial: Resistance,
    inner_base: Resistance,
    parasitic_base: Resistance,
    /// Epitaxial collector: drift voltage with its exponent, doping, and the
    /// factor for high voltages.
    drift_voltage: [f64; 2],
    doping: f64,
    high_field: f64,
    transport: Saturation,
    /// Ratio of the reverse to the forward transport current.
    asymmetry: Saturation,
    base_emitter: [Saturation; 2],
    base_collector: [Saturation; 2],
    parasitic: Saturation,
    parasitic_emitter: [Saturation; 2],
    parasitic_collector: [Saturation; 2],
    inner_share: f64,
    parasitic_share: f64,
    early: [f64; 2],
    /// Forward knee current with its temperature exponent, reverse and parasitic one.
    forward_knee: [f64; 2],
    reverse_knee: f64,
    parasitic_knee: f64,
    knee_exponent: f64,
    gummel_poon: bool,
    /// Weak avalanche, with the temperature coefficient of the second factor.
    avalanche: [f64; 3],
    breakdown: BreakdownCard,
    knee: f64,
    emitter_layer: Depletion,
    collector_layer: Depletion,
    substrate_layer: Depletion,
    /// Zero-bias capacitances: emitter, collector, parasitic emitter and collector.
    capacitances: [f64; 4],
    /// Fixed capacitances of the collector to the substrate, and overlaps of the base.
    substrate_overlap: f64,
    pub(super) overlaps: [f64; 2],
    epitaxial_charge: f64,
    transit: Transit,
    pub(super) delay: f64,
    pub(super) heat: HeatPath,
    pub(super) flicker: Flicker,
}

/// Breakdown of the base-emitter junction with its temperature coefficients.
#[derive(Clone, Copy, Debug)]
struct BreakdownCard {
    voltage: f64,
    voltage_drift: [f64; 2],
    emission: f64,
    emission_drift: f64,
    current: f64,
}

impl BreakdownCard {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            voltage: r.magnitude(&["vbbe"], 0.0)?,
            voltage_drift: [r.or(&["tvbbe1"], 0.0)?, r.or(&["tvbbe2"], 0.0)?],
            emission: r.positive(&["nbbe"], 1.0)?,
            emission_drift: r.or(&["tnbbe"], 0.0)?,
            current: r.magnitude(&["ibbe"], 1e-6)?,
        })
    }

    fn at(self, warmth: Warmth) -> Option<Breakdown> {
        (self.voltage > 0.0).then(|| {
            let emission = warmth.polynomial([self.emission_drift, 0.0]) * self.emission;
            Breakdown {
                voltage: warmth.polynomial(self.voltage_drift) * self.voltage,
                law: Exponential::new(
                    Dual::constant(self.current),
                    emission * warmth.thermal_voltage(),
                ),
            }
        })
    }
}

/// Names of a saturation current, its emission coefficient, activation energy
/// and temperature exponent, with the defaults of the first two.
type Names = [&'static str; 4];

fn saturation(
    r: &mut Reader<'_>,
    [current, emission, energy, exponent]: Names,
    defaults: [f64; 2],
) -> SimResult<Saturation> {
    Ok(Saturation {
        amperes: r.magnitude(&[current], defaults[0])?,
        emission: r.positive(&[emission], defaults[1])?,
        emission_drift: 0.0,
        energy: r.or(&[energy], 1.12)?,
        exponent: r.or(&[exponent], 3.0)?,
    })
}

/// The ideal and the non-ideal current of a junction.
fn pair(
    r: &mut Reader<'_>,
    ideal: Names,
    other: Names,
    amperes: f64,
) -> SimResult<[Saturation; 2]> {
    Ok([saturation(r, ideal, [amperes, 1.0])?, saturation(r, other, [0.0, 2.0])?])
}

/// A share between zero and one.
fn share(r: &mut Reader<'_>, name: &'static str) -> SimResult<f64> {
    let value = r.or(&[name], 1.0)?;
    if (0.0..=1.0).contains(&value) {
        return Ok(value);
    }
    Err(r.error(format!("`{name}` = {value} must be between 0 and 1")))
}

/// The forward and reverse transport currents, the second as a ratio.
fn transport(r: &mut Reader<'_>) -> SimResult<[Saturation; 2]> {
    let emission_drift = r.or(&["tnf"], 0.0)?;
    let forward = saturation(r, ["is", "nf", "ea", "xis"], [1e-16, 1.0])?;
    let reverse = Saturation {
        amperes: r.magnitude(&["isrr"], 1.0)?,
        emission: r.positive(&["nr"], 1.0)?,
        emission_drift,
        energy: r.or(&["dear"], 0.0)?,
        exponent: r.or(&["xisr"], 0.0)?,
    };
    Ok([Saturation { emission_drift, ..forward }, reverse])
}

fn transit(r: &mut Reader<'_>) -> SimResult<Transit> {
    Ok(Transit {
        forward: r.magnitude(&["tf"], 0.0)?,
        by_width: r.or(&["qtf"], 0.0)?,
        by_bias: r.magnitude(&["xtf"], 0.0)?,
        voltage: TRANSIT_VOLTAGE_SCALE * r.magnitude(&["vtf"], 0.0)?,
        current: r.magnitude(&["itf"], 0.0)?,
        reverse: r.magnitude(&["tr"], 0.0)?,
    })
}

fn heat_path(r: &mut Reader<'_>) -> SimResult<HeatPath> {
    let is_on = r.number(&["selft"])?.is_none_or(|value| value != 0.0);
    let resistance = r.magnitude(&["rth"], 0.0)?;
    Ok(HeatPath {
        resistance: (is_on && resistance > 0.0).then_some(resistance),
        capacitance: r.magnitude(&["cth"], 0.0)?,
    })
}

impl VbicCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &["npn", "pnp"])?;
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        r.choice(&["level"], &[4, 9])?;
        let [transport, asymmetry] = transport(r)?;
        let base_emitter =
            pair(r, ["ibei", "nei", "eaie", "xii"], ["iben", "nen", "eane", "xin"], 1e-18)?;
        let base_collector =
            pair(r, ["ibci", "nci", "eaic", "xii"], ["ibcn", "ncn", "eanc", "xin"], 1e-16)?;
        let parasitic_collector =
            pair(r, ["ibcip", "ncip", "eais", "xii"], ["ibcnp", "ncnp", "eans", "xin"], 0.0)?;
        let parsed = Self {
            polarity: if card.kind == "npn" { 1.0 } else { -1.0 },
            offset: r.or(&["dtemp"], 0.0)?,
            tnom: r.number(&["tnom", "tref"])?.map(|celsius| celsius + CELSIUS),
            collector: Resistance::read(r, "rcx", &["xrcx", "xrc"])?,
            base: Resistance::read(r, "rbx", &["xrbx", "xrb"])?,
            emitter: Resistance::read(r, "re", &["xre"])?,
            substrate: Resistance::read(r, "rs", &["xrs"])?,
            epitaxial: Resistance::read(r, "rci", &["xrci"])?,
            inner_base: Resistance::read(r, "rbi", &["xrbi"])?,
            parasitic_base: Resistance::read(r, "rbp", &["xrbp"])?,
            drift_voltage: [r.magnitude(&["vo", "v0"], 0.0)?, r.or(&["xvo", "xv0"], 0.0)?],
            doping: r.magnitude(&["gamm"], 0.0)?,
            high_field: r.magnitude(&["hrcf"], 1.0)?,
            transport,
            asymmetry,
            parasitic: saturation(r, ["isp", "nfp", "eap", "xis"], [0.0, 1.0])?,
            parasitic_emitter: [
                Saturation { amperes: r.magnitude(&["ibeip"], 0.0)?, ..base_collector[0] },
                Saturation { amperes: r.magnitude(&["ibenp"], 0.0)?, ..base_collector[1] },
            ],
            emitter_layer: Depletion::read(r, ["pe", "me", "aje"], base_emitter[0].energy)?,
            collector_layer: Depletion::read(r, ["pc", "mc", "ajc"], base_collector[0].energy)?,
            substrate_layer: Depletion::read(
                r,
                ["ps", "ms", "ajs"],
                parasitic_collector[0].energy,
            )?,
            base_emitter,
            base_collector,
            parasitic_collector,
            inner_share: share(r, "wbe")?,
            parasitic_share: share(r, "wsp")?,
            early: [r.magnitude(&["ver"], 0.0)?, r.magnitude(&["vef"], 0.0)?],
            forward_knee: [r.magnitude(&["ikf"], 0.0)?, r.or(&["xikf"], 0.0)?],
            reverse_knee: r.magnitude(&["ikr"], 0.0)?,
            parasitic_knee: r.magnitude(&["ikp"], 0.0)?,
            knee_exponent: r.positive(&["nkf"], 0.5)?,
            gummel_poon: r.choice(&["qbm"], &[0, 1])? == 1,
            avalanche: [
                r.magnitude(&["avc1"], 0.0)?,
                r.magnitude(&["avc2"], 0.0)?,
                r.or(&["tavc"], 0.0)?,
            ],
            breakdown: BreakdownCard::read(r)?,
            knee: r.fraction(&["fc"], 0.9)?,
            capacitances: capacitances(r)?,
            substrate_overlap: r.magnitude(&["ccso"], 0.0)?,
            overlaps: [r.magnitude(&["cbeo", "cbe0"], 0.0)?, r.magnitude(&["cbco", "cbc0"], 0.0)?],
            epitaxial_charge: r.magnitude(&["qco", "qc0"], 0.0)?,
            transit: transit(r)?,
            delay: r.magnitude(&["td"], 0.0)?,
            heat: heat_path(r)?,
            flicker: Flicker {
                coefficient: r.magnitude(&["kfn"], 0.0)?,
                current: r.or(&["afn"], 1.0)?,
                frequency: r.or(&["bfn"], 1.0)?,
            },
        };
        reader.only_zero(&["vrt"])?;
        // `why_ignored` warns about these.
        reader.ignore(&["art", "ebbe", "vers", "vref", "bvbe", "bvbc", "bvce", "bvsub"])?;
        reader.ignore(&["vbefwd", "vbcfwd", "vsubfwd"])?;
        reader.finish(&[])?;
        Ok(parsed)
    }

    pub(super) fn parts(&self) -> Parts {
        Parts {
            collector: self.collector.exists(),
            base: self.base.exists(),
            emitter: self.emitter.exists(),
            substrate: self.substrate.exists(),
            epitaxial: self.epitaxial.exists(),
            inner_base: self.inner_base.exists(),
            parasitic_base: self.parasitic_base.exists(),
            delayed: self.delay > 0.0,
        }
    }

    /// The equations of one transistor between `nominal` and `actual` kelvin.
    pub(super) fn at(&self, nominal: f64, actual: Dual<1>) -> VbicLaw {
        let warmth = Warmth { nominal, actual };
        let ohmic = |resistance: Resistance| resistance.conductance(warmth);
        let currents = |pair: [Saturation; 2]| pair.map(|current| current.at(warmth));
        let (emitter_layer, emitter) = self.emitter_layer.at(warmth, self.knee);
        let (collector_layer, collector) = self.collector_layer.at(warmth, self.knee);
        let (substrate_layer, substrate) = self.substrate_layer.at(warmth, self.knee);
        let [cje, cjc, cjep, cjcp] = self.capacitances;
        let [first, second, drift] = self.avalanche;
        let [drift_voltage, drift_exponent] = self.drift_voltage;
        let [knee, knee_exponent] = self.forward_knee;
        let doping = warmth.saturation_log(self.transport.energy, self.transport.exponent).exp();
        VbicLaw {
            thermal: warmth.thermal_voltage(),
            collector: ohmic(self.collector),
            base: ohmic(self.base),
            emitter: ohmic(self.emitter),
            substrate: ohmic(self.substrate),
            inner_base: ohmic(self.inner_base),
            parasitic_base: ohmic(self.parasitic_base),
            epitaxial: Collector {
                conductance: ohmic(self.epitaxial),
                drift_voltage: (drift_voltage > 0.0)
                    .then(|| warmth.power(drift_exponent) * drift_voltage),
                doping: doping * self.doping,
                high_field: self.high_field,
                charge: self.epitaxial_charge,
            },
            transport: self.transport.at(warmth),
            reverse: self.asymmetry.at(warmth).times(self.transport.at(warmth).saturation),
            base_emitter: currents(self.base_emitter),
            base_collector: currents(self.base_collector),
            parasitic: self.parasitic.at(warmth),
            parasitic_emitter: currents(self.parasitic_emitter),
            parasitic_collector: currents(self.parasitic_collector),
            inner_share: self.inner_share,
            parasitic_share: self.parasitic_share,
            inverse_early: self.early.map(inverse),
            inverse_knee: [
                if knee > 0.0 { warmth.power(-knee_exponent) / knee } else { Dual::constant(0.0) },
                Dual::constant(inverse(self.reverse_knee)),
                Dual::constant(inverse(self.parasitic_knee)),
            ],
            knee_exponent: self.knee_exponent,
            gummel_poon: self.gummel_poon,
            avalanche: (first > 0.0).then(|| Avalanche {
                first,
                second: warmth.polynomial([drift, 0.0]) * second,
                exponent: self.collector_layer.grading - 1.0,
            }),
            breakdown: self.breakdown.at(warmth),
            emitter_layer,
            collector_layer,
            substrate_layer,
            capacitances: [emitter * cje, collector * cjc, collector * cjep, substrate * cjcp],
            substrate_overlap: self.substrate_overlap,
            transit: self.transit,
        }
    }
}

fn capacitances(r: &mut Reader<'_>) -> SimResult<[f64; 4]> {
    Ok([
        r.magnitude(&["cje"], 0.0)?,
        r.magnitude(&["cjc"], 0.0)?,
        r.magnitude(&["cjep"], 0.0)?,
        r.magnitude(&["cjcp"], 0.0)?,
    ])
}

/// The reciprocal, or zero for an effect that is switched off by zero.
fn inverse(value: f64) -> f64 {
    if value > 0.0 { 1.0 / value } else { 0.0 }
}
