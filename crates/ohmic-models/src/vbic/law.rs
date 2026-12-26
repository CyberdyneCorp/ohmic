//! The equations of VBIC at one temperature.
//!
//! They are written as in C. C. McAndrew, "VBIC Description and Derivation
//! Details" (equation numbers are those of that text), with the names of the
//! quantities in words. What the text leaves open was found by comparison with
//! the program ngspice 47: how smoothly quantities are kept above zero, that a
//! positive smoothing parameter of a junction selects the smooth capacitance,
//! and the breakdown of the base-emitter junction.

use crate::dual::Dual;
use crate::junction::exponential;

/// Number of controls: six voltages and the temperature.
pub(super) const CONTROLS: usize = 7;
/// Position of the temperature among them.
pub(super) const WARMTH: usize = 6;

/// A quantity with its derivatives by every control.
pub(super) type At = Dual<CONTROLS>;

/// Least normalized base charge, and the width in which it is approached.
const LEAST_CHARGE: f64 = 1e-4;
/// Square of the width, in volts, in which the voltage that drives the
/// avalanche approaches zero.
const AVALANCHE_WIDTH: f64 = 0.01;
/// The same for the magnitude of the voltage across the epitaxial collector.
const DRIFT_WIDTH: f64 = 0.01;

/// A quantity that depends on the temperature alone.
fn lift(value: Dual<1>) -> At {
    value.lift([WARMTH])
}

fn none() -> At {
    At::constant(0.0)
}

/// `x`, kept above zero: the root of `y (y - x) = square / 4`.
fn above_zero(x: At, square: f64) -> At {
    let root = (x.square() + square).sqrt();
    if x.value >= 0.0 {
        return (root + x) * 0.5;
    }
    // The same without the difference of two large numbers.
    0.5 * square / (root - x)
}

/// A current that grows exponentially with a voltage.
#[derive(Clone, Copy, Debug)]
pub(super) struct Exponential {
    pub(super) saturation: Dual<1>,
    /// Emission coefficient times thermal voltage.
    pub(super) scale: Dual<1>,
}

impl Exponential {
    pub(super) fn new(saturation: Dual<1>, scale: Dual<1>) -> Self {
        Self { saturation, scale }
    }

    /// The same law for a current that is `factor` times as large.
    pub(super) fn times(self, factor: Dual<1>) -> Self {
        Self { saturation: self.saturation * factor, ..self }
    }

    /// `exp(v / scale) - 1`.
    fn growth(self, v: At) -> At {
        let x = v / lift(self.scale);
        if x.value.abs() < 1.0 {
            let growth = x.value.exp_m1();
            return x.chain(growth, growth + 1.0);
        }
        exponential(x) - 1.0
    }

    pub(super) fn current(self, v: At) -> At {
        if self.saturation.value == 0.0 { none() } else { self.growth(v) * lift(self.saturation) }
    }
}

/// Both currents of a junction.
fn junction(currents: [Exponential; 2], v: At) -> At {
    currents[0].current(v) + currents[1].current(v)
}

/// The depletion layer of a junction with one farad at zero volts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Layer {
    potential: Dual<1>,
    grading: f64,
    /// Voltage where the capacitance stops following the grading law.
    knee: Dual<1>,
    /// Capacitance there.
    at_knee: f64,
    smoothing: f64,
    /// The charge that makes that at zero volts zero.
    origin: Dual<1>,
}

impl Layer {
    pub(super) fn new(potential: Dual<1>, grading: f64, knee: f64, smoothing: f64) -> Self {
        let mut layer = Self {
            potential,
            grading,
            knee: potential * knee,
            at_knee: (1.0 - knee).powf(-grading),
            smoothing,
            origin: Dual::constant(0.0),
        };
        if smoothing > 0.0 {
            layer.origin = layer.smooth(Dual::constant(0.0), potential, layer.knee);
        }
        layer
    }

