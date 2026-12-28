//! MESFET models with a unified charge control: levels 2, 3 and 4 of `nmf` and `pmf`.
//!
//! The equations of levels 2 and 3 are those of K. Lee, M. Shur, T. A. Fjeldly and
//! T. Ytterdal, *Semiconductor Device Modeling for VLSI*, Prentice Hall 1993, sections
//! 4.4.3 and 4.4.4, as the authors print them in the *AIM-Spice Reference Manual*
//! v2020.100, chapter Z. The manual does not have the capacitances of the MESFETs, nor
//! level 4. The capacitances are those of the authors' HFET (chapter A), with the charge
//! of the MESFET, and level 4 is the channel of that HFET with its charge `nmax` and the
//! temperatures of a MESFET. Both were found by measurements of ngspice 47.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::Value;
use super::shape::{Channel, Lowering, exponent, limited, overdrive, soft_plus};
use super::{
    Bias, DRAIN, Dispersion, Operation, Resistances, SOURCE, Size, Transistor, check_above_zero,
};
use crate::dual::Dual;
use crate::junction::exponential;
use crate::params::{Reader, check_kind};
use crate::physics::{CELSIUS, CHARGE, REFERENCE, critical_voltage, thermal_voltage};

/// Permittivity of gallium arsenide, in F/m: the default of `epsi`.
pub(super) const PERMITTIVITY: f64 = 1.084_105_8e-10;
/// The least share of the depletion layer's potential that counts in the
/// capacitance: an open channel would have none, and an infinite capacitance.
const LEAST_BARRIER: f64 = 1e-2;
/// The same for the charge of the channel, where it only bounds a derivative.
const LEAST_POTENTIAL: f64 = 1e-8;

/// What the charge in the channel follows from.
#[derive(Clone, Copy, Debug)]
enum Doping {
    /// Level 2: the depth and the doping of a uniform channel, and `vs`.
    Uniform { depth: f64, density: f64 },
    /// Level 3: a thin and dense layer under a lightly doped one.
    Delta { layers: Layers, gain: f64 },
    /// Level 4: a sheet of charge.
    Sheet(ChargeSheet),
}

/// The doping of level 3.
#[derive(Clone, Copy, Debug)]
struct Layers {
    depth: f64,
    density: f64,
    thickness: f64,
    dense: f64,
}

/// The charge of level 4.
#[derive(Clone, Copy, Debug)]
struct ChargeSheet {
    depth: f64,
    most: f64,
    sharpness: f64,
    /// `cas` and `cbs`: factors of the capacitance above and below threshold.
    factors: [f64; 2],
    permittivity: f64,
}

/// Temperature coefficients.
#[derive(Clone, Copy, Debug)]
struct Drift {
    threshold: f64,
    lambda: f64,
    eta: [f64; 2],
    /// `mu1`, `mu2`, and the exponents `xtm0`, `xtm1` and `xtm2`.
    mobility: [f64; 2],
    exponents: [f64; 3],
    /// `tmu` in kelvin.
    reference: f64,
    barrier: f64,
    leakage: f64,
    resistance: [f64; 2],
}

/// Parameters of a card.
#[derive(Debug)]
pub(crate) struct MesaCard {
    pub(super) polarity: f64,
    threshold: f64,
    /// `ks` and `vsg`: a gate at a constant voltage beside the transistor.
    side_gate: [f64; 2],
    lambda: f64,
    /// `lambdahf`, `flo`, `delfo` and `tf` in kelvin.
    dispersion: Dispersion,
    lambda_fast: f64,
    velocity: f64,
    pub(super) resistances: Resistances,
    /// `rsi` and `rdi`.
    inner: [f64; 2],
    barrier: f64,
    richardson: f64,
    leakage: f64,
    leakage_slope: f64,
    emission: f64,
    eta: f64,
    knee: f64,
    knee_slope: f64,
    charge_knee: f64,
    lowering: Lowering,
    mobility: f64,
    mobility_slope: f64,
    width: f64,
    compression: f64,
    compensation: f64,
    correction: f64,
    doping: Doping,
    drift: Drift,
}

