//! The parameters of a BSIM4 card that do not depend on the size.
//!
//! Defaults and rules are those of `b4set.c`, `b4temp.c` and `b4check.c` of
//! BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0 of the UC Berkeley BSIM Research Group,
//! and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, ElementSpec, ModelCard};
use ohmic_models::kit::{CELSIUS, Reader};

use super::names::{normalised, too_new};
use super::oxide::Oxide;
use super::sized::{Defaults, SizedCard};
use crate::common::{Notes, Partition, note_card};
use crate::version::Bsim4;

/// A parsed card.
#[derive(Clone, Debug)]
pub(super) struct Card {
    pub(super) release: Bsim4,
    /// 1 for n-channel, -1 for p-channel.
    pub(super) polarity: f64,
    pub(super) choices: Choices,
    pub(super) given: Given,
    /// Temperature of the parameters in kelvin, if the card has its own.
    pub(super) nominal: Option<f64>,
    pub(super) oxide: Oxide,
    pub(super) offsets: Offsets,
    /// Parameters that depend on the size.
    pub(super) sized: SizedCard,
    pub(super) channel: ChannelCard,
    /// Overlap of the gate with source and drain (F per metre of width) and bulk
    /// (F per metre of length).
    pub(super) overlap: [f64; 3],
    /// Gate resistance and the layout of the contacts.
    pub(super) contacts: Contacts,
    pub(super) body: BodyNetwork,
    /// The source junction and the drain junction.
    pub(super) junctions: [JunctionCard; 2],
    /// Changes of the capacitance (1/K) and potential (V/K) of the bottom,
    /// sidewall and gate edge of both junctions with temperature.
    pub(super) junction_heating: [[f64; 2]; 3],
    /// Width at which trap-assisted tunnelling doubles, in metres: `jtweff`.
    pub(super) tunnelling_width: f64,
    pub(super) stress: StressCard,
    pub(super) well: WellCard,
    pub(super) noise: NoiseCard,
}

/// Choices between equations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Choices {
    /// `mobmod`.
    pub(super) mobility: i32,
    /// `capmod`.
    pub(super) charge: i32,
    /// `cvchargemod`: whether the charges change to subthreshold like the current.
    pub(super) unified_charge: bool,
    /// `diomod`.
    pub(super) diode: i32,
    /// `rdsmod`: whether the bias-dependent resistances lie outside the channel.
    pub(super) outer_resistance: bool,
    /// `rbodymod`, `rgatemod`, `geomod` and `rgeomod`, unless the element has its own.
    pub(super) body: i32,
    pub(super) gate: i32,
    pub(super) geometry: i32,
    pub(super) contacts: i32,
    /// `permod`: whether a perimeter includes the edge at the gate.
    pub(super) perimeter_with_gate: bool,
    /// `trnqsmod` and `acnqsmod`, unless the element has its own.
    pub(super) transient_nqs: i32,
    pub(super) small_signal_nqs: i32,
    /// `fnoimod` and `tnoimod`.
    pub(super) flicker: i32,
    pub(super) thermal: i32,
    /// `mtrlmod` and `mtrlcompatmod`: whether the materials are not oxide on
    /// silicon, and whether the card still gives the thickness itself.
    pub(super) other_materials: bool,
    pub(super) thickness_given: bool,
    /// `igcmod` and `igbmod`.
    pub(super) gate_current: i32,
    pub(super) bulk_current: bool,
    /// `gidlmod`.
    pub(super) band_tunnelling: i32,
    /// `tempmod`.
    pub(super) temperature: i32,
    /// `binunit=1`.
    pub(super) micrometres: bool,
}

/// Which parameters the card gives, where that alone changes an equation.
#[derive(Clone, Copy, Debug)]
pub(super) struct Given {
    pub(super) vth0: bool,
    pub(super) vfb: bool,
    pub(super) k1: bool,
    pub(super) k2: bool,
    pub(super) ndep: bool,
    pub(super) nsub: bool,
    pub(super) phig: bool,
    pub(super) gamma1: bool,
    pub(super) gamma2: bool,
    pub(super) vbx: bool,
    pub(super) pigcd: bool,
    pub(super) vtl: bool,
    pub(super) lambda: bool,
    pub(super) cf: bool,
}

/// How a difference between drawn and effective size depends on the size:
/// `add + a / L^l + b / W^w + c / (L^l W^w)`, in metres.
#[derive(Clone, Copy, Debug)]
pub(super) struct SizeLaw {
    pub(super) factors: [f64; 3],
    pub(super) exponents: [f64; 2],
}

