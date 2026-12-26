//! Parameters and equations of the transistor of Parker and Skellern.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use crate::dual::Dual;
use crate::gate_layer::GateLayer;
use crate::junction::{Depletion, diffusion, exponential};
use crate::params::{Reader, check_kind};
use crate::physics::{
    CELSIUS, Heating, InstanceTemperature, critical_voltage, require_potential, thermal_voltage,
};

/// Volts over which the depletion layer reaches the bottom of the channel.
const PINCH_WIDTH: f64 = 0.2;
/// Activation energy of the gate current in electronvolts, which the model fixes.
const GATE_ENERGY: f64 = 1.11;
/// Grading coefficient of the gate, which the model fixes.
const GRADING: f64 = 0.5;
/// Drives below this many volts carry no current.
const LEAST_DRIVE: f64 = 1e-30;

/// The voltages, the averages and the loss of current that a channel depends on.
pub(super) type State = [Dual<5>; 5];
/// Where the delayed quantities begin in [`State`], after `vgs` and `vgd`. Their
/// order is that of [`Flowing::targets`].
pub(super) const FIRST_DELAYED: usize = 2;

/// How strongly a voltage acts back on the gate: a constant, and its change with
/// the average voltage at the source end and at the drain end.
#[derive(Clone, Copy, Debug)]
struct Feedback([f64; 3]);

impl Feedback {
    fn at(self, source: Dual<5>, drain: Dual<5>) -> Dual<5> {
        let [constant, by_source, by_drain] = self.0;
        source * by_source + drain * by_drain + constant
    }
}

/// Parameters of the channel, which do not depend on the temperature.
#[derive(Clone, Copy, Debug)]
struct Channel {
    threshold: f64,
    gain: f64,
    modulation: f64,
    /// `q`, the power law of the saturated current.
    power: f64,
    /// `p`, that of the resistive region.
    resistive_power: f64,
    /// `vst` and `mvst`.
    subthreshold: [f64; 2],
    /// `xi` and `mxi`.
    saturation: [f64; 2],
    /// `z`, how gradually the current saturates.
    knee: f64,
    /// Feedback of the drain when it changes slowly and quickly, and of the gate
    /// when it changes quickly.
    slow: Feedback,
    fast: Feedback,
    fast_gate: Feedback,
    /// `delta`, the loss of current per watt.
    loss: f64,
}

/// Parameters of a `.model` card of type `njf` or `pjf` at level 2.
#[derive(Debug)]
pub(crate) struct ParkerCard {
    pub(super) polarity: f64,
    channel: Channel,
    /// `taug` and `taud`, the relaxation times of the averages and of the heat.
    pub(super) relaxation: f64,
    pub(super) heat_relaxation: f64,
    potential: f64,
    saturation: f64,
    emission: f64,
    /// `ibd` and `vbd`.
    breakdown: [f64; 2],
    gate_source: f64,
    gate_drain: f64,
    pub(super) drain_source: f64,
    /// `acgam`.
    displacement: f64,
    /// `xc`.
    pinched_share: f64,
    /// `fc`.
    fraction: f64,
    pub(super) drain_resistance: f64,
    pub(super) source_resistance: f64,
    tnom: Option<f64>,
    pub(super) flicker: f64,
    pub(super) flicker_exponent: f64,
}

/// Whether the card is one of this model.
pub(crate) fn is_parker(card: &ModelCard) -> bool {
    matches!(card.kind.as_str(), "njf" | "pjf") && card.params.number("level") == Some(2.0)
}

/// Why a parameter of the card has no effect.
pub(crate) fn why_ignored(name: &str) -> Option<&'static str> {
    (name == "ver").then_some("there is one version of the equations")
}

fn channel(r: &mut Reader<'_>) -> SimResult<Channel> {
    let slow = r.or(&["lfgam"], 0.0)?;
    let power = r.positive(&["q"], 2.0)?;
    if power < 1.0 {
        return Err(r.error("`q` must be at least 1"));
    }
    Ok(Channel {
        threshold: r.or(&["vto", "vt0"], -2.0)?,
        gain: r.magnitude(&["beta"], 1e-4)?,
        modulation: r.magnitude(&["lambda"], 0.0)?,
        power,
        resistive_power: r.positive(&["p"], 2.0)?,
        subthreshold: [r.magnitude(&["vst"], 0.0)?, r.magnitude(&["mvst"], 0.0)?],
        saturation: [r.positive(&["xi"], 1000.0)?, r.magnitude(&["mxi"], 0.0)?],
        knee: r.positive(&["z"], 1.0)?,
        slow: Feedback([slow, -r.or(&["lfg1"], 0.0)?, r.or(&["lfg2"], 0.0)?]),
        fast: Feedback([r.or(&["hfgam"], slow)?, -r.or(&["hfg1"], 0.0)?, r.or(&["hfg2"], 0.0)?]),
        fast_gate: Feedback([
            r.or(&["hfeta"], 0.0)?,
            r.or(&["hfe2"], 0.0)?,
            -r.or(&["hfe1"], 0.0)?,
        ]),
        loss: r.magnitude(&["delta"], 0.0)?,
    })
}

