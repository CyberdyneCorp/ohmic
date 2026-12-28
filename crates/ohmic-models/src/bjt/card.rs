//! Parameters of the bipolar transistor.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::epilayer::LayerCard;
use crate::params::{Reader, check_kind};
use crate::physics::{CELSIUS, Heating};

/// A parameter with linear and quadratic temperature coefficients.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drift {
    pub(super) nominal: f64,
    pub(super) first: f64,
    pub(super) second: f64,
}

impl Drift {
    /// Reads the coefficients that belong to a nominal value.
    fn read(
        reader: &mut Reader<'_>,
        nominal: f64,
        first: &[&'static str],
        second: &'static str,
    ) -> SimResult<Self> {
        Ok(Self { nominal, first: reader.or(first, 0.0)?, second: reader.or(&[second], 0.0)? })
    }

    /// The value at the device temperature.
    pub(super) fn at(self, heating: Heating) -> f64 {
        self.nominal * heating.polynomial(self.first, self.second)
    }

    /// Whether a temperature coefficient is given.
    pub(super) fn drifts(self) -> bool {
        self.first != 0.0 || self.second != 0.0
    }
}

/// A saturation current with its emission coefficient.
///
/// Its own coefficients apply to the exponent for `tlev=3`: the current is
/// then raised to the power `1 + first ΔT + second ΔT²`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Junction {
    pub(super) current: Drift,
    pub(super) emission: Drift,
}

/// A depletion capacitance.
#[derive(Clone, Copy, Debug)]
pub(super) struct Layer {
    pub(super) capacitance: f64,
    pub(super) potential: f64,
    pub(super) grading: Drift,
    /// Temperature coefficients of capacitance and potential for `tlevc=1`.
    pub(super) capacitance_drift: f64,
    pub(super) potential_drift: f64,
}

/// Parameters of a `.model` card of type `npn` or `pnp`.
#[derive(Debug)]
pub(crate) struct BjtCard {
    /// 1 for npn, -1 for pnp.
    pub(super) polarity: f64,
    /// Whether the substrate junction is at the collector; otherwise it is at the base.
    pub(super) vertical: bool,
    pub(super) transport: Junction,
    pub(super) reverse_emission: Drift,
    /// Separate saturation currents of the base-emitter and base-collector junctions.
    pub(super) split: Option<[f64; 2]>,
    pub(super) leakage_be: Junction,
    pub(super) leakage_bc: Junction,
    pub(super) substrate: Junction,
    pub(super) forward_beta: Drift,
    pub(super) reverse_beta: Drift,
    pub(super) beta_exponent: f64,
    /// Early voltages and knee currents; zero means none.
    pub(super) forward_early: Drift,
    pub(super) reverse_early: Drift,
    pub(super) forward_knee: Drift,
    pub(super) reverse_knee: Drift,
    pub(super) knee_exponent: f64,
    pub(super) base_resistance: Drift,
    pub(super) least_base_resistance: Drift,
    pub(super) half_resistance_current: Drift,
    pub(super) collector_resistance: Drift,
    pub(super) emitter_resistance: Drift,
    /// Behind quasi-saturation.
    pub(super) epilayer: Option<LayerCard>,
    pub(super) layer_be: Layer,
    pub(super) layer_bc: Layer,
    pub(super) layer_substrate: Layer,
    /// Fraction of the base-collector capacitance at the internal base.
    pub(super) internal_fraction: f64,
    pub(super) knee: f64,
    pub(super) forward_transit: Drift,
    pub(super) reverse_transit: Drift,
    pub(super) transit_bias: f64,
    pub(super) transit_voltage: f64,
    pub(super) transit_current: Drift,
    /// Excess phase at the frequency `1 / (2 pi tf)`, in degrees.
    pub(super) excess_phase: f64,
    pub(super) energy: f64,
    pub(super) saturation_exponent: f64,
    pub(super) current_law: i32,
    pub(super) capacitance_law: i32,
    pub(super) tnom: Option<f64>,
    pub(super) flicker: f64,
    pub(super) flicker_exponent: f64,
}

/// Ratio of transconductance times delay and `vtf` in the published transit-time formula.
const TRANSIT_VOLTAGE_SCALE: f64 = 1.44;