impl SizeLaw {
    /// The part that depends on the size.
    pub(super) fn at(&self, length: f64, width: f64) -> f64 {
        let (length, width) = (length.powf(self.exponents[0]), width.powf(self.exponents[1]));
        let [by_length, by_width, by_area] = self.factors;
        by_length / length + by_width / width + by_area / (length * width)
    }
}

/// From the drawn size to the effective ones, in metres.
#[derive(Clone, Copy, Debug)]
pub(super) struct Offsets {
    /// Added to the drawn length and width: `xl`, `xw`.
    pub(super) drawn: [f64; 2],
    /// Diffusion at each side for the current: `lint`, `wint`.
    pub(super) current: [f64; 2],
    /// The same for charges: `dlc`, `dwc`.
    pub(super) charge: [f64; 2],
    /// The same for the width of the junctions: `dwj`.
    pub(super) junction: f64,
    /// Overlap of the gate for tunnelling into source and drain: `dlcig`, `dlcigd`.
    pub(super) tunnelling: [f64; 2],
    /// Dependences of length and width on the size, for current and charges.
    pub(super) length: [SizeLaw; 2],
    pub(super) width: [SizeLaw; 2],
}

/// Parameters of the current that are the same for every size.
#[derive(Clone, Copy, Debug)]
pub(super) struct ChannelCard {
    /// Dependence of the offsets of the threshold on the length in V m.
    pub(super) voffl: f64,
    pub(super) voffcvl: f64,
    /// Length dependence of `pdits` in 1/m.
    pub(super) pditsl: f64,
    /// Lowest resistances: of both sides, of the source and of the drain.
    pub(super) rdswmin: f64,
    pub(super) rswmin: f64,
    pub(super) rdwmin: f64,
    /// Back-scattering length in metres.
    pub(super) lc: f64,
    /// Division of the channel charge between source and drain.
    pub(super) partition: Option<Partition>,
    /// Lower bound of the bulk factor of tunnelling at the drain, V³.
    pub(super) gidlclamp: f64,
}

/// Resistance of the gate, and the layout of source and drain, in metres.
#[derive(Clone, Copy, Debug)]
pub(super) struct Contacts {
    /// Sheet resistance of the gate in ohm.
    pub(super) rshg: f64,
    pub(super) xgw: f64,
    pub(super) xgl: f64,
    pub(super) ngcon: i32,
    /// Sheet resistance of source and drain in ohm.
    pub(super) rsh: f64,
    /// From the middle of a contact to the gate, and to the isolation.
    pub(super) dmcg: f64,
    pub(super) dmci: f64,
    /// From the middle of the diffusion to the gate.
    pub(super) dmdg: f64,
    /// Offset of the contact in test structures.
    pub(super) dmcgt: f64,
}

/// A resistance `r0 exp(l ln L + w ln W + n ln NF)`, with the size in µm.
#[derive(Clone, Copy, Debug)]
pub(super) struct ScaledResistance {
    pub(super) value: f64,
    pub(super) exponents: [f64; 3],
}

impl ScaledResistance {
    pub(super) fn at(&self, logarithms: [f64; 3]) -> f64 {
        let exponent: f64 = self.exponents.iter().zip(logarithms).map(|(a, b)| a * b).sum();
        self.value * exponent.exp()
    }
}

/// Resistances of the bulk.
#[derive(Clone, Copy, Debug)]
pub(super) struct BodyNetwork {
    /// `rbdb`, `rbpb`, `rbsb`, `rbps` and `rbpd` for `rbodymod=1`, in ohm.
    pub(super) terminal_to_drain: f64,
    pub(super) to_terminal: f64,
    pub(super) terminal_to_source: f64,
    pub(super) to_source: f64,
    pub(super) to_drain: f64,
    /// The laws for `rbodymod=2`: `rbps0`, `rbpd0`, then the parallel pairs
    /// `rbpbx0` and `rbpby0`, `rbsbx0` and `rbsby0`, `rbdbx0` and `rbdby0`.
    pub(super) scaled_to_source: ScaledResistance,
    pub(super) scaled_to_drain: ScaledResistance,
    pub(super) scaled_to_terminal: [ScaledResistance; 2],
    pub(super) scaled_terminal_to_source: [ScaledResistance; 2],
    pub(super) scaled_terminal_to_drain: [ScaledResistance; 2],
    /// How many of the five resistances the card describes: 1, 3 or 5.
    pub(super) described: usize,
    /// Conductance beside each resistance in S.
    pub(super) gbmin: f64,
}

