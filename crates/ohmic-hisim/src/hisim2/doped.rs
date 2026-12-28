//! A channel that is doped like source and drain, so that it conducts without a
//! gate voltage: `codep=1`.
//!
//! Derived from `hsm2eval_dep.h` of HiSIM2 2.8.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::channel::{Channel, Mobility, Surface, smoothly_below};
use super::law::Law;
use super::threshold::Frame;
use crate::common::constants::{CHARGE, ROUNDING, SILICON};
use crate::common::{SMALL, above_by, below_by, power};

/// Steps of the iterations, and the one in volts that is the last.
const STEPS: usize = 150;
const CLOSE: f64 = 5e-13;
/// Largest step in volts.
const LARGEST: f64 = 0.5;

/// Constants of the doped layer and the substrate below it.
struct Doping {
    beta: f64,
    /// Thickness of the layer.
    thickness: f64,
    /// Doping of the layer by that of the substrate.
    ratio: f64,
    /// Charge per volume of layer and substrate.
    layer: f64,
    substrate: f64,
    built_in: f64,
    /// `cnst0` and `cnst1`.
    constant: f64,
    minority: f64,
    /// Twice the Fermi potential of the layer.
    potential: f64,
}

/// The potentials at one end: at the surface, and where the layer is neutral.
#[derive(Clone, Copy)]
struct Potentials<const N: usize> {
    surface: Dual<N>,
    body: Dual<N>,
}

/// What does not change while the potentials of one end are found.
#[derive(Clone, Copy)]
struct End<const N: usize> {
    /// Voltage of this end, of the gate as `Vgp`, and of the bulk.
    volts: Dual<N>,
    gate: Dual<N>,
    bulk: Dual<N>,
    oxide: Dual<N>,
}

/// Charges per area at one end.
struct Charges<const N: usize> {
    /// Of the electrons at the surface and of the whole surface: `Q_n`, `Q_s`.
    electrons: Dual<N>,
    surface: Dual<N>,
    /// `Q_sub`, `Q_s_dep`, `Q_b_dep` and `Q_sub_dep`.
    holes: Dual<N>,
    depleted: Dual<N>,
    at_junction: Dual<N>,
    in_substrate: Dual<N>,
    /// Electrons for the current: `Q_n_cur`.
    current: Dual<N>,
}

/// How the gate depletes the layer at one end.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Accumulation or depletion with a layer that the junction depletes fully.
    Full,
    /// Any other.
    Partial,
}

/// `exp(x) - 1 - x` for `x` of any size.
fn beyond_linear<const N: usize>(x: Dual<N>) -> Dual<N> {
    let v = x.value;
    let growth = v.exp_m1();
    let value = if v.abs() < 1e-3 { v * v * (0.5 + v / 6.0 + v * v / 24.0) } else { growth - v };
    x.chain(value, growth)
}

/// The sign of `x`, with 1 for zero.
fn sign(x: f64) -> f64 {
    if x >= 0.0 { 1.0 } else { -1.0 }
}

/// The two steps of Newton's method for `f` and `g` with their slopes.
fn step(f: Dual<2>, g: Dual<2>) -> [f64; 2] {
    let determinant = f.slope[0] * g.slope[1] - g.slope[0] * f.slope[1];
    [
        (g.slope[1] * f.value - f.slope[1] * g.value) / determinant,
        (f.slope[0] * g.value - g.slope[0] * f.value) / determinant,
    ]
}

fn frozen<const N: usize, const M: usize>(x: Dual<N>) -> Dual<M> {
    Dual::constant(x.value)
}

impl Doping {
    fn new(law: &Law, card: &Card) -> Self {
        let (heat, size) = (&law.heat, &law.size);
        let layer = CHARGE * heat.doping;
        Self {
            beta: heat.beta,
            thickness: card.plain.tndep,
            ratio: heat.doping / size.doping,
            layer,
            substrate: CHARGE * size.doping,
            built_in: heat.doped.built_in,
            constant: heat.charge,
            minority: heat.minority,
            potential: heat.doped.potential,
        }
    }

    /// The potential at the junction for that in the neutral layer: `phi_j`.
    fn junction<const N: usize>(&self, body: Dual<N>, bulk: Dual<N>) -> Dual<N> {
        (self.ratio * body + bulk - self.built_in) / (1.0 + self.ratio)
    }

    /// Width in the layer that a voltage depletes.
    fn width<const N: usize>(&self, volts: Dual<N>) -> Dual<N> {
        (2.0 * SILICON / self.layer * volts + SMALL).sqrt()
    }

