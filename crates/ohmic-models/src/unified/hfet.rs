//! Heterostructure field-effect transistors: levels 5 and 6.
//!
//! The model of K. Lee, M. Shur, T. A. Fjeldly and T. Ytterdal, *Semiconductor Device
//! Modeling for VLSI*, Prentice Hall 1993, section 4.6, as the authors print it in the
//! *AIM-Spice Reference Manual* v2020.100, chapter A. Their level 1 is level 5 here and
//! in ngspice, and their level 2, with a simpler gate, is level 6.
//!
//! The electrons of the second channel grow exponentially with the gate voltage, as in
//! ngspice. The logarithm that the manual prints would take electrons from an open first
//! channel.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::Value;
use super::mesa::{PERMITTIVITY, SheetChannel, read_lowering};
use super::shape::{Channel, Lowering, exponent, limited, overdrive, soft_plus};
use super::stack::DiodeStack;
use super::{Bias, Dispersion, Operation, Resistances, Size, Transistor, check_above_zero};
use crate::dual::Dual;
use crate::junction::exponential;
use crate::params::{Reader, check_kind};
use crate::physics::{BOLTZMANN, CHARGE, critical_voltage, thermal_voltage};

/// Kinds of these models.
pub(super) const KINDS: [&str; 4] = ["nhfet", "phfet", "nmf", "pmf"];

/// A second channel below the first.
#[derive(Clone, Copy, Debug)]
struct Second {
    depth: f64,
    eta: f64,
    threshold: f64,
}

/// The gate current.
#[derive(Clone, Copy, Debug)]
enum GateCard {
    /// Level 5 with `gatemod=0`: `[js1, js2, m1, m2, r]` at source and drain.
    Stacks([[f64; 5]; 2]),
    /// Level 5 with `gatemod=1`.
    Hot(HotCard),
    /// Level 6: `js` and `n`.
    Junctions { saturation: f64, emission: f64 },
}

/// The gate current with hot electrons at the drain.
#[derive(Clone, Copy, Debug)]
struct HotCard {
    richardson: f64,
    barrier: f64,
    /// `m2s` and `m2d`.
    emission: [f64; 2],
    heating: f64,
    /// `mt1`, `mt2` and `mv1`.
    exponents: [f64; 3],
    /// `ck1`, `ck2`, `cm1`, `cm2` and `cm3`.
    knees: [f64; 5],
    /// `a1` and `a2`.
    correction: [f64; 2],
}

/// Parameters of a card.
#[derive(Debug)]
pub(crate) struct HfetCard {
    pub(super) polarity: f64,
    /// Voltages have the sign of an n-type device.
    threshold: f64,
    buffer_threshold: f64,
    second: Option<Second>,
    lambda: f64,
    pub(super) resistances: Resistances,
    inner: [f64; 2],
    eta: f64,
    knee: f64,
    charge_knee: f64,
    share: f64,
    sharpness: f64,
    lowering: Lowering,
    mobility: f64,
    velocity: f64,
    depth: f64,
    width: f64,
    most: f64,
    permittivity: f64,
    buffer_depth: f64,
    buffer_eta: f64,
    /// `kvto`, `kmu`, `klambda` and `knmax`.
    drift: [f64; 4],
    leakage: f64,
    leakage_slope: f64,
    gate: GateCard,
    /// `cf` of level 6. Level 5 works it out.
    fringe: Option<f64>,
    drain_capacitance: f64,
    dispersion: Dispersion,
    kappa: f64,
}

/// Parameters that only level 5 has.
const ONLY_FULL: [&str; 32] = [
    "rg", "ri", "rf", "cds", "kappa", "fgds", "delf", "tf", "gatemod", "js1d", "js2d", "js1s",
    "js2s", "m1d", "m2d", "m1s", "m2s", "rgd", "rgs", "a1", "a2", "mv1", "phib", "talpha", "mt1",
    "mt2", "ck1", "ck2", "cm1", "cm2", "cm3", "astar",
];

/// Parameters that only level 6 has.
const ONLY_SIMPLE: [&str; 4] = ["js", "n", "cf", "knmax"];