impl ParkerCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &["njf", "pjf"])?;
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        r.choice(&["level"], &[2])?;
        r.ignore(&["ver"])?;
        let card = Self {
            polarity: if card.kind == "njf" { 1.0 } else { -1.0 },
            channel: channel(r)?,
            relaxation: r.magnitude(&["taug"], 0.0)?,
            heat_relaxation: r.magnitude(&["taud"], 0.0)?,
            potential: r.positive(&["vbi", "pb"], 1.0)?,
            saturation: r.positive(&["is"], 1e-14)?,
            emission: r.positive(&["n"], 1.0)?,
            breakdown: [r.magnitude(&["ibd"], 0.0)?, r.positive(&["vbd"], 1.0)?],
            gate_source: r.magnitude(&["cgs"], 0.0)?,
            gate_drain: r.magnitude(&["cgd"], 0.0)?,
            drain_source: r.magnitude(&["cds"], 0.0)?,
            displacement: r.or(&["acgam"], 0.0)?,
            pinched_share: r.magnitude(&["xc"], 0.0)?,
            fraction: r.fraction(&["fc"], 0.5)?,
            drain_resistance: r.magnitude(&["rd"], 0.0)?,
            source_resistance: r.magnitude(&["rs"], 0.0)?,
            tnom: r.number(&["tnom"])?.map(|celsius| celsius + CELSIUS),
            flicker: r.magnitude(&["kf"], 0.0)?,
            flicker_exponent: r.or(&["af"], 1.0)?,
        };
        reader.finish(&[])?;
        Ok(card)
    }

    /// Which resistances and relaxation times need a node.
    pub(super) fn parts(&self) -> [bool; 4] {
        [self.drain_resistance, self.source_resistance, self.relaxation, self.heat_relaxation]
            .map(|value| value > 0.0)
    }

    /// The equations of an instance; `size` is the area times the multiplier.
    pub(super) fn at(
        &self,
        name: &str,
        temperature: &InstanceTemperature,
        size: f64,
    ) -> SimResult<ParkerLaw> {
        let heating = temperature.heating(name, self.tnom)?;
        let thermal = thermal_voltage(heating.actual);
        let potential =
            require_potential(name, "the gate potential", heating.potential(self.potential))?;
        let height = require_potential(name, "`vbi - vto`", potential - self.channel.threshold)?;
        let saturation = self.saturation * heating.saturation_log(GATE_ENERGY, 0.0).exp();
        let conductance = |ohms: f64| if ohms > 0.0 { size / ohms } else { 0.0 };
        Ok(ParkerLaw {
            channel: self.channel,
            height,
            size,
            thermal,
            // Limiting works per device, whatever its size, as in SPICE.
            critical: critical_voltage(thermal, saturation),
            saturation: saturation * size,
            scale: thermal * self.emission,
            breakdown: [self.breakdown[0] * size, self.breakdown[1]],
            gate: self.gate(heating, potential, height, size),
            drain_conductance: conductance(self.drain_resistance),
            source_conductance: conductance(self.source_resistance),
        })
    }

    fn gate(&self, heating: Heating, potential: f64, height: f64, size: f64) -> ModifiedLayer {
        let capacitance = |zero: f64| heating.capacitance(zero, self.potential, GRADING) * size;
        let xi = self.channel.saturation[0];
        ModifiedLayer {
            source: Depletion::new(
                capacitance(self.gate_source),
                potential,
                GRADING,
                self.fraction,
            ),
            drain: capacitance(self.gate_drain),
            threshold: self.channel.threshold,
            knee: 0.5 * height * xi / (xi + 1.0),
            displacement: self.displacement,
            open_share: 1.0 - self.pinched_share,
        }
    }
}

/// What a channel does at one state.
#[derive(Clone, Copy, Debug)]
pub(super) struct Flowing {
    /// Current from drain to source.
    pub(super) current: Dual<5>,
    /// Where the averages at the source end and the drain end, and the loss of
    /// current by heat, are heading.
    pub(super) targets: [Dual<5>; 3],
}

/// The equations at the temperature and size of an instance.
#[derive(Clone, Copy, Debug)]
pub(super) struct ParkerLaw {
    channel: Channel,
    /// `vbi - vto`.
    height: f64,
    size: f64,
    pub(super) thermal: f64,
    pub(super) critical: f64,
    saturation: f64,
    scale: f64,
    breakdown: [f64; 2],
    pub(super) gate: ModifiedLayer,
    pub(super) drain_conductance: f64,
    pub(super) source_conductance: f64,
}

impl ParkerLaw {
    pub(super) fn threshold(&self) -> f64 {
        self.channel.threshold
    }