/// The junction of source or drain. Triples are for the bottom, the sidewall
/// and the edge at the gate.
#[derive(Clone, Copy, Debug)]
pub(super) struct JunctionCard {
    pub(super) names: &'static JunctionNames,
    /// Saturation current in A/m² and A/m.
    pub(super) saturation: [f64; 3],
    pub(super) emission: f64,
    /// Exponent of temperature.
    pub(super) growth: f64,
    /// Capacitance in F/m² and F/m, potential in volts and grading.
    pub(super) capacitance: [f64; 3],
    pub(super) potential: [f64; 3],
    pub(super) grading: [f64; 3],
    /// Currents in amperes, zero or more, beyond which the exponentials become straight.
    pub(super) forward_limit: f64,
    pub(super) reverse_limit: f64,
    /// Factor and voltage of the breakdown, zero or more.
    pub(super) breakdown_factor: f64,
    pub(super) breakdown: f64,
    /// Trap-assisted tunnelling: current density, emission, its change with
    /// temperature, exponent of temperature and voltage of the field.
    pub(super) tunnelling: [f64; 3],
    pub(super) tunnelling_emission: [f64; 3],
    pub(super) tunnelling_emission_heating: [f64; 3],
    pub(super) tunnelling_growth: [f64; 3],
    pub(super) tunnelling_voltage: [f64; 3],
}

/// Mechanical stress of the isolation around the transistor.
#[derive(Clone, Copy, Debug)]
pub(super) struct StressCard {
    pub(super) reference: [f64; 2],
    /// Added to the width in the laws below, in metres.
    pub(super) width: f64,
    /// Effect on the mobility (m) and the velocity, with its dependences.
    pub(super) mobility: f64,
    pub(super) velocity: f64,
    pub(super) mobility_heating: f64,
    pub(super) mobility_law: SizeLaw,
    /// Effect on the threshold (V m).
    pub(super) threshold: f64,
    pub(super) threshold_law: SizeLaw,
    /// Effect on `k2` and `eta0`, with the exponent of the threshold law.
    pub(super) body: [f64; 2],
    pub(super) barrier: [f64; 2],
}

/// Doping near the edge of a well.
#[derive(Clone, Copy, Debug)]
pub(super) struct WellCard {
    /// `wpemod`.
    pub(super) active: bool,
    pub(super) web: f64,
    pub(super) wec: f64,
    /// Reference distance in metres.
    pub(super) reference: f64,
}

/// Parameters of the noise.
#[derive(Clone, Copy, Debug)]
pub(super) struct NoiseCard {
    pub(super) noia: f64,
    pub(super) noib: f64,
    pub(super) noic: f64,
    /// Field of saturation in V/m.
    pub(super) em: f64,
    pub(super) ef: f64,
    pub(super) af: f64,
    pub(super) kf: f64,
    /// Shorter than the effective length by twice this, in metres.
    pub(super) lintnoi: f64,
    pub(super) ntnoi: f64,
    pub(super) tnoia: f64,
    pub(super) tnoib: f64,
    pub(super) rnoia: f64,
    pub(super) rnoib: f64,
    /// Correlation between the noise of channel and gate, and its growth.
    pub(super) rnoic: f64,
    pub(super) tnoic: f64,
    /// Lowest ratio of drain current to effective voltage in A/V.
    pub(super) idovvds: f64,
}

impl Card {
    /// Reads `card` for `release` on behalf of the element `name`.
    pub(super) fn read(name: &str, card: &ModelCard, release: Bsim4) -> SimResult<Self> {
        Self::parse(name, &normalised(card, release), release, |_| ())
    }

    /// Like [`Self::read`]. Adds the parameters without an effect to `warnings`,
    /// and the values that are replaced to `notes`.
    pub(super) fn read_first(
        spec: &ElementSpec,
        card: &ModelCard,
        release: Bsim4,
        warnings: &mut Vec<BuildWarning>,
        notes: &mut Notes,
    ) -> SimResult<Self> {
        let seen = normalised(card, release);
        let parsed = Self::parse(&spec.name, &seen, release, |reader| {
            note_card(spec, &seen, reader, warnings);
        })?;
        warnings.extend(too_new(spec, card, release));
        warnings.extend(without_effect(spec, &seen));
        for (name, taken) in parsed.limited() {
            if let Some(given) = seen.params.number(name) {
                notes.compare(name, given, taken);
            }
        }
        Ok(parsed)
    }