/// Why a parameter of the card has no effect.
pub(super) fn why_ignored(card: &ModelCard, name: &str) -> Option<&'static str> {
    let level = card.params.number("level")?;
    let used: &[f64] = match name {
        "d" => &[2.0, 4.0],
        "nd" | "vs" if level == 3.0 => return Some("level 3 takes the gain from `beta`"),
        "nd" => &[2.0],
        "vs" => &[2.0, 4.0],
        "du" | "ndu" | "th" | "ndelta" | "beta" => &[3.0],
        "nmax" | "gamma" | "epsi" | "cas" | "cbs" => &[4.0],
        "theta" | "alpha" | "tc" | "zeta" => &[2.0, 3.0],
        _ => return None,
    };
    (!used.contains(&level)).then_some("another level of the model uses it")
}

impl MesaCard {
    /// Reads a model card for `instance`.
    pub(super) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &["nmf", "pmf"])?;
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        let level = r.choice(&["level"], &[2, 3, 4])?;
        let polarity = if card.kind == "nmf" { 1.0 } else { -1.0 };
        let resistances = Resistances::read(r)?;
        let card = Self {
            polarity,
            // As for level 1, a depletion device of either type has a negative one.
            threshold: r.or(&["vto", "vt0"], -1.26)?,
            side_gate: [r.or(&["ks"], 0.0)?, polarity * r.or(&["vsg"], 0.0)?],
            lambda: r.or(&["lambda"], 0.045)?,
            lambda_fast: r.or(&["lambdahf"], 0.045)?,
            dispersion: Dispersion::read(r, ["flo", "delfo"])?,
            velocity: r.positive(&["vs"], 1.5e5)?,
            resistances,
            inner: [r.magnitude(&["rsi"], 0.0)?, r.magnitude(&["rdi"], 0.0)?],
            barrier: r.or(&["phib"], 0.5)?,
            richardson: r.magnitude(&["astar"], 4e4)?,
            leakage: r.magnitude(&["ggr"], 40.0)?,
            leakage_slope: r.or(&["del"], 0.04)?,
            emission: r.positive(&["n"], 1.0)?,
            eta: r.positive(&["eta"], 1.73)?,
            knee: r.positive(&["m"], 2.5)?,
            knee_slope: r.magnitude(&["alpha"], 0.0)?,
            charge_knee: r.positive(&["mc"], 3.0)?,
            lowering: read_lowering(r, [0.081, 1.01, 0.1])?,
            mobility: r.positive(&["mu"], 0.23)?,
            mobility_slope: r.magnitude(&["theta"], 0.0)?,
            width: r.positive(&["delta"], 5.0)?,
            compression: r.magnitude(&["tc"], 0.0)?,
            compensation: r.positive(&["zeta"], 1.0)?,
            correction: r.or(&["ag"], 0.0)?,
            doping: Doping::read(r, level)?,
            drift: Drift::read(r)?,
        };
        for (name, value) in [("m", card.knee), ("mc", card.charge_knee)] {
            if value < 1.0 {
                return Err(reader.error(format!("`{name}` must be at least 1")));
            }
        }
        reader.finish(&[])?;
        Ok(card)
    }

    /// The equations of an instance. `source` and `drain` are the temperatures of the
    /// ends of the channel, and `nominal` that of the card.
    pub(super) fn at(
        &self,
        name: &str,
        size: Size,
        ends: [f64; 2],
        nominal: f64,
    ) -> SimResult<MesaLaw> {
        let [source, drain] = ends;
        let drift = &self.drift;
        let rise = source - nominal;
        let ratio = source / drift.reference;
        let phonons = drift.mobility[0] * ratio.powf(-drift.exponents[1])
            + drift.mobility[1] * ratio.powf(-drift.exponents[2]);
        let impurities = self.mobility * ratio.powf(drift.exponents[0]);
        let mobility =
            if phonons == 0.0 { impurities } else { 1.0 / (1.0 / impurities + 1.0 / phonons) };
        let warming = ends.map(|kelvin| {
            let rise = kelvin - nominal;
            1.0 + drift.resistance[0] * rise + drift.resistance[1] * rise * rise
        });
        let eta = self.eta * (1.0 + source * drift.eta[0]) + drift.eta[1] / source;
        check_above_zero(name, "the mobility", mobility)?;
        check_above_zero(name, "`eta`", eta)?;
        check_above_zero(
            name,
            "the factor of the resistances",
            warming[SOURCE].min(warming[DRAIN]),
        )?;
        let thermal = thermal_voltage(source);
        let barrier = self.barrier - drift.barrier * rise;
        let area = size.length * size.width * size.multiplier;
        let emitted = |kelvin: f64| {
            let share = (-barrier / thermal_voltage(kelvin)).exp();
            0.5 * area * self.richardson * kelvin * kelvin * share
        };
        let slope = 1.0 - source * drift.lambda;
        Ok(MesaLaw {
            threshold: self.threshold - drift.threshold * rise,
            side_gate: self.side_gate,
            lambda: self.lambda * slope,
            lambda_fast: self.lambda_fast * slope,
            dispersion: self.dispersion.at(source),
            velocity: self.velocity,
            resistances: self.resistances.scaled(warming, size.multiplier),
            inner: [SOURCE, DRAIN].map(|end| self.inner[end] * warming[end] / size.multiplier),
            emitted: [emitted(source), emitted(drain)],
            scales: [thermal, thermal_voltage(drain)].map(|volts| volts * self.emission),
            leakage: area * self.leakage * (drift.leakage * rise).exp(),
            leakage_scales: ends.map(|kelvin| self.leakage_slope / thermal_voltage(kelvin)),
            thermal,
            subthreshold: eta * thermal,
            knee: self.knee,
            knee_slope: self.knee_slope,
            charge_knee: self.charge_knee,
            lowering: self.lowering,
            mobility,
            mobility_slope: self.mobility_slope,
            width: self.width,
            compression: self.compression,
            compensation: self.compensation,
            correction: self.correction,
            doping: self.doping,
            size,
        })
    }
}