    /// Charge by the grading law, below the potential.
    fn graded<const N: usize>(&self, v: Dual<N>, potential: Dual<N>) -> Dual<N> {
        let rest = 1.0 - self.grading;
        potential * (1.0 - (1.0 - v / potential).powf(rest)) / rest
    }

    /// The charge of (20) in one piece: up to a smooth minimum of the voltage
    /// and the knee it is graded, and what is above adds the capacitance there.
    fn smooth<const N: usize>(&self, v: Dual<N>, potential: Dual<N>, knee: Dual<N>) -> Dual<N> {
        let past = v - knee;
        let width = 2.0 * self.smoothing;
        let below = knee + (past - (past.square() + width * width).sqrt()) * 0.5;
        self.graded(below, potential) + (v - below) * self.at_knee
    }

    /// The charge at `v`.
    pub(super) fn charge(&self, v: At) -> At {
        let (potential, knee) = (lift(self.potential), lift(self.knee));
        if self.smoothing > 0.0 {
            return self.smooth(v, potential, knee) - lift(self.origin);
        }
        if v.value < knee.value {
            return self.graded(v, potential);
        }
        // As in SPICE, the capacitance goes on along its tangent.
        let past = v - knee;
        let slope = self.at_knee * self.grading / (potential - knee);
        self.graded(knee, potential) + past * (past * slope * 0.5 + self.at_knee)
    }
}

/// Weak avalanche in the base-collector junction, after W. J. Kloosterman and
/// H. C. de Graaff (1988).
#[derive(Clone, Copy, Debug)]
pub(super) struct Avalanche {
    pub(super) first: f64,
    pub(super) second: Dual<1>,
    /// Grading coefficient of the junction, less one.
    pub(super) exponent: f64,
}

impl Avalanche {
    /// Pairs of carriers for each one that crosses the junction, (41).
    fn gain(self, v: At, potential: Dual<1>) -> At {
        let drive = above_zero(lift(potential) - v, AVALANCHE_WIDTH);
        drive * self.first * (-(drive.powf(self.exponent) * lift(self.second))).exp()
    }
}

/// Breakdown of the base-emitter junction.
#[derive(Clone, Copy, Debug)]
pub(super) struct Breakdown {
    pub(super) voltage: Dual<1>,
    pub(super) law: Exponential,
}

impl Breakdown {
    fn current(self, v: At) -> At {
        let voltage = lift(self.voltage);
        self.law.current(-voltage) - self.law.current(-voltage - v)
    }
}

/// The epitaxial collector, whose resistance falls when the base pushes into it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Collector {
    pub(super) conductance: Dual<1>,
    /// Voltage at which the drift velocity saturates, if it does.
    pub(super) drift_voltage: Option<Dual<1>>,
    pub(super) doping: Dual<1>,
    /// Increases the drift voltage at high voltages; zero does not.
    pub(super) high_field: f64,
    /// Charge of the carriers in it.
    pub(super) charge: f64,
}

impl Collector {
    /// Twice the electrons at one end, by the doping, less one: (58).
    fn injection(&self, v: At, thermal: Dual<1>) -> At {
        if self.doping.value == 0.0 {
            return At::constant(1.0);
        }
        (exponential(v / lift(thermal)) * lift(self.doping) + 1.0).sqrt()
    }

    /// The current of (57) and (59) that `across` drives, with the injection
    /// at the end of the base and at that of the buried layer. Also the
    /// conductance to `across` while the injection stays the same.
    fn current(&self, across: At, [inner, outer]: [At; 2], thermal: Dual<1>) -> (At, f64) {
        let ratio = ((inner + 1.0) / (outer + 1.0)).ln();
        let drive = across + (inner - outer - ratio) * lift(thermal);
        let conductance = lift(self.conductance);
        let Some(voltage) = self.drift_voltage.map(lift) else {
            return (drive * conductance, conductance.value);
        };
        let (mut limit, mut limit_slope) = (voltage, 0.0);
        if self.high_field > 0.0 {
            let magnitude = (across.square() + DRIFT_WIDTH).sqrt();
            limit = limit + magnitude * (0.5 / self.high_field);
            limit_slope = 0.5 / self.high_field * across.value / magnitude.value;
        }
        let part = drive / limit;
        let square = part.square() + 1.0;
        let slope = (1.0 + part.value.powi(3) * limit_slope) / square.value.powf(1.5);
        (drive * conductance / square.sqrt(), conductance.value * slope)
    }
}