    /// That of the junction, less than the thickness of the layer.
    fn junction_width<const N: usize>(&self, volts: Dual<N>, bend: f64) -> Dual<N> {
        below_by(self.width(volts), Dual::constant(self.thickness), bend, 4)
    }

    /// The charge in the substrate.
    fn substrate_charge<const N: usize>(&self, junction: Dual<N>, bulk: Dual<N>) -> Dual<N> {
        let volts = junction - bulk + self.built_in;
        -(2.0 * SILICON * self.substrate * volts + SMALL).sqrt()
    }

    /// `phib_ref`.
    fn reference<const N: usize>(&self, junction: Dual<N>, surface: Dual<N>) -> Dual<N> {
        let whole = self.layer * self.thickness * self.thickness / SILICON;
        0.5 * (junction - surface).square() / whole + 0.5 * (junction + surface) + whole / 8.0
    }

    /// The charge at the surface: `Q_s`.
    fn surface_charge<const N: usize>(&self, at: &Potentials<N>, bulk: Dual<N>) -> Dual<N> {
        let across = self.beta * (at.surface - at.body);
        let electrons = beyond_linear(across) + 1e-15;
        if across.value >= 0.0 {
            return -(self.constant * electrons.sqrt());
        }
        self.constant * (electrons + self.holes(at, bulk)).sqrt()
    }

    fn holes<const N: usize>(&self, at: &Potentials<N>, bulk: Dual<N>) -> Dual<N> {
        let of = |x: Dual<N>| (self.beta * (bulk - x)).exp();
        self.minority * (of(at.surface) - of(at.body))
    }

    /// The two equations for the potentials.
    fn balance<const N: usize>(&self, end: &End<N>, at: &Potentials<N>) -> [Dual<N>; 2] {
        let zero = Dual::constant(0.0);
        let junction = self.junction(at.body, end.bulk);
        let across = above_by(at.body - junction, zero, 0.1, 4);
        let body = self.layer * self.junction_width(across, 1e-8);
        let reference = self.reference(junction, at.surface);
        [
            at.body - below_by(reference, end.volts, 0.12, 8),
            end.oxide * (end.gate - at.surface)
                + self.surface_charge(at, end.bulk)
                + body
                + self.substrate_charge(junction, end.bulk),
        ]
    }

    /// Whether the junction alone depletes the whole layer.
    fn is_full<const N: usize>(&self, end: &End<N>) -> bool {
        let volts = end.volts.value - end.bulk.value + self.built_in;
        let width = (2.0 * SILICON / self.layer / (1.0 + self.ratio) * volts).sqrt();
        width > self.thickness
    }

    /// The potentials with which the iteration starts, and the mode.
    fn guess(&self, end: &End<1>) -> ([f64; 2], Mode) {
        let (volts, gate, bulk) = (end.volts.value, end.gate.value, end.bulk.value);
        let per_square = self.layer / (2.0 * SILICON);
        let is_full = self.is_full(end);
        let (first, second, body, most) = if is_full {
            let junction = self.junction(end.volts, end.bulk);
            let width = self.junction_width(end.volts - junction, 1e-8);
            let charge = self.layer * width + self.substrate_charge(junction, end.bulk);
            let first = volts - (charge / end.oxide).value;
            let depth = self.thickness * self.ratio;
            let junction = self.substrate / (2.0 * SILICON) * depth * depth + bulk - self.built_in;
            let body = junction + per_square * self.thickness * self.thickness;
            (first, body, body, body)
        } else {
            let body = self.neutral(end);
            (volts, volts, body, volts)
        };
        let mode = if is_full && gate > second.min(first) { Mode::Full } else { Mode::Partial };
        let factor = (end.oxide.value / self.constant).powi(2);
        if gate > first {
            let surface =
                (factor * (gate - volts).powi(2)).ln() / (self.beta + 2.0 / (gate - volts)) + volts;
            return ([surface.max(volts + 1e-7), volts], mode);
        }
        if gate > second {
            return ([body, body], mode);
        }
        let depth = 2.0 * SILICON * self.layer * (most + self.potential - bulk);
        let threshold = bulk - self.potential - depth.max(0.0).sqrt() / end.oxide.value;
        let guess = if gate > threshold {
            self.depleted(end, factor, body, most)
        } else {
            self.inverted(end, factor, body)
        };
        (guess, mode)
    }

    /// The neutral potential where only a part of the layer is depleted.
    fn neutral(&self, end: &End<1>) -> f64 {
        let volts = end.volts.value - end.bulk.value + self.built_in;
        // The parts of the voltage in layer and substrate.
        let junction = end.bulk.value - self.built_in + volts * self.ratio / (1.0 + self.ratio);
        junction + volts / (1.0 + self.ratio)
    }