/// Reads `sigma0`, `vsigmat` and `vsigma`.
pub(super) fn read_lowering(r: &mut Reader<'_>, defaults: [f64; 3]) -> SimResult<Lowering> {
    Ok(Lowering {
        strength: r.magnitude(&["sigma0"], defaults[0])?,
        centre: r.or(&["vsigmat"], defaults[1])?,
        width: r.positive(&["vsigma"], defaults[2])?,
    })
}

impl Doping {
    fn read(r: &mut Reader<'_>, level: i32) -> SimResult<Self> {
        let depth = r.positive(&["d"], 1.2e-7)?;
        let density = r.positive(&["nd"], 2e23)?;
        let delta = Self::Delta {
            layers: Layers {
                depth: r.positive(&["du"], 3.5e-8)?,
                density: r.positive(&["ndu"], 1e22)?,
                thickness: r.positive(&["th"], 1e-8)?,
                dense: r.positive(&["ndelta"], 6e24)?,
            },
            gain: r.positive(&["beta"], 0.0085)?,
        };
        let sheet = Self::Sheet(ChargeSheet {
            depth,
            most: r.positive(&["nmax"], 2e16)?,
            sharpness: r.positive(&["gamma"], 3.0)?,
            factors: [r.positive(&["cas"], 1.0)?, r.positive(&["cbs"], 1.0)?],
            permittivity: r.positive(&["epsi"], PERMITTIVITY)?,
        });
        Ok(match level {
            2 => Self::Uniform { depth, density },
            3 => delta,
            _ => sheet,
        })
    }
}