impl BjtCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &["npn", "pnp"])?;
        let polarity = if card.kind == "npn" { 1.0 } else { -1.0 };
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        let level = r.or(&["level"], 1.0)?;
        if level != 1.0 {
            return Err(r.error(format!(
                "`level` = {level} is not supported; use 1, 4 or 9 for VBIC, or 8 for HICUM"
            )));
        }
        let substrate_at = r.number(&["subs"])?;
        if substrate_at.is_some_and(|at| at != 1.0 && at != -1.0) {
            return Err(r.error("`subs` must be 1 (vertical) or -1 (lateral)"));
        }
        let (transport, reverse_emission, split) = transport(r)?;
        let is = transport.current.nominal;
        let (forward_beta, reverse_beta) = (
            drift(r, r_positive(&["bf"], 100.0), &["tbf1"], "tbf2")?,
            drift(r, r_positive(&["br"], 1.0), &["tbr1"], "tbr2")?,
        );
        let base = r.magnitude(&["rb"], 0.0)?;
        let card = Self {
            polarity,
            vertical: substrate_at.unwrap_or(polarity) > 0.0,
            transport,
            reverse_emission,
            split,
            leakage_be: leakage(r, is, &["ise", "c2"], ("ne", 1.5), LEAK_BE)?,
            leakage_bc: leakage(r, is, &["isc", "c4"], ("nc", 2.0), LEAK_BC)?,
            substrate: Junction {
                current: drift(r, r_magnitude(&["iss"]), &["tiss1"], "tiss2")?,
                emission: drift(r, r_positive(&["ns"], 1.0), &["tns1"], "tns2")?,
            },
            forward_beta,
            reverse_beta,
            beta_exponent: r.or(&["xtb"], 0.0)?,
            forward_early: drift(r, r_magnitude(&["vaf", "va"]), &["tvaf1"], "tvaf2")?,
            reverse_early: drift(r, r_magnitude(&["var", "vb"]), &["tvar1"], "tvar2")?,
            forward_knee: drift(r, r_magnitude(&["ikf", "ik"]), &["tikf1"], "tikf2")?,
            reverse_knee: drift(r, r_magnitude(&["ikr"]), &["tikr1"], "tikr2")?,
            knee_exponent: r.positive(&["nkf", "nk"], 0.5)?,
            base_resistance: Drift::read(r, base, &["trb1", "trb"], "trb2")?,
            least_base_resistance: {
                let least = r.magnitude(&["rbm"], base)?;
                Drift::read(r, least, &["trm1"], "trm2")?
            },
            half_resistance_current: drift(r, r_magnitude(&["irb"]), &["tirb1"], "tirb2")?,
            collector_resistance: drift(r, r_magnitude(&["rc"]), &["trc1", "trc"], "trc2")?,
            emitter_resistance: drift(r, r_magnitude(&["re"]), &["tre1", "tre"], "tre2")?,
            epilayer: LayerCard::read(r, polarity)?,
            layer_be: layer(r, &LAYER_BE)?,
            layer_bc: layer(r, &LAYER_BC)?,
            layer_substrate: layer(r, &LAYER_SUBSTRATE)?,
            internal_fraction: internal_fraction(r)?,
            knee: r.fraction(&["fc"], 0.5)?,
            forward_transit: drift(r, r_magnitude(&["tf"]), &["ttf1"], "ttf2")?,
            reverse_transit: drift(r, r_magnitude(&["tr"]), &["ttr1"], "ttr2")?,
            transit_bias: r.magnitude(&["xtf"], 0.0)?,
            transit_voltage: TRANSIT_VOLTAGE_SCALE * r.magnitude(&["vtf"], 0.0)?,
            transit_current: drift(r, r_magnitude(&["itf"]), &["titf1"], "titf2")?,
            excess_phase: r.magnitude(&["ptf"], 0.0)?,
            energy: r.or(&["eg"], 1.11)?,
            saturation_exponent: r.or(&["xti"], 3.0)?,
            current_law: r.choice(&["tlev"], &[0, 1, 3])?,
            capacitance_law: r.choice(&["tlevc"], &[0, 1])?,
            tnom: r.number(&["tnom", "tref"])?.map(|celsius| celsius + CELSIUS),
            flicker: r.magnitude(&["kf"], 0.0)?,
            flicker_exponent: r.or(&["af"], 1.0)?,
        };
        // The band gap only counts with `tlev=2`, which is refused above.
        for gap in ["gap1", "gap2"] {
            reader.number(&[gap])?;
        }
        reader.finish(&[])?;
        Ok(card)
    }

    /// Which internal nodes the transistor has: collector, base, emitter, the
    /// filter for excess phase and the end of the epitaxial layer.
    pub(super) fn nodes(&self) -> [bool; 5] {
        let given = |parameter: Drift| parameter.nominal > 0.0;
        [
            given(self.collector_resistance),
            given(self.base_resistance),
            given(self.emitter_resistance),
            self.excess_phase > 0.0 && given(self.forward_transit),
            self.epilayer.is_some(),
        ]
    }
}