    /// A guess for a depleted surface.
    fn depleted(&self, end: &End<1>, factor: f64, body: f64, most: f64) -> [f64; 2] {
        let gate = end.gate.value;
        let linear = self.beta - 2.0 * factor * gate;
        let surface = |body: f64| {
            let constant = factor * gate * gate - self.beta * body;
            let root = (linear * linear - 4.0 * factor * constant).max(0.0).sqrt();
            ((root - linear) / (2.0 * factor)).min(most - 1e-7)
        };
        self.fit(end, body, surface)
    }

    /// A guess for an inverted surface.
    fn inverted(&self, end: &End<1>, factor: f64, body: f64) -> [f64; 2] {
        let gate = end.gate.value;
        let carriers = factor / self.minority;
        let surface =
            ((carriers * gate * gate).ln() - self.beta * end.bulk.value) / (2.0 / gate - self.beta);
        self.fit(end, body, |_| surface)
    }

    /// Lowers the neutral potential until both depleted parts fit into the layer.
    fn fit(&self, end: &End<1>, mut body: f64, surface: impl Fn(f64) -> f64) -> [f64; 2] {
        let least = end.bulk.value - self.built_in + ROUNDING;
        let width = |volts: f64| (2.0 * SILICON / self.layer * volts.max(0.0)).sqrt();
        let excess = |body: f64| {
            let junction = self.junction(Dual::<1>::constant(body), end.bulk).value;
            width(body - surface(body)) + width(body - junction) - self.thickness
        };
        if excess(body) > 0.0 {
            let (mut low, mut high) = (least, body);
            for _ in 0..40 {
                let middle = 0.5 * (low + high);
                if excess(middle) > 0.0 { high = middle } else { low = middle }
            }
            body = 0.5 * (low + high);
        }
        [surface(body).min(body - 1e-9), body]
    }

    /// Solves for the potentials at one end.
    fn solve<const N: usize>(&self, end: &End<N>) -> (Potentials<N>, Mode) {
        let of = |x: Dual<N>| Dual::constant(x.value);
        let still = End {
            volts: of(end.volts),
            gate: of(end.gate),
            bulk: of(end.bulk),
            oxide: of(end.oxide),
        };
        let ([mut surface, mut body], mode) = self.guess(&still);
        let still: End<2> = End {
            volts: frozen(end.volts),
            gate: frozen(end.gate),
            bulk: frozen(end.bulk),
            oxide: frozen(end.oxide),
        };
        let mut slopes = [Dual::constant(0.0); 2];
        for _ in 0..STEPS {
            let [s, b] = Dual::variables([surface, body]);
            slopes = self.balance(&still, &Potentials { surface: s, body: b });
            let [mut by_surface, mut by_body] = step(slopes[0], slopes[1]);
            if by_surface.abs().max(by_body.abs()) > LARGEST {
                by_surface = by_surface.abs().min(LARGEST) * sign(by_surface);
                by_body = by_body.abs().min(LARGEST) * sign(by_body);
            }
            surface -= by_surface;
            body -= by_body;
            if by_surface.abs() <= CLOSE && by_body.abs() <= CLOSE {
                break;
            }
        }
        // The slopes by the rule for implicit functions.
        let at = Potentials { surface: Dual::constant(surface), body: Dual::constant(body) };
        let rest = self.balance(end, &at);
        let mut found = [Dual::constant(surface), Dual::constant(body)];
        for index in 0..N {
            let [f, g] = [0, 1].map(|row| Dual { value: rest[row].slope[index], ..slopes[row] });
            let moved = step(f, g);
            found[0].slope[index] = -moved[0];
            found[1].slope[index] = -moved[1];
        }
        (Potentials { surface: found[0], body: found[1] }, mode)
    }