/// Why a parameter of the card has no effect.
pub(super) fn why_ignored(card: &ModelCard, name: &str) -> Option<&'static str> {
    let full = card.params.number("level").is_none_or(|level| level == 5.0);
    let others: &[&str] = if full { &ONLY_SIMPLE } else { &ONLY_FULL };
    if others.contains(&name) {
        return Some("another level of the model uses it");
    }
    if !full {
        return None;
    }
    let hot = card.params.number("gatemod") == Some(1.0);
    match name {
        "js1d" | "js2d" | "js1s" | "js2s" | "m1d" | "m1s" | "rgs" | "rgd" if hot => {
            Some("the gate current of `gatemod=1` has no such diode")
        }
        "a1" | "a2" | "mv1" | "phib" | "talpha" | "mt1" | "mt2" | "ck1" | "ck2" | "cm1" | "cm2"
        | "cm3" | "astar"
            if !hot =>
        {
            Some("only `gatemod=1` uses it")
        }
        _ => None,
    }
}

impl HfetCard {
    /// Reads a model card for `instance`.
    pub(super) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        check_kind(instance, card, &KINDS)?;
        let mut reader = Reader::model(instance, card);
        let r = &mut reader;
        let full = r.choice(&["level"], &[5, 6])? == 5;
        r.ignore(if full { &ONLY_SIMPLE } else { &ONLY_FULL })?;
        let polarity = if card.kind.starts_with('n') { 1.0 } else { -1.0 };
        let by_type = |n: f64, p: f64| if polarity > 0.0 { n } else { p };
        // Only `vt0` is negative for a normally-off p-channel transistor. ngspice counts
        // `vt1` and `vt2` like those of an n-channel one.
        let threshold = polarity * r.or(&["vt0", "vto"], polarity * 0.15)?;
        let (depth, most) = (r.positive(&["di"], 4e-8)?, r.positive(&["nmax"], 2e16)?);
        let permittivity = r.positive(&["epsi"], PERMITTIVITY)?;
        let filled = threshold + CHARGE * most * depth / permittivity;
        let buffer_threshold = r.or(&["vt1"], filled)?;
        let resistances = Resistances::of_hfet(r, full)?;
        let card = Self {
            polarity,
            threshold,
            buffer_threshold,
            second: Second::read(r, threshold)?,
            lambda: r.or(&["lambda"], 0.15)?,
            resistances,
            inner: [r.magnitude(&["rsi"], 0.0)?, r.magnitude(&["rdi"], 0.0)?],
            eta: r.positive(&["eta"], by_type(1.28, 1.4))?,
            knee: r.positive(&["m"], 3.0)?,
            charge_knee: r.positive(&["mc"], 3.0)?,
            share: r.magnitude(&["p"], 1.0)?,
            sharpness: r.positive(&["gamma"], 3.0)?,
            lowering: read_lowering(r, [0.057, 0.3, 0.1])?,
            mobility: r.positive(&["mu"], by_type(0.4, 0.03))?,
            velocity: r.positive(&["vs"], by_type(1.5e5, 0.8e5))?,
            depth: depth + r.magnitude(&["deltad"], 4.5e-9)?,
            width: r.positive(&["delta"], 3.0)?,
            most,
            permittivity,
            buffer_depth: r.positive(&["d1"], 3e-8)?,
            buffer_eta: r.positive(&["eta1"], 2.0)?,
            drift: [
                r.or(&["kvto"], 0.0)?,
                r.or(&["kmu"], 0.0)?,
                r.or(&["klambda"], 0.0)?,
                if full { 0.0 } else { r.or(&["knmax"], 0.0)? },
            ],
            leakage: r.magnitude(&["ggr"], if full { 40.0 } else { 0.0 })?,
            leakage_slope: r.or(&["del"], 0.04)?,
            gate: GateCard::read(r, full)?,
            fringe: if full { None } else { Some(r.magnitude(&["cf"], 0.0)?) },
            drain_capacitance: if full { r.magnitude(&["cds"], 0.0)? } else { 0.0 },
            dispersion: if full {
                Dispersion::read(r, ["fgds", "delf"])?
            } else {
                Dispersion::default()
            },
            kappa: if full { r.or(&["kappa"], 0.0)? } else { 0.0 },
        };
        for (name, value) in [("m", card.knee), ("mc", card.charge_knee)] {
            if value < 1.0 {
                return Err(reader.error(format!("`{name}` must be at least 1")));
            }
        }
        reader.finish(&[])?;
        Ok(card)
    }

    /// The equations of an instance at the temperature `kelvin`.
    pub(super) fn at(
        &self,
        name: &str,
        size: Size,
        kelvin: f64,
        nominal: f64,
    ) -> SimResult<HfetLaw> {
        let rise = kelvin - nominal;
        let [threshold, mobility, lambda, most] = self.drift;
        let mobility = self.mobility - mobility * rise;
        let most = self.most - most * rise;
        check_above_zero(name, "the mobility", mobility)?;
        check_above_zero(name, "`nmax`", most)?;
        let thermal = thermal_voltage(kelvin);
        let width = size.width * size.multiplier;
        let half = 0.5 * size.length * width;
        Ok(HfetLaw {
            threshold: self.threshold - threshold * rise,
            buffer_threshold: self.buffer_threshold,
            second: self.second,
            lambda: self.lambda + lambda * rise,
            resistances: self.resistances.scaled([1.0; 2], size.multiplier),
            thermal,
            subthreshold: self.eta * thermal,
            onset: self.permittivity * self.eta * thermal / (2.0 * CHARGE * self.depth),
            knee: self.knee,
            charge_knee: self.charge_knee,
            share: self.share,
            lowering: self.lowering,
            width: self.width,
            permittivity: self.permittivity,
            buffer_depth: self.buffer_depth,
            buffer_scale: self.buffer_eta * thermal,
            channel: SheetChannel {
                mobility,
                velocity: self.velocity,
                length: size.length,
                width,
                most,
                sharpness: self.sharpness,
                inner: self.inner.map(|ohms| ohms / size.multiplier),
            },
            leakage: half * self.leakage,
            leakage_scale: self.leakage_slope / thermal,
            gate: self.gate.at(half, size.multiplier, kelvin),
            fringe: self
                .fringe
                .map_or(0.5 * self.permittivity * width, |farads| farads * size.multiplier),
            drain_capacitance: self.drain_capacitance * size.multiplier,
            dispersion: self.dispersion.at(kelvin),
            kappa: self.kappa,
        })
    }
}