/// How to read a nominal value: its names, its default and whether zero is allowed.
struct Nominal<'a>(&'a [&'static str], f64, bool);

fn r_positive<'a>(names: &'a [&'static str], default: f64) -> Nominal<'a> {
    Nominal(names, default, false)
}

fn r_magnitude<'a>(names: &'a [&'static str]) -> Nominal<'a> {
    Nominal(names, 0.0, true)
}

fn drift(
    r: &mut Reader<'_>,
    Nominal(names, default, zero_allowed): Nominal<'_>,
    first: &[&'static str],
    second: &'static str,
) -> SimResult<Drift> {
    let nominal =
        if zero_allowed { r.magnitude(names, default)? } else { r.positive(names, default)? };
    Drift::read(r, nominal, first, second)
}

/// Transport current, reverse emission coefficient and, if both are given, the
/// separate junction currents `ibe` and `ibc`.
fn transport(r: &mut Reader<'_>) -> SimResult<(Junction, Drift, Option<[f64; 2]>)> {
    let forward = Junction {
        current: drift(r, r_positive(&["is"], 1e-16), &["tis1"], "tis2")?,
        emission: drift(r, r_positive(&["nf"], 1.0), &["tnf1"], "tnf2")?,
    };
    let reverse_emission = drift(r, r_positive(&["nr"], 1.0), &["tnr1"], "tnr2")?;
    let split = match (r.number(&["ibe"])?, r.number(&["ibc"])?) {
        // One that is zero counts as not given.
        (None, None) | (Some(0.0), None) | (None, Some(0.0)) => None,
        (Some(be), Some(bc)) if be > 0.0 && bc > 0.0 => Some([be, bc]),
        _ => return Err(r.error("`ibe` and `ibc` must both be given and be greater than zero")),
    };
    Ok((forward, reverse_emission, split))
}

const LEAK_BE: [&str; 4] = ["tise1", "tise2", "tne1", "tne2"];
const LEAK_BC: [&str; 4] = ["tisc1", "tisc2", "tnc1", "tnc2"];

/// A leakage junction. As in SPICE2, a value above 1e-4 is a multiple of `is`.
fn leakage(
    r: &mut Reader<'_>,
    transport: f64,
    current: &[&'static str],
    (emission, default): (&'static str, f64),
    [current1, current2, emission1, emission2]: [&'static str; 4],
) -> SimResult<Junction> {
    let written = r.magnitude(current, 0.0)?;
    let amperes = if written > 1e-4 { written * transport } else { written };
    Ok(Junction {
        current: Drift::read(r, amperes, &[current1], current2)?,
        emission: drift(r, r_positive(&[emission], default), &[emission1], emission2)?,
    })
}

/// Parameter names and default grading coefficient of a depletion layer.
struct LayerNames {
    capacitance: &'static [&'static str],
    potential: &'static [&'static str],
    grading: &'static [&'static str],
    default_grading: f64,
    grading_drift: [&'static str; 2],
    drift: [&'static str; 2],
}

const LAYER_BE: LayerNames = LayerNames {
    capacitance: &["cje"],
    potential: &["vje", "pe"],
    grading: &["mje", "me"],
    default_grading: 0.33,
    grading_drift: ["tmje1", "tmje2"],
    drift: ["cte", "tvje"],
};
const LAYER_BC: LayerNames = LayerNames {
    capacitance: &["cjc"],
    potential: &["vjc", "pc"],
    grading: &["mjc", "mc"],
    default_grading: 0.33,
    grading_drift: ["tmjc1", "tmjc2"],
    drift: ["ctc", "tvjc"],
};
const LAYER_SUBSTRATE: LayerNames = LayerNames {
    capacitance: &["cjs", "csub", "ccs"],
    potential: &["vjs", "ps"],
    grading: &["mjs", "ms"],
    default_grading: 0.0,
    grading_drift: ["tmjs1", "tmjs2"],
    drift: ["cts", "tvjs"],
};

fn layer(r: &mut Reader<'_>, names: &LayerNames) -> SimResult<Layer> {
    let grading = r.fraction(names.grading, names.default_grading)?;
    let [grading1, grading2] = names.grading_drift;
    Ok(Layer {
        capacitance: r.magnitude(names.capacitance, 0.0)?,
        potential: r.positive(names.potential, 0.75)?,
        grading: Drift::read(r, grading, &[grading1], grading2)?,
        capacitance_drift: r.or(&[names.drift[0]], 0.0)?,
        potential_drift: r.or(&[names.drift[1]], 0.0)?,
    })
}

fn internal_fraction(r: &mut Reader<'_>) -> SimResult<f64> {
    let fraction = r.or(&["xcjc"], 1.0)?;
    if (0.0..=1.0).contains(&fraction) {
        return Ok(fraction);
    }
    Err(r.error(format!("`xcjc` = {fraction} must be between 0 and 1")))
}