impl Drift {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        // Temperatures are given in degrees Celsius. Without one there is no change.
        let mut inverse = |name| -> SimResult<f64> {
            let Some(celsius) = r.number(&[name])? else { return Ok(0.0) };
            let kelvin = celsius + CELSIUS;
            if kelvin == 0.0 {
                return Err(r.error(format!("`{name}` must not be absolute zero")));
            }
            Ok(1.0 / kelvin)
        };
        let (lambda, eta) = (inverse("tlambda")?, inverse("teta0")?);
        let reference = r.number(&["tmu"])?.map_or(REFERENCE, |celsius| celsius + CELSIUS);
        if reference <= 0.0 {
            return Err(r.error("`tmu` must be above absolute zero"));
        }
        Ok(Self {
            threshold: r.or(&["tvto", "alphat"], 0.0)?,
            lambda,
            eta: [eta, r.number(&["teta1"])?.map_or(0.0, |celsius| celsius + CELSIUS)],
            mobility: [r.magnitude(&["mu1"], 0.0)?, r.magnitude(&["mu2"], 0.0)?],
            exponents: [r.or(&["xtm0"], 0.0)?, r.or(&["xtm1"], 0.0)?, r.or(&["xtm2"], 0.0)?],
            reference,
            barrier: r.or(&["tphib", "phib1"], 0.0)?,
            leakage: r.or(&["tggr", "xchi"], 0.033)?,
            resistance: [r.or(&["rtc1"], 0.0)?, r.or(&["rtc2"], 0.0)?],
        })
    }
}

/// The equations at the size and the temperature of an instance.
#[derive(Clone, Debug)]
pub(super) struct MesaLaw {
    threshold: f64,
    side_gate: [f64; 2],
    lambda: f64,
    lambda_fast: f64,
    dispersion: Dispersion,
    velocity: f64,
    resistances: Resistances,
    inner: [f64; 2],
    /// Saturation currents at the source and at the drain.
    emitted: [f64; 2],
    /// Emission coefficient times thermal voltage, at both ends.
    scales: [f64; 2],
    leakage: f64,
    leakage_scales: [f64; 2],
    thermal: f64,
    /// `eta` times the thermal voltage.
    subthreshold: f64,
    knee: f64,
    knee_slope: f64,
    charge_knee: f64,
    lowering: Lowering,
    mobility: f64,
    mobility_slope: f64,
    width: f64,
    compression: f64,
    compensation: f64,
    correction: f64,
    doping: Doping,
    size: Size,
}

/// Voltages at the gate that everything in the channel follows from.
struct Gate {
    /// Above threshold.
    above: Value,
    /// The same, but never negative.
    drive: Value,
    /// `exp(above / (eta Vt))`.
    boltzmann: Value,
}

/// Electrons under the gate, for each square metre.
struct Sheet {
    density: Value,
    /// Charge capacitance for each square metre.
    capacitance: Value,
    /// Charge where the channel begins to open.
    onset: f64,
}

impl MesaLaw {
    fn gate(&self, [vgs, vds, source]: [Value; 3]) -> Gate {
        let [share, volts] = self.side_gate;
        let above = vgs - self.threshold + (volts - source) * share;
        let above = above + self.lowering.volts(above, vds);
        Gate {
            above,
            drive: overdrive(above, self.thermal, self.width),
            boltzmann: exponent(above, self.subthreshold).exp(),
        }
    }

    /// The channel at `vds >= 0`.
    fn channel(&self, voltages: [Value; 3]) -> Channel {
        let gate = self.gate(voltages);
        match self.doping {
            Doping::Uniform { depth, density } => {
                let pinch = CHARGE * density * depth * depth / (2.0 * PERMITTIVITY);
                let mobility = gate.drive * self.mobility_slope + self.mobility;
                let speed = mobility.recip() * (self.velocity * self.size.length);
                let gain = (speed * 3.0 + pinch).recip()
                    * (2.0 * PERMITTIVITY * self.velocity * self.width() / depth);
                self.open(&gate, &uniform(&gate, self.subthreshold, depth, density), gain)
            }
            Doping::Delta { layers, gain } => {
                let sheet = delta_doped(&gate, self.subthreshold, layers);
                self.open(&gate, &sheet, Dual::constant(gain * self.size.multiplier))
            }
            Doping::Sheet(sheet) => self.sheet(&gate, sheet),
        }
    }

    fn width(&self) -> f64 {
        self.size.width * self.size.multiplier
    }