impl Second {
    /// The second channel, for a card with both its ideality and its depth.
    fn read(r: &mut Reader<'_>, threshold: f64) -> SimResult<Option<Self>> {
        let eta = r.number(&["eta2"])?;
        let depth = r.number(&["d2"])?;
        let threshold = r.or(&["vt2"], threshold)?;
        let (Some(eta), Some(depth)) = (eta, depth) else { return Ok(None) };
        if !(eta > 0.0 && depth > 0.0) {
            return Err(r.error("`eta2` and `d2` must be greater than zero"));
        }
        Ok(Some(Self { depth, eta, threshold }))
    }
}

impl GateCard {
    fn read(r: &mut Reader<'_>, full: bool) -> SimResult<Self> {
        if !full {
            return Ok(Self::Junctions {
                saturation: r.magnitude(&["js"], 0.0)?,
                emission: r.positive(&["n"], 5.0)?,
            });
        }
        let hot = r.choice(&["gatemod"], &[0, 1])? == 1;
        let source = [
            r.magnitude(&["js1s"], 1.0)?,
            r.magnitude(&["js2s"], 1.15e6)?,
            r.positive(&["m1s"], 1.32)?,
            r.positive(&["m2s"], 6.9)?,
            r.magnitude(&["rgs"], 90.0)?,
        ];
        let drain = [
            r.magnitude(&["js1d"], 1.0)?,
            r.magnitude(&["js2d"], 1.15e6)?,
            r.positive(&["m1d"], 1.32)?,
            r.positive(&["m2d"], 6.9)?,
            r.magnitude(&["rgd"], 90.0)?,
        ];
        let card = HotCard {
            richardson: r.magnitude(&["astar"], 4e4)?,
            barrier: r.or(&["phib"], 0.5)?,
            emission: [source[3], drain[3]],
            heating: r.magnitude(&["talpha"], 1200.0)?,
            exponents: [
                r.positive(&["mt1"], 3.5)?,
                r.positive(&["mt2"], 9.9)?,
                r.positive(&["mv1"], 3.0)?,
            ],
            knees: [
                r.positive(&["ck1"], 1.0)?,
                r.magnitude(&["ck2"], 0.0)?,
                r.positive(&["cm1"], 3.0)?,
                r.magnitude(&["cm2"], 0.0)?,
                r.positive(&["cm3"], 0.17)?,
            ],
            correction: [r.or(&["a1"], 0.0)?, r.or(&["a2"], 0.0)?],
        };
        if card.exponents.iter().any(|value| *value < 1.0) {
            return Err(r.error("`mt1`, `mt2` and `mv1` must be at least 1"));
        }
        Ok(if hot { Self::Hot(card) } else { Self::Stacks([source, drain]) })
    }