    fn parse(
        name: &str,
        card: &ModelCard,
        release: Bsim4,
        at_end: impl FnOnce(&Reader<'_>),
    ) -> SimResult<Self> {
        let mut reader = Reader::model(name, card);
        let r = &mut reader;
        // They were used before: to choose the model, and for source and drain.
        r.number(&["level"])?;
        // `version` can be a text such as 4.8.1, which is no mistake here.
        let _ = r.number(&["version"]);
        for name in USED_BEFORE.iter().chain(&IGNORED) {
            r.number(&[*name])?;
        }
        let n_channel = card.kind == "nmos";
        let polarity = if n_channel { 1.0 } else { -1.0 };
        let given = Given::of(card);
        let choices = Choices::read(r, release)?;
        let sized =
            SizedCard::read(r, Defaults { n_channel, mobility_law: choices.mobility, release })?;
        let oxide = Oxide::read(r, &choices, polarity, release)?;
        let offsets = Offsets::read(r)?;
        let parsed = Self {
            release,
            polarity,
            choices,
            given,
            nominal: r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS),
            overlap: overlaps(r, card, &oxide, &offsets, &sized)?,
            oxide,
            offsets,
            channel: ChannelCard::read(r)?,
            contacts: Contacts::read(r)?,
            body: BodyNetwork::read(r, card)?,
            junctions: [
                JunctionCard::read(r, &SOURCE, choices.diode, release)?,
                JunctionCard::read(r, &DRAIN, choices.diode, release)?,
            ],
            junction_heating: [
                [r.or(&["tcj"], 0.0)?, r.or(&["tpb"], 0.0)?],
                [r.or(&["tcjsw"], 0.0)?, r.or(&["tpbsw"], 0.0)?],
                [r.or(&["tcjswg"], 0.0)?, r.or(&["tpbswg"], 0.0)?],
            ],
            tunnelling_width: r.or(&["jtweff"], 0.0)?.max(0.0),
            stress: StressCard::read(r)?,
            well: WellCard::read(r)?,
            noise: NoiseCard::read(r, n_channel)?,
            sized,
        };
        at_end(&reader);
        Ok(parsed)
    }

    /// The parameters with a limited range, and the values that are used.
    fn limited(&self) -> impl Iterator<Item = (&'static str, f64)> {
        let noise = &self.noise;
        let others = [
            ("jtweff", self.tunnelling_width),
            ("lc", self.channel.lc),
            ("rsh", self.contacts.rsh),
            ("wlod", self.stress.width),
            ("kvsat", self.stress.velocity),
            ("ntnoi", noise.ntnoi),
            ("tnoia", noise.tnoia),
            ("tnoib", noise.tnoib),
            ("tnoic", noise.tnoic),
            ("rnoia", noise.rnoia),
            ("rnoib", noise.rnoib),
            ("rnoic", noise.rnoic),
        ];
        self.junctions.iter().flat_map(JunctionCard::limited).chain(others)
    }
}

/// Tunnelling into source and drain together, which the parameters for one of
/// them have taken over.
const USED_BEFORE: [&str; 12] = [
    "aigsd", "laigsd", "waigsd", "paigsd", "bigsd", "lbigsd", "wbigsd", "pbigsd", "cigsd",
    "lcigsd", "wcigsd", "pcigsd",
];

/// Parameters whose effect Berkeley's code works out and then overwrites.
const IGNORED: [&str; 4] = ["ku0we", "lku0we", "wku0we", "pku0we"];

/// Warnings about what a card asks for without an effect.
fn without_effect(spec: &ElementSpec, card: &ModelCard) -> Vec<BuildWarning> {
    let warning = |parameter: &str, message: String| BuildWarning {
        instance: spec.name.clone(),
        model: Some(card.name.clone()),
        parameter: parameter.to_owned(),
        message,
    };
    let given = |name: &str| card.params.number(name).is_some_and(|value| value != 0.0);
    let mut warnings = Vec::new();
    for name in IGNORED.into_iter().filter(|name| given(name)) {
        warnings.push(warning(name, format!("`{name}` has no effect, as in ngspice 47")));
    }
    warnings
}

/// Overlaps of the gate with source, drain and bulk. Those that the card does
/// not give follow from the length of the overlap.
fn overlaps(
    r: &mut Reader<'_>,
    card: &ModelCard,
    oxide: &Oxide,
    offsets: &Offsets,
    sized: &SizedCard,
) -> SimResult<[f64; 3]> {
    let bases = sized.bases();
    let length = offsets.charge[0];
    let has_length = card.params.get("dlc").is_some() && length > 0.0;
    let side = |diffused: f64| {
        if has_length {
            length * oxide.capacitance - diffused
        } else {
            0.6 * bases.xj * oxide.capacitance
        }
    };
    let bulk = 2.0 * offsets.charge[1] * oxide.capacitance;
    Ok([
        r.or(&["cgso"], side(bases.cgsl))?,
        r.or(&["cgdo"], side(bases.cgdl))?,
        r.or(&["cgbo"], bulk)?,
    ])
}