    /// The channel of levels 2 and 3, for a transconductance parameter of `gain`.
    fn open(&self, gate: &Gate, sheet: &Sheet, gain: Value) -> Channel {
        let [source, drain] = self.inner;
        let mobility = gate.drive * self.mobility_slope + self.mobility;
        let squares = mobility * (CHARGE * self.width() / self.size.length);
        let inner = sheet.density * squares;
        let conductance = inner * (inner * (source + drain) + 1.0).recip();
        // The manual prints `zeta` in the numerator only. It belongs to the gain, which also
        // decides how much of the voltage is lost at the source.
        let gain = gain * self.compensation;
        let loss = gain * gate.drive * source;
        let root = (loss * 4.0 + 1.0).sqrt();
        let above = gain * gate.drive.square() * 2.0
            / ((loss * 2.0 + 1.0 + root) * (gate.drive * self.compression + 1.0));
        let below = squares * gate.boltzmann * (sheet.onset * self.thermal);
        let current = (above.recip() + below.recip()).recip();
        Channel {
            conductance,
            saturation: current / conductance,
            knee: gate.drive * self.knee_slope + self.knee,
            capacitance: sheet.capacitance * (self.size.length * self.width()),
        }
    }

    /// The channel of level 4.
    fn sheet(&self, gate: &Gate, charge: ChargeSheet) -> Channel {
        let ChargeSheet { depth, most, sharpness, factors: [above, below], permittivity } = charge;
        let onset = permittivity * self.subthreshold / (2.0 * CHARGE * depth);
        let free = soft_plus(gate.boltzmann.ln()) * (2.0 * onset);
        let open = permittivity / depth;
        let series =
            (gate.boltzmann.recip() * (2.0 / (open * below)) + 1.0 / (open * above)).recip();
        let bound = ((free * (1.0 / most)).ln() * sharpness).exp();
        let capacitance = series * ((bound + 1.0).ln() * (-1.0 / sharpness - 1.0)).exp();
        let sheet = SheetChannel {
            mobility: self.mobility,
            velocity: self.velocity,
            length: self.size.length,
            width: self.width(),
            most,
            sharpness,
            inner: self.inner,
        };
        let drive = overdrive(gate.above, 2.0 * self.thermal, self.width);
        let total = limited(free, most, sharpness);
        let (conductance, saturation) = sheet.open(free, total, drive);
        Channel {
            conductance,
            saturation,
            knee: Dual::constant(self.knee),
            capacitance: capacitance * (self.size.length * self.width()),
        }
    }
}

/// A sheet of electrons whose charge and current have a largest value: the HFET and the
/// MESFET of level 4.
#[derive(Clone, Copy, Debug)]
pub(super) struct SheetChannel {
    pub(super) mobility: f64,
    pub(super) velocity: f64,
    pub(super) length: f64,
    pub(super) width: f64,
    pub(super) most: f64,
    pub(super) sharpness: f64,
    /// `rsi` and `rdi`.
    pub(super) inner: [f64; 2],
}

impl SheetChannel {
    /// Conductance and saturation voltage. `free` is the density without a limit
    /// and `total` that which conducts.
    pub(super) fn open(&self, free: Value, total: Value, drive: Value) -> (Value, Value) {
        let [source, drain] = self.inner;
        let squares = CHARGE * self.mobility * self.width / self.length;
        let inner = total * squares;
        let conductance = inner * (inner * (source + drain) + 1.0).recip();
        let free = free * squares;
        let speed = self.velocity * self.length / self.mobility;
        let loss = free * source + 1.0;
        let root = (free * (2.0 * source) + 1.0 + (drive * (1.0 / speed)).square()).sqrt();
        let most = CHARGE * self.most * self.velocity * self.width;
        let current = limited(free * drive / (loss + root), most, self.sharpness);
        (conductance, current / conductance)
    }
}

/// The charge of a uniform channel.
fn uniform(gate: &Gate, scale: f64, depth: f64, density: f64) -> Sheet {
    let pinch = CHARGE * density * depth * depth / (2.0 * PERMITTIVITY);
    let left = at_least(1.0 - gate.drive * (1.0 / pinch), LEAST_POTENTIAL);
    // The capacitance follows from the voltage itself, which may lie below threshold.
    let barrier = at_least(1.0 - gate.above * (1.0 / pinch), LEAST_BARRIER);
    let open = barrier.sqrt().recip() * (PERMITTIVITY / depth);
    in_series(gate, scale, depth, (1.0 - left.sqrt()) * (density * depth), open)
}