    /// The gate current for half of the gate, of the area `half`.
    fn at(&self, half: f64, multiplier: f64, kelvin: f64) -> GateLaw {
        let thermal = thermal_voltage(kelvin);
        match *self {
            Self::Stacks(ends) => GateLaw::Stacks(ends.map(|[js1, js2, m1, m2, ohms]| {
                DiodeStack::new(
                    [js1 * half, js2 * half],
                    [m1 * thermal, m2 * thermal],
                    ohms / multiplier,
                )
            })),
            Self::Hot(card) => GateLaw::Hot(HotGate { card, half, kelvin }),
            Self::Junctions { saturation, emission } => {
                GateLaw::Junctions { saturation: saturation * half, scale: emission * thermal }
            }
        }
    }
}

/// The equations at the size and the temperature of an instance.
#[derive(Clone, Debug)]
pub(super) struct HfetLaw {
    threshold: f64,
    buffer_threshold: f64,
    second: Option<Second>,
    lambda: f64,
    resistances: Resistances,
    thermal: f64,
    /// `eta` times the thermal voltage.
    subthreshold: f64,
    /// Electrons for each square metre where the channel begins to open.
    onset: f64,
    knee: f64,
    charge_knee: f64,
    share: f64,
    lowering: Lowering,
    width: f64,
    permittivity: f64,
    buffer_depth: f64,
    buffer_scale: f64,
    channel: SheetChannel,
    leakage: f64,
    leakage_scale: f64,
    gate: GateLaw,
    fringe: f64,
    drain_capacitance: f64,
    dispersion: Dispersion,
    kappa: f64,
}

#[derive(Clone, Copy, Debug)]
enum GateLaw {
    Stacks([DiodeStack; 2]),
    Hot(HotGate),
    Junctions { saturation: f64, scale: f64 },
}

/// The gate current of `gatemod=1` for half of the gate.
#[derive(Clone, Copy, Debug)]
struct HotGate {
    card: HotCard,
    half: f64,
    kelvin: f64,
}

/// Electrons for each square metre, and their derivative by the gate voltage.
#[derive(Clone, Copy)]
struct Electrons {
    density: Value,
    rate: Value,
}

impl HfetLaw {
    /// The electrons which the voltages call for, and those which conduct below `nmax`.
    fn electrons(&self, vgs: Value, above: Value, shift: Value) -> [Electrons; 2] {
        let x = exponent(above, self.subthreshold);
        let half = x.exp() * 0.5;
        let mut free = Electrons {
            density: soft_plus(x) * (2.0 * self.onset),
            rate: half / (half + 1.0) * (2.0 * self.onset / self.subthreshold),
        };
        // The manual lets the saturation current follow the first channel only, but ngspice
        // takes what both channels let through, as the current must pass both.
        if let Some(Second { depth, eta, threshold }) = self.second {
            let scale = eta * self.thermal;
            let onset = self.permittivity * scale / (2.0 * CHARGE * depth);
            let inverse = exponent(vgs - threshold + shift, scale).exp().recip() * (1.0 / onset);
            let share = (free.density * inverse + 1.0).recip();
            free.rate =
                (free.rate + free.density.square() * inverse * (1.0 / scale)) * share.square();
            free.density = free.density * share;
        }
        let mut total = free;
        let SheetChannel { most, sharpness, .. } = self.channel;
        let bound = ((total.density * (1.0 / most)).ln() * sharpness).exp();
        total.rate = total.rate * ((bound + 1.0).ln() * (-1.0 / sharpness - 1.0)).exp();
        total.density = limited(total.density, most, sharpness);
        [free, total]
    }

    /// Capacitance of the charge in the buffer layer, for each square metre.
    fn buffer(&self, vgs: Value) -> Value {
        let fall = exponent(vgs - self.buffer_threshold, self.buffer_scale).exp().recip();
        (fall * 2.0 + 1.0).recip() * (self.permittivity / self.buffer_depth)
    }

    fn channel(&self, vgs: Value, vds: Value) -> (Channel, Value) {
        let bare = vgs - self.threshold;
        let shift = self.lowering.volts(bare, vds);
        let above = bare + shift;
        let drive = overdrive(above, 2.0 * self.thermal, self.width);
        let [free, total] = self.electrons(vgs, above, shift);
        let (conductance, saturation) = self.channel.open(free.density, total.density, drive);
        // The gate voltage also moves the threshold that the drain has lowered.
        let moved = self.lowering.rate(bare, vds) + 1.0;
        let capacitance = total.rate * moved * CHARGE + self.buffer(vgs);
        let channel = Channel {
            conductance,
            saturation,
            knee: Dual::constant(self.knee),
            capacitance: capacitance * (self.channel.length * self.channel.width),
        };
        (channel, drive)
    }