/// Parameters of the diffusion charges, which do not depend on temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct Transit {
    pub(super) forward: f64,
    pub(super) by_width: f64,
    pub(super) by_bias: f64,
    /// Voltage of its dependence on the base-collector voltage; zero for none.
    pub(super) voltage: f64,
    pub(super) current: f64,
    pub(super) reverse: f64,
}

impl Transit {
    /// The forward transit time (23). `forward` is the current without base charge.
    fn time(self, width: At, collector: At, forward: At) -> At {
        let mut factor = At::constant(1.0);
        if self.by_bias > 0.0 && forward.value > 0.0 {
            let share = forward / (forward + self.current);
            factor = share.square() * self.by_bias;
            if self.voltage > 0.0 {
                factor = factor * exponential(collector / self.voltage);
            }
            factor = factor + 1.0;
        }
        factor * (width * self.by_width + 1.0) * self.forward
    }
}

/// The controlling voltages, each between two inner nodes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Voltages {
    /// Inner base to emitter, and extrinsic base to emitter.
    pub(super) emitter: At,
    pub(super) outer_emitter: At,
    /// Inner base to inner collector, and to the collector behind the epitaxial one.
    pub(super) collector: At,
    pub(super) outer_collector: At,
    /// Extrinsic base to the base of the parasitic transistor, and substrate to there.
    pub(super) parasitic_emitter: At,
    pub(super) parasitic_collector: At,
}

impl Voltages {
    pub(super) fn new(at: [f64; CONTROLS]) -> Self {
        let [emitter, outer_emitter, collector, outer_collector, first, second, _] =
            At::variables(at);
        Self {
            emitter,
            outer_emitter,
            collector,
            outer_collector,
            parasitic_emitter: first,
            parasitic_collector: second,
        }
    }

    /// Across the epitaxial collector, from its outer end.
    pub(super) fn epitaxial(&self) -> At {
        self.collector - self.outer_collector
    }

    /// Across the inner base resistance, from its outer end.
    pub(super) fn inner_base(&self) -> At {
        self.outer_emitter - self.emitter
    }

    /// Across the base resistance of the parasitic transistor, from its base
    /// to the collector.
    pub(super) fn parasitic_base(&self) -> At {
        self.inner_base() + self.outer_collector - self.parasitic_emitter
    }
}

/// Static currents at one bias.
#[derive(Clone, Copy, Debug)]
pub(super) struct Core {
    /// Forward and reverse part of the transport current, collector to emitter.
    pub(super) forward: At,
    pub(super) reverse: At,
    /// The same without the division by the base charge.
    injected: [At; 2],
    /// Base currents into the emitter, from the inner and the extrinsic base.
    pub(super) emitter: At,
    pub(super) outer_emitter: At,
    /// From the inner base into the collector, less the avalanche current.
    pub(super) collector: At,
    /// Currents into the base of the parasitic transistor.
    pub(super) parasitic_emitter: At,
    pub(super) parasitic_collector: At,
    /// Transport current of the parasitic transistor, into the substrate.
    pub(super) parasitic: At,
    parasitic_injected: At,
    /// Through the resistances that depend on the bias.
    pub(super) epitaxial: At,
    pub(super) inner_base: At,
    pub(super) parasitic_base: At,
    /// Conductance of the epitaxial collector, of the inner base, and of the
    /// base of the parasitic transistor.
    pub(super) conductances: [f64; 3],
    /// Normalized base charge, and its part from the width of the base.
    base_charge: At,
    width: At,
    injection: [At; 2],
    emitter_layer: At,
    collector_layer: At,
}