impl Choices {
    fn read(r: &mut Reader<'_>, release: Bsim4) -> SimResult<Self> {
        const FIRST: &[i32] = &[0, 1, 2, 3, 4, 5, 6];
        let up_to = |last: usize| &FIRST[..=last];
        let (laws, thermal, heat) = match release {
            Bsim4::V4_5 => (up_to(2), up_to(1), up_to(2)),
            Bsim4::V4_6 => (up_to(3), up_to(1), up_to(3)),
            Bsim4::V4_7 => (up_to(3), up_to(2), up_to(3)),
            Bsim4::V4_8 => (up_to(6), up_to(2), up_to(3)),
        };
        // Whether the range of parameters is reported: here it always is.
        r.choice(&["paramchk"], &[0, 1])?;
        // The first number is the default.
        Ok(Self {
            mobility: r.choice(&["mobmod"], laws)?,
            charge: r.choice(&["capmod"], &[2, 0, 1])?,
            unified_charge: r.choice(&["cvchargemod"], &[0, 1])? == 1,
            diode: r.choice(&["diomod"], &[1, 0, 2])?,
            outer_resistance: r.choice(&["rdsmod"], &[0, 1])? == 1,
            body: r.choice(&["rbodymod"], &[0, 1, 2])?,
            gate: r.choice(&["rgatemod"], &[0, 1, 2, 3])?,
            geometry: r.choice(&["geomod"], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10])?,
            contacts: if release < Bsim4::V4_8 { r.choice(&["rgeomod"], &[0, 1])? } else { 0 },
            perimeter_with_gate: r.choice(&["permod"], &[1, 0])? == 1,
            transient_nqs: r.choice(&["trnqsmod"], &[0, 1])?,
            small_signal_nqs: r.choice(&["acnqsmod"], &[0, 1])?,
            flicker: r.choice(&["fnoimod"], &[1, 0])?,
            thermal: r.choice(&["tnoimod"], thermal)?,
            other_materials: r.choice(&["mtrlmod"], &[0, 1])? == 1,
            thickness_given: r.choice(&["mtrlcompatmod"], &[0, 1])? == 1,
            gate_current: r.choice(&["igcmod"], &[0, 1, 2])?,
            bulk_current: r.choice(&["igbmod"], &[0, 1])? == 1,
            band_tunnelling: r.choice(&["gidlmod"], &[0, 1])?,
            temperature: r.choice(&["tempmod"], heat)?,
            micrometres: r.or(&["binunit"], 1.0)? == 1.0,
        })
    }
}

impl Given {
    fn of(card: &ModelCard) -> Self {
        let given = |name| card.params.get(name).is_some();
        Self {
            vth0: given("vth0"),
            vfb: given("vfb"),
            k1: given("k1"),
            k2: given("k2"),
            ndep: given("ndep"),
            nsub: given("nsub"),
            phig: given("phig"),
            gamma1: given("gamma1"),
            gamma2: given("gamma2"),
            vbx: given("vbx"),
            pigcd: given("pigcd"),
            vtl: given("vtl"),
            lambda: given("lambda"),
            cf: given("cf"),
        }
    }
}

impl Offsets {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let lengths = [r.or(&["lln"], 1.0)?, r.or(&["lwn"], 1.0)?];
        let widths = [r.or(&["wln"], 1.0)?, r.or(&["wwn"], 1.0)?];
        let mut law = |names: [&'static str; 3], exponents| -> SimResult<SizeLaw> {
            let [by_length, by_width, by_area] = names;
            let factors =
                [r.or(&[by_length], 0.0)?, r.or(&[by_width], 0.0)?, r.or(&[by_area], 0.0)?];
            Ok(SizeLaw { factors, exponents })
        };
        let length = [law(["ll", "lw", "lwl"], lengths)?, law(["llc", "lwc", "lwlc"], lengths)?];
        let width = [law(["wl", "ww", "wwl"], widths)?, law(["wlc", "wwc", "wwlc"], widths)?];
        let current = [r.or(&["lint"], 0.0)?, r.or(&["wint"], 0.0)?];
        // The binning uses them; the choice was made before.
        for name in ["lmin", "lmax", "wmin", "wmax"] {
            r.number(&[name])?;
        }
        let tunnelling = [r.or(&["dlcig"], 0.0)?, r.or(&["dlcigd"], 0.0)?];
        Ok(Self {
            drawn: [r.or(&["xl"], 0.0)?, r.or(&["xw"], 0.0)?],
            current,
            charge: [r.or(&["dlc"], current[0])?, r.or(&["dwc"], 0.0)?],
            junction: r.or(&["dwj"], 0.0)?,
            tunnelling,
            length,
            width,
        })
    }
}