    /// Current of a gate junction in reverse.
    fn leak(&self, v: Value) -> Value {
        exponential(v * -self.leakage_scale) * v * self.leakage
    }
}

impl HotGate {
    /// Currents of the gate towards source and drain, and the current that they add
    /// from source to drain, at `vds >= 0`.
    fn at(&self, vgs: Value, vds: Value, bias: &Bias) -> [Value; 3] {
        let HotCard { richardson, barrier, emission, heating, exponents, knees, correction } =
            self.card;
        let [mt1, mt2, mv1] = exponents;
        let [ck1, ck2, cm1, cm2, cm3] = knees;
        let vsat = bias.saturation;
        let held = |v: Value, most: Value, m: f64| super::shape::knee(v, most, Dual::constant(m));
        let across = held(vds, vsat * cm1 + cm2, mt2);
        // `v² / (1 + (v / knee)^m)^(1/m)` is `v` times a knee.
        let hot = across * held(across, vsat * ck1 + ck2, mt1) * heating + self.kelvin;
        let inverse = hot.recip() * (CHARGE / BOLTZMANN);
        let scale = self.half * richardson;
        let thermal = thermal_voltage(self.kelvin);
        let cold = scale * self.kelvin * self.kelvin * (-barrier / thermal).exp();
        let slope = (vgs - across) * (1.0 / emission[1]) - barrier;
        let drain = hot.square() * exponential(inverse * slope) * scale - cold;
        let source = (exponential(vgs * (1.0 / (emission[0] * thermal))) - 1.0) * cold;
        let short = held(vds, vsat * cm3, mv1);
        let more = bias.drive * short * correction[1] + 1.0;
        [source, drain, (source - more * drain) * correction[0]]
    }
}

impl Transistor for HfetLaw {
    fn forward(&self, [vgs, vds, _]: [Value; 3]) -> Bias {
        let (channel, drive) = self.channel(vgs, vds);
        let current = channel.current(vds) * (vds * self.lambda + 1.0);
        // The conductance with the gate held at the source.
        let far = if vds.slope[0] < 0.0 { 0 } else { 1 };
        let conductance = -current.slope[far];
        let capacitances = channel.capacitances(vds, self.charge_knee, self.share);
        Bias {
            current,
            fast: vds.chain(0.0, self.kappa * conductance),
            drive,
            saturation: channel.saturation,
            capacitances: capacitances.map(|part| part + self.fringe),
        }
    }

    fn operate(&self, [vgs, vgd, _]: [Value; 3], bias: Bias) -> Operation {
        let mut channel = bias.current;
        let gate = match &self.gate {
            GateLaw::Stacks([source, drain]) => [source.current(vgs), drain.current(vgd)],
            GateLaw::Junctions { saturation, scale } => {
                [vgs, vgd].map(|v| (exponential(v * (1.0 / scale)) - 1.0) * *saturation)
            }
            GateLaw::Hot(hot) if vgs.value >= vgd.value => {
                let [source, drain, extra] = hot.at(vgs, vgs - vgd, &bias);
                channel = channel - extra;
                [source, drain]
            }
            GateLaw::Hot(hot) => {
                let [drain, source, extra] = hot.at(vgd, vgd - vgs, &bias);
                channel = channel + extra;
                [source, drain]
            }
        };
        let [by_source, by_drain] = gate;
        Operation {
            channel,
            gate: [by_source + self.leak(vgs), by_drain + self.leak(vgd)],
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
        self.drain_capacitance
    }

    fn limits(&self) -> [f64; 3] {
        let (saturation, scale) = match &self.gate {
            GateLaw::Stacks([source, _]) => source.first(),
            GateLaw::Junctions { saturation, scale } => (*saturation, *scale),
            GateLaw::Hot(hot) => {
                let thermal = thermal_voltage(hot.kelvin);
                let cold = hot.half * hot.card.richardson * hot.kelvin * hot.kelvin;
                (cold * (-hot.card.barrier / thermal).exp(), hot.card.emission[0] * thermal)
            }
        };
        let saturation = if saturation > 0.0 { saturation } else { 1e-14 };
        [self.threshold, scale, critical_voltage(scale, saturation)]
    }
}