    /// The channel at `state`. An average or a loss without relaxation time
    /// (`relaxes` tells for both) is at its target at once.
    pub(super) fn flow(&self, state: State, relaxes: [bool; 2]) -> Flowing {
        let [vgs, vgd, source_average, drain_average, loss] = state;
        // The end with the lower voltage is the source.
        let is_forward = vgs.value >= vgd.value;
        let (source, drain) = if is_forward { (vgs, vgd) } else { (vgd, vgs) };
        let averages = if relaxes[0] { [source_average, drain_average] } else { [source, drain] };
        let vds = source - drain;
        let drive = self.drive([source, drain], averages);
        let current = self.saturating(self.above_threshold(drive, vds), vds);
        let target = vds * current * self.channel.loss;
        let loss = if relaxes[1] { loss } else { target };
        // No Newton step may turn the loss into a gain.
        let loss = if loss.value > 0.0 { loss } else { Dual::constant(0.0) };
        let sign = if is_forward { self.size } else { -self.size };
        Flowing { current: current * sign / (loss + 1.0), targets: [source, drain, target] }
    }

    /// The static current, by `vgs` and `vgd`.
    pub(super) fn at_rest(&self, voltages: [f64; 2]) -> Dual<5> {
        let [vgs, vgd] = voltages;
        self.flow(Dual::variables([vgs, vgd, 0.0, 0.0, 0.0]), [false; 2]).current
    }

    /// Gate voltage above threshold, less the feedback.
    fn drive(&self, [source, drain]: [Dual<5>; 2], averages: [Dual<5>; 2]) -> Dual<5> {
        let [slow_source, slow_drain] = averages;
        let by = |feedback: Feedback| feedback.at(slow_source, slow_drain);
        let Channel { slow, fast, fast_gate, threshold, .. } = self.channel;
        source
            - threshold
            - by(slow) * slow_drain
            - by(fast) * (drain - slow_drain)
            - by(fast_gate) * (source - slow_source)
    }

    /// The drive with an exponential tail below threshold.
    fn above_threshold(&self, drive: Dual<5>, vds: Dual<5>) -> Dual<5> {
        let [width, by_drain] = self.channel.subthreshold;
        if width == 0.0 {
            return if drive.value > 0.0 { drive } else { Dual::constant(0.0) };
        }
        let width = (vds * by_drain + 1.0) * width;
        let x = drive / width;
        if x.value > 0.0 {
            // ln(1 + exp(x)) = x + ln(1 + exp(-x)), which cannot overflow.
            return drive + width * (exponential(-x) + 1.0).ln();
        }
        let small = x.value.exp();
        width * x.chain(small.ln_1p(), small / (1.0 + small))
    }

    /// Current of a channel of size one.
    fn saturating(&self, drive: Dual<5>, vds: Dual<5>) -> Dual<5> {
        if drive.value <= LEAST_DRIVE {
            return Dual::constant(0.0);
        }
        let Channel { gain, modulation, power, resistive_power, saturation, knee, .. } =
            self.channel;
        let [xi, by_drive] = saturation;
        let limit = drive * by_drive + xi * self.height;
        let saturated = drive * limit / (drive + limit);
        let bent = (drive / self.height).powf(resistive_power - power);
        let slope = (1.0 + knee).sqrt() * resistive_power / power;
        let wide = vds * bent * slope;
        let root = |x: Dual<5>| (x.square() + saturated.square() * knee).sqrt();
        // Half the difference of the roots, without its cancellation.
        let effective = wide * saturated * 2.0 / (root(wide + saturated) + root(wide - saturated));
        let left = drive - effective;
        let left = if left.value > 0.0 { left.powf(power) } else { Dual::constant(0.0) };
        (drive.powf(power) - left) * (vds * modulation + 1.0) * gain
    }

    /// Current of one gate junction, with its breakdown and `gmin`.
    pub(super) fn junction(&self, v: Dual<2>, gmin: f64) -> Dual<2> {
        let forward = diffusion(self.saturation, self.scale, v) + v * gmin;
        let [current, volts] = self.breakdown;
        if current == 0.0 {
            return forward;
        }
        forward + (1.0 - exponential(v * (-1.0 / volts))) * current
    }
}

/// The depletion layer of Statz and others as Parker and Skellern changed it.
#[derive(Clone, Copy, Debug)]
pub(super) struct ModifiedLayer {
    /// The layer under the open channel.
    source: Depletion,
    /// The capacitance at the end that is the drain.
    drain: f64,
    threshold: f64,
    /// Volts of `vds` over which the source and the drain exchange their roles.
    knee: f64,
    /// `acgam`: how `vds` moves the layer.
    displacement: f64,
    /// The share of the capacitance that ends at pinch-off.
    open_share: f64,
}

impl GateLayer for ModifiedLayer {
    fn charge(&self, [vgs, vgd]: [Dual<2>; 2]) -> Dual<2> {
        let vds = vgs - vgd;
        let apart = (vds.square() + self.knee * self.knee).sqrt();
        let moved = vgs + vds * self.displacement;
        // Smooth forms of the larger and the smaller voltage.
        let (near, far) = (moved - (vds - apart) * 0.5, moved - (vds + apart) * 0.5);
        let drive = (near - self.threshold) * self.open_share;
        let width = (drive.square() + PINCH_WIDTH * PINCH_WIDTH).sqrt();
        self.source.charge(near - (drive - width) * 0.5) + far * self.drain
    }
}