impl ChannelCard {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            voffl: r.or(&["voffl"], 0.0)?,
            voffcvl: r.or(&["voffcvl"], 0.0)?,
            pditsl: r.magnitude(&["pditsl"], 0.0)?,
            rdswmin: r.or(&["rdswmin"], 0.0)?,
            rswmin: r.or(&["rswmin"], 0.0)?,
            rdwmin: r.or(&["rdwmin"], 0.0)?,
            lc: r.or(&["lc"], 5e-9)?.max(0.0),
            partition: Partition::of(r.or(&["xpart"], 0.0)?),
            gidlclamp: r.or(&["gidlclamp"], -1e-5)?,
        })
    }
}

impl Contacts {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            rshg: r.or(&["rshg"], 0.1)?,
            xgw: r.or(&["xgw"], 0.0)?,
            xgl: r.or(&["xgl"], 0.0)?,
            ngcon: r.choice(&["ngcon"], &[1, 2])?,
            rsh: r.or(&["rsh"], 0.0)?.max(0.0),
            dmcg: r.or(&["dmcg"], 0.0)?,
            dmci: r.or(&["dmci"], 0.0)?,
            dmdg: r.or(&["dmdg"], 0.0)?,
            dmcgt: r.or(&["dmcgt"], 0.0)?,
        })
    }
}

impl BodyNetwork {
    fn read(r: &mut Reader<'_>, card: &ModelCard) -> SimResult<Self> {
        let given = |name| card.params.get(name).is_some();
        let described = if !given("rbps0") || !given("rbpd0") {
            1
        } else if (!given("rbsbx0") && !given("rbsby0")) || (!given("rbdbx0") && !given("rbdby0")) {
            3
        } else {
            5
        };
        let mut law = |value, default, exponents: [&'static str; 3]| -> SimResult<_> {
            let [length, width, fingers] = exponents;
            Ok(ScaledResistance {
                value: r.positive(&[value], default)?,
                exponents: [r.or(&[length], 0.0)?, r.or(&[width], 0.0)?, r.or(&[fingers], 0.0)?],
            })
        };
        let x = ["rbsdbxl", "rbsdbxw", "rbsdbxnf"];
        let y = ["rbsdbyl", "rbsdbyw", "rbsdbynf"];
        let scaled_to_terminal = [
            law("rbpbx0", 100.0, ["rbpbxl", "rbpbxw", "rbpbxnf"])?,
            law("rbpby0", 100.0, ["rbpbyl", "rbpbyw", "rbpbynf"])?,
        ];
        Ok(Self {
            scaled_to_source: law("rbps0", 50.0, ["rbpsl", "rbpsw", "rbpsnf"])?,
            scaled_to_drain: law("rbpd0", 50.0, ["rbpdl", "rbpdw", "rbpdnf"])?,
            scaled_to_terminal,
            scaled_terminal_to_source: [law("rbsbx0", 100.0, x)?, law("rbsby0", 100.0, y)?],
            scaled_terminal_to_drain: [law("rbdbx0", 100.0, x)?, law("rbdby0", 100.0, y)?],
            described,
            terminal_to_drain: r.or(&["rbdb"], 50.0)?,
            to_terminal: r.or(&["rbpb"], 50.0)?,
            terminal_to_source: r.or(&["rbsb"], 50.0)?,
            to_source: r.or(&["rbps"], 50.0)?,
            to_drain: r.or(&["rbpd"], 50.0)?,
            gbmin: r.or(&["gbmin"], 1e-12)?,
        })
    }
}