    /// The charges at one end. `bend` is that of the depleted width in metres.
    fn charges<const N: usize>(
        &self,
        end: &End<N>,
        at: &Potentials<N>,
        mode: Mode,
        bend: f64,
    ) -> Charges<N> {
        let zero = Dual::constant(0.0);
        let junction = self.junction(at.body, end.bulk);
        let is_gathered = at.surface.value >= at.body.value;
        let across = at.body - junction;
        let across = if is_gathered { across } else { above_by(across, zero, 0.1, 4) };
        let surface = self.surface_charge(at, end.bulk);
        let (holes, depleted) = if is_gathered || mode == Mode::Full {
            (zero, zero)
        } else {
            let volts = self.beta * (at.body - at.surface);
            let whole = (volts + self.holes(at, end.bulk)).sqrt();
            let electrons = beyond_linear(-volts) + 1e-15;
            (self.constant * (whole - volts.sqrt()), self.constant * electrons.sqrt())
        };
        let above = above_by(at.surface - end.volts, zero, 0.06, 4);
        Charges {
            electrons: if is_gathered { surface } else { zero },
            surface,
            holes,
            depleted,
            at_junction: self.layer * self.junction_width(across, bend),
            in_substrate: self.substrate_charge(junction, end.bulk),
            current: -(self.constant * (beyond_linear(self.beta * above) + SMALL).sqrt()),
        }
    }

    /// The electrons that the resistance of the layer has, and those behind it:
    /// `Qn_res0` and `Qn_bac0`, with the sign turned.
    fn resistive<const N: usize>(
        &self,
        end: &End<N>,
        at: &Potentials<N>,
        mode: Mode,
    ) -> [Dual<N>; 2] {
        let zero = Dual::constant(0.0);
        let junction = self.junction(at.body, end.bulk);
        let below = self.junction_width(above_by(at.body - junction, zero, 0.1, 4), 1e-8);
        let above = self.width(above_by(at.body - at.surface, zero, 0.1, 4));
        let open = above_by(self.thickness - below - above, Dual::constant(1e-20), 1e-14, 4);
        let potential =
            if mode == Mode::Full { at.surface } else { self.reference(junction, at.surface) };
        let potential = below_by(potential, end.volts, 0.8, 4);
        let density = (self.beta * (potential - end.volts)).exp();
        [self.layer * open, self.layer * density * below]
    }
}

/// `x`, but less than `limit`, from which it differs only within the part 0.8 of
/// it. Both are above zero.
fn below_part<const N: usize>(x: Dual<N>, limit: Dual<N>) -> Dual<N> {
    limit * below_by(x / limit, Dual::constant(1.0), 0.8, 4)
}