/// The charge of a channel with a dense layer.
fn delta_doped(gate: &Gate, scale: f64, layers: Layers) -> Sheet {
    let Layers { depth, density, thickness, dense } = layers;
    let of = |charge: f64| CHARGE * charge / (2.0 * PERMITTIVITY);
    let upper = of(density * depth * depth);
    let lower = of(dense * thickness * (2.0 * depth + thickness));
    let left = (lower - gate.drive) * (1.0 / upper);
    let (charge, barrier) = if gate.above.value <= lower {
        let barrier = left * (density / dense) + 1.0;
        let depleted = (barrier.sqrt() - 1.0) * (depth / thickness);
        ((1.0 - depleted) * (dense * thickness), barrier)
    } else {
        let part = at_least(left + 1.0, LEAST_POTENTIAL).sqrt();
        let charge = (1.0 - part) * (density * depth) + dense * thickness;
        (charge, at_least(left + 1.0, LEAST_BARRIER))
    };
    let open = barrier.sqrt().recip() * (PERMITTIVITY / depth);
    in_series(gate, scale, depth + thickness, charge, open)
}

/// The charge above threshold in series with the exponential one below it.
fn in_series(gate: &Gate, scale: f64, depth: f64, above: Value, open: Value) -> Sheet {
    let onset = PERMITTIVITY * scale / (CHARGE * depth);
    let below = gate.boltzmann.recip();
    Sheet {
        density: (above.recip() + below * (1.0 / onset)).recip(),
        capacitance: (open.recip() + below * (depth / PERMITTIVITY)).recip(),
        onset,
    }
}

fn at_least(value: Value, least: f64) -> Value {
    if value.value > least { value } else { Dual::constant(least) }
}

impl Transistor for MesaLaw {
    fn forward(&self, [vgs, vds, source]: [Value; 3]) -> Bias {
        let channel = self.channel([vgs, vds, source]);
        let current = channel.current(vds);
        let fringe = 0.5 * self.permittivity() * self.width();
        let capacitances = channel.capacitances(vds, self.charge_knee, 1.0);
        Bias {
            current: current * (vds * self.lambda + 1.0),
            fast: current * vds * (self.lambda_fast - self.lambda),
            drive: Dual::constant(0.0),
            saturation: channel.saturation,
            capacitances: capacitances.map(|part| part + fringe),
        }
    }

    fn operate(&self, [vgs, vgd, _]: [Value; 3], bias: Bias) -> Operation {
        let [by_source, by_drain] = [(SOURCE, vgs), (DRAIN, vgd)].map(|(end, v)| {
            // Each junction is in equilibrium at its own temperature. The manual
            // prints the saturation current of the source for both.
            (exponential(v * (1.0 / self.scales[end])) - 1.0) * self.emitted[end]
                + exponential(v * -self.leakage_scales[end]) * v * self.leakage
        });
        Operation {
            channel: bias.current + (by_drain - by_source) * self.correction,
            gate: [by_source, by_drain],
            capacitances: bias.capacitances,
        }
    }

    fn dispersion(&self) -> &Dispersion {
        &self.dispersion
    }

    fn resistances(&self) -> &Resistances {
        &self.resistances
    }

    fn drain_capacitance(&self) -> f64 {
        0.0
    }

    fn limits(&self) -> [f64; 3] {
        let scale = self.scales[0].min(self.scales[1]);
        let saturation = self.emitted[0].max(self.emitted[1]).max(f64::MIN_POSITIVE);
        [self.threshold, scale, critical_voltage(scale, saturation)]
    }
}

impl MesaLaw {
    fn permittivity(&self) -> f64 {
        match self.doping {
            Doping::Sheet(sheet) => sheet.permittivity,
            _ => PERMITTIVITY,
        }
    }
}