/// The names of the parameters of one junction.
#[derive(Debug)]
pub(super) struct JunctionNames {
    saturation: [&'static str; 3],
    emission: &'static str,
    growth: &'static str,
    pub(super) capacitance: [&'static str; 3],
    pub(super) potential: [&'static str; 3],
    grading: [&'static str; 3],
    forward_limit: &'static str,
    reverse_limit: &'static str,
    breakdown_factor: &'static str,
    breakdown: &'static str,
    tunnelling: [&'static str; 3],
    tunnelling_emission: [&'static str; 3],
    tunnelling_emission_heating: [&'static str; 3],
    tunnelling_growth: [&'static str; 3],
    tunnelling_voltage: [&'static str; 3],
}

const SOURCE: JunctionNames = JunctionNames {
    saturation: ["jss", "jsws", "jswgs"],
    emission: "njs",
    growth: "xtis",
    capacitance: ["cjs", "cjsws", "cjswgs"],
    potential: ["pbs", "pbsws", "pbswgs"],
    grading: ["mjs", "mjsws", "mjswgs"],
    forward_limit: "ijthsfwd",
    reverse_limit: "ijthsrev",
    breakdown_factor: "xjbvs",
    breakdown: "bvs",
    tunnelling: ["jtss", "jtssws", "jtsswgs"],
    tunnelling_emission: ["njts", "njtssw", "njtsswg"],
    tunnelling_emission_heating: ["tnjts", "tnjtssw", "tnjtsswg"],
    tunnelling_growth: ["xtss", "xtssws", "xtsswgs"],
    tunnelling_voltage: ["vtss", "vtssws", "vtsswgs"],
};

const DRAIN: JunctionNames = JunctionNames {
    saturation: ["jsd", "jswd", "jswgd"],
    emission: "njd",
    growth: "xtid",
    capacitance: ["cjd", "cjswd", "cjswgd"],
    potential: ["pbd", "pbswd", "pbswgd"],
    grading: ["mjd", "mjswd", "mjswgd"],
    forward_limit: "ijthdfwd",
    reverse_limit: "ijthdrev",
    breakdown_factor: "xjbvd",
    breakdown: "bvd",
    tunnelling: ["jtsd", "jtsswd", "jtsswgd"],
    tunnelling_emission: ["njtsd", "njtsswd", "njtsswgd"],
    tunnelling_emission_heating: ["tnjtsd", "tnjtsswd", "tnjtsswgd"],
    tunnelling_growth: ["xtsd", "xtsswd", "xtsswgd"],
    tunnelling_voltage: ["vtsd", "vtsswd", "vtsswgd"],
};

impl JunctionCard {
    /// Reads the junction with these `names`, for `diomod` of `diode`.
    fn read(
        r: &mut Reader<'_>,
        names: &'static JunctionNames,
        diode: i32,
        release: Bsim4,
    ) -> SimResult<Self> {
        /// Three parameters with their defaults.
        fn three(
            r: &mut Reader<'_>,
            names: [&'static str; 3],
            [bottom, sidewall, gate]: [f64; 3],
        ) -> SimResult<[f64; 3]> {
            Ok([r.or(&[names[0]], bottom)?, r.or(&[names[1]], sidewall)?, r.or(&[names[2]], gate)?])
        }
        let capacitance = three(r, names.capacitance, [5e-4, 5e-10, 5e-10])?;
        let tunnelling_voltage = three(r, names.tunnelling_voltage, [10.0; 3])?;
        if tunnelling_voltage.iter().any(|&volts| volts < 0.0) {
            return Err(r.error(format!("`{}` must be zero or more", names.tunnelling_voltage[0])));
        }
        // Version 4.5 takes the default in place of zero and less, later ones zero.
        let mut above_zero = |name, default| -> SimResult<f64> {
            let value = r.or(&[name], default)?;
            let least = if release == Bsim4::V4_5 { default } else { 0.0 };
            Ok(if value > 0.0 { value } else { least })
        };
        let forward_limit = above_zero(names.forward_limit, 0.1)?;
        let reverse_limit = above_zero(names.reverse_limit, 0.1)?;
        let breakdown = above_zero(names.breakdown, 10.0)?;
        let breakdown_factor = above_zero(names.breakdown_factor, 1.0)?;
        // With `diomod=0` that version takes a factor of zero as it is.
        let is_off = diode == 0 && r.number(&[names.breakdown_factor])? == Some(0.0);
        Ok(Self {
            names,
            saturation: three(r, names.saturation, [1e-4, 0.0, 0.0])?.map(|value| value.max(0.0)),
            emission: r.or(&[names.emission], 1.0)?.max(0.1),
            growth: r.or(&[names.growth], 3.0)?,
            // Only that of the sidewall may not be negative.
            capacitance: [capacitance[0], capacitance[1].max(0.0), capacitance[2]],
            potential: three(r, names.potential, [1.0; 3])?.map(|volts| volts.max(0.1)),
            grading: three(r, names.grading, [0.5, 0.33, 0.33])?.map(|power| power.min(0.99)),
            forward_limit,
            reverse_limit,
            breakdown_factor: if is_off { 0.0 } else { breakdown_factor },
            breakdown,
            tunnelling: three(r, names.tunnelling, [0.0; 3])?,
            tunnelling_emission: three(r, names.tunnelling_emission, [20.0; 3])?,
            tunnelling_emission_heating: three(r, names.tunnelling_emission_heating, [0.0; 3])?,
            tunnelling_growth: three(r, names.tunnelling_growth, [0.02; 3])?,
            tunnelling_voltage,
        })
    }

    /// The parameters with a limited range, and the values that are used.
    fn limited(&self) -> impl Iterator<Item = (&'static str, f64)> {
        let names = self.names;
        let triples = [
            (names.saturation, self.saturation),
            (names.capacitance, self.capacitance),
            (names.potential, self.potential),
            (names.grading, self.grading),
        ];
        let single = [
            (names.emission, self.emission),
            (names.forward_limit, self.forward_limit),
            (names.reverse_limit, self.reverse_limit),
            (names.breakdown_factor, self.breakdown_factor),
            (names.breakdown, self.breakdown),
        ];
        let triples = triples.into_iter().flat_map(|(names, values)| names.into_iter().zip(values));
        triples.chain(single)
    }
}

impl StressCard {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let mut law = |factors: [&'static str; 3], exponents: [&'static str; 2]| -> SimResult<_> {
            let [by_length, by_width, by_area] = factors;
            Ok(SizeLaw {
                factors: [
                    r.or(&[by_length], 0.0)?,
                    r.or(&[by_width], 0.0)?,
                    r.or(&[by_area], 0.0)?,
                ],
                exponents: [r.or(&[exponents[0]], 0.0)?, r.or(&[exponents[1]], 0.0)?],
            })
        };
        Ok(Self {
            mobility_law: law(["lku0", "wku0", "pku0"], ["llodku0", "wlodku0"])?,
            threshold_law: law(["lkvth0", "wkvth0", "pkvth0"], ["llodvth", "wlodvth"])?,
            reference: [r.positive(&["saref"], 1e-6)?, r.positive(&["sbref"], 1e-6)?],
            width: r.or(&["wlod"], 0.0)?.max(0.0),
            mobility: r.or(&["ku0"], 0.0)?,
            velocity: r.or(&["kvsat"], 0.0)?.clamp(-1.0, 1.0),
            mobility_heating: r.or(&["tku0"], 0.0)?,
            threshold: r.or(&["kvth0"], 0.0)?,
            body: [r.or(&["stk2"], 0.0)?, r.or(&["lodk2"], 1.0)?],
            barrier: [r.or(&["steta0"], 0.0)?, r.or(&["lodeta0"], 1.0)?],
        })
    }
}

impl WellCard {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            active: r.choice(&["wpemod"], &[0, 1])? == 1,
            web: r.or(&["web"], 0.0)?,
            wec: r.or(&["wec"], 0.0)?,
            reference: r.positive(&["scref"], 1e-6)?,
        })
    }
}

impl NoiseCard {
    fn read(r: &mut Reader<'_>, n_channel: bool) -> SimResult<Self> {
        let (noia, noib) = if n_channel { (6.25e41, 3.125e26) } else { (6.188e40, 1.5e25) };
        let mut magnitude =
            |name, default| -> SimResult<f64> { Ok(r.or(&[name], default)?.max(0.0)) };
        let (tnoia, tnoib) = (magnitude("tnoia", 1.5)?, magnitude("tnoib", 3.5)?);
        let (rnoia, rnoib) = (magnitude("rnoia", 0.577)?, magnitude("rnoib", 0.5164)?);
        let (tnoic, rnoic) = (magnitude("tnoic", 0.0)?, magnitude("rnoic", 0.395)?);
        let ntnoi = magnitude("ntnoi", 1.0)?;
        Ok(Self {
            noia: r.or(&["noia"], noia)?,
            noib: r.or(&["noib"], noib)?,
            noic: r.or(&["noic"], 8.75e9)?,
            em: r.or(&["em"], 4.1e7)?,
            ef: r.or(&["ef"], 1.0)?,
            af: r.or(&["af"], 1.0)?,
            kf: r.or(&["kf"], 0.0)?,
            lintnoi: r.or(&["lintnoi"], 0.0)?,
            ntnoi,
            tnoia,
            tnoib,
            rnoia,
            rnoib,
            rnoic,
            tnoic,
            idovvds: r.or(&["idovvds"], 1e-9)?,
        })
    }
}