/// Charges at one bias, named like the currents.
#[derive(Clone, Copy, Debug)]
pub(super) struct Charges {
    pub(super) emitter: At,
    pub(super) outer_emitter: At,
    pub(super) collector: At,
    pub(super) outer_collector: At,
    pub(super) parasitic_emitter: At,
    pub(super) parasitic_collector: At,
}

/// The equations of a transistor of area one at its temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct VbicLaw {
    pub(super) thermal: Dual<1>,
    /// Siemens of the resistances that do not depend on the bias.
    pub(super) collector: Dual<1>,
    pub(super) base: Dual<1>,
    pub(super) emitter: Dual<1>,
    pub(super) substrate: Dual<1>,
    /// Siemens without base charge.
    pub(super) inner_base: Dual<1>,
    pub(super) parasitic_base: Dual<1>,
    pub(super) epitaxial: Collector,
    pub(super) transport: Exponential,
    pub(super) reverse: Exponential,
    pub(super) base_emitter: [Exponential; 2],
    pub(super) base_collector: [Exponential; 2],
    pub(super) parasitic: Exponential,
    pub(super) parasitic_emitter: [Exponential; 2],
    pub(super) parasitic_collector: [Exponential; 2],
    /// Shares of the base-emitter junction at the inner base, and of the
    /// parasitic transistor under the control of the extrinsic base.
    pub(super) inner_share: f64,
    pub(super) parasitic_share: f64,
    /// Reciprocals of the reverse and the forward Early voltage.
    pub(super) inverse_early: [f64; 2],
    /// Reciprocals of the forward, reverse and parasitic knee current.
    pub(super) inverse_knee: [Dual<1>; 3],
    pub(super) knee_exponent: f64,
    /// Whether the base charge follows the formula of Gummel and Poon.
    pub(super) gummel_poon: bool,
    pub(super) avalanche: Option<Avalanche>,
    pub(super) breakdown: Option<Breakdown>,
    pub(super) emitter_layer: Layer,
    pub(super) collector_layer: Layer,
    pub(super) substrate_layer: Layer,
    /// Farads at zero volts: emitter, collector, parasitic emitter and collector.
    pub(super) capacitances: [Dual<1>; 4],
    pub(super) substrate_overlap: f64,
    pub(super) transit: Transit,
}

/// `factor` times the charge of a layer, or nothing if the factor is zero.
fn stored(factor: Dual<1>, charge: impl FnOnce() -> At) -> At {
    if factor.value == 0.0 { none() } else { charge() * lift(factor) }
}

impl VbicLaw {
    /// The normalized base charge (18) and its part `q1` from the width of the base.
    fn base_charge(&self, layers: [At; 2], injected: [At; 2]) -> [At; 2] {
        let depletion = layers[0] * self.inverse_early[0] + layers[1] * self.inverse_early[1];
        let above = depletion + (1.0 - LEAST_CHARGE);
        let width = above_zero(above, LEAST_CHARGE * LEAST_CHARGE) + LEAST_CHARGE;
        let [forward, reverse, _] = self.inverse_knee.map(lift);
        let injection = (injected[0] * forward + injected[1] * reverse) * 4.0;
        if injection == none() {
            return [width, width];
        }
        let exponent = self.knee_exponent;
        let charge = if self.gummel_poon {
            width * (positive(injection + 1.0).powf(exponent) + 1.0)
        } else {
            width + positive(width.powf(1.0 / exponent) + injection).powf(exponent)
        };
        [charge * 0.5, width]
    }

    /// The parasitic transistor: transport current, the same without base
    /// charge, and that charge.
    fn parasitic(&self, v: &Voltages) -> [At; 3] {
        let (law, share) = (self.parasitic, self.parasitic_share);
        if law.saturation.value == 0.0 {
            return [none(), none(), At::constant(1.0)];
        }
        let forward =
            law.current(v.parasitic_emitter) * share + law.current(v.collector) * (1.0 - share);
        let injection = forward * lift(self.inverse_knee[2]) * 4.0;
        let charge = (positive(injection + 1.0).sqrt() + 1.0) * 0.5;
        [(forward - law.current(v.parasitic_collector)) / charge, forward, charge]
    }