impl Law {
    /// The channel, for a transistor with a doped one.
    pub(super) fn doped_channel<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
    ) -> Channel<N> {
        let doping = Doping::new(self, card);
        let shift = self.shift(card, frame, Dual::constant(0.0));
        let gate = frame.volts.gate - self.p.vfbc + shift.total - shift.in_gate + ROUNDING * 1e7;
        let source_end =
            End { volts: Dual::constant(0.0), gate, bulk: frame.volts.bulk, oxide: frame.oxide };
        let (mut source, mode) = doping.solve(&source_end);
        settle(&mut source, mode);
        let at_source = doping.charges(&source_end, &source, mode, 5e-8);
        let drain_end = End { volts: self.doped_drain(frame, gate), ..source_end };
        let (mut drain, drain_mode) = doping.solve(&drain_end);
        settle(&mut drain, drain_mode);
        let at_drain = doping.charges(&drain_end, &drain, drain_mode, 1e-8);
        let rise = drain.surface - source.surface;
        let rise = if rise.value < 0.0 { rise - rise.value } else { rise } + ROUNDING;
        let surface = Surface { shift, gate, source: source.surface, rise, layers: None };
        let mobile = -at_source.current;
        let drift = doping.drift(&at_source, &at_drain, rise);
        let mobility = self.doped_surface_mobility(card, mobile, rise, drift);
        let resistive = doping.resistive(&source_end, &source, mode);
        let half = |sum: Dual<N>| -0.5 * sum;
        let electrons = at_source.electrons + at_drain.electrons;
        let bulk =
            at_source.holes + at_drain.holes + at_source.in_substrate + at_drain.in_substrate;
        let more =
            at_source.depleted + at_drain.depleted + at_source.at_junction + at_drain.at_junction;
        let conducts = at_source.electrons.value < -SMALL;
        let mut channel = Channel {
            surface,
            balanced: self.balanced_source(card, frame, &surface),
            conducts,
            bulk: half(bulk),
            mobile: half(electrons + more),
            noisy: half(electrons),
            share: Dual::constant(0.5),
            at_source: -at_source.electrons,
            overdrive: Dual::constant(0.0),
            drift,
            pinch: Dual::constant(0.0),
            length: Dual::constant(self.size.length),
            edge: self.pinch_off(frame, &surface, conducts),
            mobility,
            current: Dual::constant(0.0),
        };
        channel.current = self.doped_current(card, frame, &channel, resistive);
        channel
    }

    /// The voltage up to which the drain moves the potential of the surface.
    fn doped_drain<const N: usize>(&self, frame: &Frame<N>, gate: Dual<N>) -> Dual<N> {
        let zero = Dual::constant(0.0);
        let edge = self.doped_saturation(frame, gate + 2.0);
        let edge = above_by(edge, Dual::constant(0.3), 0.2, 8);
        let drain = smoothly_below(frame.volts.drain, edge, self.size.smoothing);
        below_part(drain, above_by(gate, zero, 0.5, 4) + SMALL)
    }

    /// The voltage where the gate voltage `above` depletes the layer.
    fn doped_saturation<const N: usize>(&self, frame: &Frame<N>, above: Dual<N>) -> Dual<N> {
        let charge = CHARGE * self.heat.doping * SILICON / frame.oxide.square();
        let inner = 1.0 + 2.0 / charge * (above - self.heat.volts - frame.bulk);
        let root = (above_by(inner, Dual::constant(0.0), 2.0, 4) + SMALL).sqrt();
        above + charge * (1.0 - root)
    }

    /// The mobility at the surface, for the electrons `mobile` that the gate gathers.
    fn doped_surface_mobility<const N: usize>(
        &self,
        card: &Card,
        mobile: Dual<N>,
        rise: Dual<N>,
        drift: Dual<N>,
    ) -> Mobility<N> {
        let size = &self.size.mobility;
        let field = size.shares[1] / 1e2 * mobile / self.by_drain(card, rise);
        let coulomb = size.coulomb[0] + size.coulomb[1] * mobile / (CHARGE * 1e15);
        let resistance = coulomb.recip()
            + self.heat.phonon * power(field, card.plain.mueph0)
            + power(field, size.surface) / self.p.muesr1;
        let along = drift / (self.heat.beta * (mobile + SMALL) * self.size.length);
        self.slowed(card, 1e-4 / resistance, along)
    }

    /// The current through the layer by its electrons, with the mobility for two
    /// parameters.
    fn doped_layer<const N: usize>(
        &self,
        card: &Card,
        electrons: Dual<N>,
        rise: Dual<N>,
        along: Dual<N>,
        [coulomb, by_charge]: [f64; 2],
    ) -> Dual<N> {
        let plain = &card.plain;
        let across = electrons / self.by_drain(card, rise);
        let coulomb = coulomb + by_charge * electrons / (CHARGE * 1e15) + SMALL;
        let resistance = coulomb.recip() + self.heat.doped.phonon * power(across, plain.depmueph0);
        let low = 1e-4 / resistance;
        let ratio = low * along / self.heat.doped.velocity.max(1e-30) + SMALL;
        let slowed = (1.0 + ratio.powf(plain.depbb)).powf(1.0 / plain.depbb);
        self.size.whole_width * electrons * low / slowed * along
    }

    /// The whole current.
    fn doped_current<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
        [open, behind]: [Dual<N>; 2],
    ) -> Dual<N> {
        let doped = &self.heat.doped;
        let [more, factor] = doped.saturation;
        let edge = self.doped_saturation(frame, channel.surface.gate + more) * factor;
        let edge = above_by(edge, Dual::constant(doped.leak), 1.0, 8) + ROUNDING;
        let along = smoothly_below(frame.volts.drain, edge, self.size.smoothing) / channel.length;
        let rise = channel.surface.rise;
        let factor = self.width_by_length(channel.length) * channel.mobility.actual;
        let mut current = factor * channel.drift
            + self.doped_layer(card, open, rise, along, doped.mobility)
            + self.doped_layer(card, behind, rise, along, doped.back_mobility);
        let beside = self.beside(card, frame, &channel.surface);
        if beside.value > 0.0 {
            current = current + factor * rise * beside;
        }
        self.with_resistance(card, frame.volts.drain, current)
    }
}

impl Doping {
    /// `Idd`, the current by drift and diffusion of the electrons at the surface.
    fn drift<const N: usize>(
        &self,
        source: &Charges<N>,
        drain: &Charges<N>,
        rise: Dual<N>,
    ) -> Dual<N> {
        let least = {
            let x: f64 = self.beta * 0.08;
            self.constant * (x.exp_m1() - x).sqrt()
        };
        let sum = above_by(-(source.surface + drain.surface), Dual::constant(0.0), least, 4);
        0.5 * self.beta * sum * rise + drain.current - source.current
    }
}

/// Keeps the neutral potential below that of the surface where the junction
/// depletes the layer.
fn settle<const N: usize>(at: &mut Potentials<N>, mode: Mode) {
    if mode == Mode::Full {
        at.body = below_by(at.body, at.surface, 0.04, 4);
    }
}