    /// The base-emitter current per unit of [`Self::inner_share`].
    fn emitter_current(&self, v: At) -> At {
        let current = junction(self.base_emitter, v);
        self.breakdown.map_or(current, |breakdown| current + breakdown.current(v))
    }

    /// The static currents. `gmin` lies across every junction.
    pub(super) fn core(&self, v: &Voltages, gmin: f64) -> Core {
        let layers =
            [self.emitter_layer.charge(v.emitter), self.collector_layer.charge(v.collector)];
        let injected = [self.transport.current(v.emitter), self.reverse.current(v.collector)];
        let [base_charge, width] = self.base_charge(layers, injected);
        let [forward, reverse] = injected.map(|current| current / base_charge);
        let collector = junction(self.base_collector, v.collector);
        let avalanche = self.avalanche.map_or(none(), |avalanche| {
            let crossing = forward - reverse - collector;
            crossing * avalanche.gain(v.collector, self.collector_layer.potential)
        });
        let [parasitic, parasitic_injected, parasitic_charge] = self.parasitic(v);
        let thermal = self.thermal;
        let injection =
            [v.collector, v.outer_collector].map(|v| self.epitaxial.injection(v, thermal));
        let (epitaxial, conductance) = self.epitaxial.current(v.epitaxial(), injection, thermal);
        let inner_base = base_charge * lift(self.inner_base);
        let parasitic_base = parasitic_charge * lift(self.parasitic_base);
        Core {
            forward,
            reverse,
            injected,
            emitter: self.emitter_current(v.emitter) * self.inner_share + v.emitter * gmin,
            outer_emitter: self.emitter_current(v.outer_emitter) * (1.0 - self.inner_share)
                + v.outer_emitter * gmin,
            collector: collector - avalanche + v.collector * gmin,
            parasitic_emitter: junction(self.parasitic_emitter, v.parasitic_emitter)
                + v.parasitic_emitter * gmin,
            parasitic_collector: junction(self.parasitic_collector, v.parasitic_collector)
                + v.parasitic_collector * gmin,
            parasitic,
            parasitic_injected,
            epitaxial,
            inner_base: inner_base * v.inner_base(),
            parasitic_base: parasitic_base * v.parasitic_base(),
            conductances: [conductance, inner_base.value, parasitic_base.value],
            base_charge,
            width,
            injection,
            emitter_layer: layers[0],
            collector_layer: layers[1],
        }
    }

    /// The charges (22) to (26), (47) and (48).
    pub(super) fn charges(&self, v: &Voltages, core: &Core) -> Charges {
        let [emitter, collector, parasitic_emitter, parasitic_collector] = self.capacitances;
        let [forward, reverse] = core.injected;
        let time = self.transit.time(core.width, v.collector, forward);
        let [inner, outer] = core.injection.map(|injection| injection * self.epitaxial.charge);
        Charges {
            emitter: core.emitter_layer * lift(emitter) * self.inner_share
                + time * forward / core.base_charge,
            outer_emitter: stored(emitter * (1.0 - self.inner_share), || {
                self.emitter_layer.charge(v.outer_emitter)
            }),
            collector: core.collector_layer * lift(collector)
                + reverse * self.transit.reverse
                + inner,
            outer_collector: outer,
            parasitic_emitter: stored(parasitic_emitter, || {
                self.collector_layer.charge(v.parasitic_emitter)
            }) + core.parasitic_injected * self.transit.reverse,
            parasitic_collector: stored(parasitic_collector, || {
                self.substrate_layer.charge(v.parasitic_collector)
            }) + v.parasitic_collector * self.substrate_overlap,
        }
    }
}

/// Keeps the argument of a root above zero, which a small knee current could
/// otherwise make negative in reverse.
fn positive(value: At) -> At {
    if value.value > LEAST_CHARGE { value } else { At::constant(LEAST_CHARGE) }
}
