//! Charges and current of the channel.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::{Card, Resistances};
use super::law::{Law, Volts};
use super::potential::{Balance, Layer, STRONG, WEAK, accumulated};
use super::threshold::{Frame, Shift};
use crate::common::constants::{CHARGE, ROUNDING, SILICON};
use crate::common::{SMALL, above_zero, balanced, power, saturated};

/// Keeps the charge of the channel off zero, in coulombs per square metre.
const LEAST_CHARGE: f64 = 1e-200;

/// The potentials at both ends of the channel.
#[derive(Clone, Copy, Debug)]
pub(super) struct Surface<const N: usize> {
    pub(super) shift: Shift<N>,
    /// Gate voltage less that of the flat bands: `Vgp`.
    pub(super) gate: Dual<N>,
    /// At the source, and at the drain more than there: `Ps0`, `Pds`.
    pub(super) source: Dual<N>,
    pub(super) rise: Dual<N>,
    /// The charges at both ends, unless the gate gathers those of the bulk.
    pub(super) layers: Option<[Layer<N>; 2]>,
}

/// The channel at one bias.
#[derive(Clone, Copy, Debug)]
pub(super) struct Channel<const N: usize> {
    pub(super) surface: Surface<N>,
    /// `Ps0` with the addition that makes it symmetric: `Ps0z`.
    pub(super) balanced: Dual<N>,
    /// Whether it conducts: `flg_noqi` is zero.
    pub(super) conducts: bool,
    /// Charges per area of bulk and channel, with the sign turned: `Qbu`, `Qiu`.
    pub(super) bulk: Dual<N>,
    pub(super) mobile: Dual<N>,
    /// The part of `mobile` that makes noise: `Qiu_noi`.
    pub(super) noisy: Dual<N>,
    /// The part of the drain in `mobile`: `Qdrat`.
    pub(super) share: Dual<N>,
    /// `mobile` at the source, and the volts that it makes across the oxide:
    /// `Qn0`, `VgVt`.
    pub(super) at_source: Dual<N>,
    pub(super) overdrive: Dual<N>,
    /// `Idd`, before mobility and size.
    pub(super) drift: Dual<N>,
    /// How the charge falls along the channel: `Alpha`.
    pub(super) pinch: Dual<N>,
    /// Length without the part that is pinched off: `Lch`.
    pub(super) length: Dual<N>,
    /// Potential where that begins: `Psdl`.
    pub(super) edge: Dual<N>,
    pub(super) mobility: Mobility<N>,
    /// The current in amperes, without that of the impact ionisation.
    pub(super) current: Dual<N>,
}

/// The mobility in m²/(V s) at a low field and here, and the field in V/m.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mobility<const N: usize> {
    pub(super) low: Dual<N>,
    pub(super) actual: Dual<N>,
    pub(super) field: Dual<N>,
}

/// The parts that integrals along the channel have in common.
struct Integrals<const N: usize> {
    /// `F10`, how much it is above the root of the charge at the source, `F11`
    /// and `Fdd`.
    first: Dual<N>,
    gained: Dual<N>,
    second: Dual<N>,
    current: Dual<N>,
}

/// Charges and length before they are joined with those of weak inversion.
struct Strong<const N: usize> {
    bulk: Dual<N>,
    mobile: Dual<N>,
    share: Dual<N>,
    pinched: Dual<N>,
}

impl<const N: usize> Surface<N> {
    /// The potential at the drain: `Psl`.
    pub(super) fn drain(&self) -> Dual<N> {
        self.source + self.rise
    }
}

impl Law {
    /// The potentials for the shift of the threshold that the potential
    /// `surface` causes. `guess` has those of an earlier solution.
    fn surface<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: Dual<N>,
        guess: Option<[f64; 2]>,
    ) -> Surface<N> {
        let (heat, volts) = (&self.heat, &frame.volts);
        let shift = self.shift(card, frame, surface);
        let more = shift.total - shift.in_gate - self.p.vfbc;
        let gate = volts.gate + more;
        if gate.value < volts.bulk.value {
            let scale = (heat.beta * frame.body).recip();
            let source =
                accumulated(heat.beta, gate - volts.bulk, scale, frame.least()) + volts.bulk;
            let rise = Dual::constant(0.0);
            return Surface { shift, gate, source, rise, layers: None };
        }
        let balance = Balance {
            beta: heat.beta,
            gate,
            bulk: volts.bulk,
            end: Dual::constant(0.0),
            body: frame.body,
            minority: heat.minority,
        };
        let source = balance.solve(guess.map_or_else(|| balance.guess(), |guess| guess[0]));
        let end = self.saturated_drain(frame, frame.gate + more);
        let at_drain = Balance { end, ..balance };
        let drain = at_drain.solve(guess.map_or_else(|| at_drain.guess(), |guess| guess[1]));
        let layer = balance.layer(source);
        let rise = at_drain.rise(&layer, source, drain - source);
        let layers = [layer, at_drain.layer(source + rise)];
        Surface { shift, gate, source, rise, layers: Some(layers) }
    }

    /// The voltage up to which the drain still moves the potential: `Vdseff`.
    fn saturated_drain<const N: usize>(&self, frame: &Frame<N>, gate: Dual<N>) -> Dual<N> {
        let charge = CHARGE * self.size.doping * SILICON / frame.oxide.square();
        let inner = 1.0 + 2.0 / charge * (gate - self.heat.volts - frame.bulk);
        let root = (above_zero(inner, 0.05) + SMALL).sqrt();
        let edge = above_zero(gate + charge * (1.0 - root), 0.01) + ROUNDING;
        smoothly_below(frame.volts.drain, edge, self.size.smoothing)
    }

    /// Solves for the potentials. With `corecip=1` the shift of the threshold
    /// depends on that at the source, and that on the shift.
    fn solve<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Surface<N> {
        /// Number of steps, and the one in volts that is the last.
        const STEPS: usize = 30;
        const CLOSE: f64 = 1e-12;
        if !card.choices.reciprocal {
            return self.surface(card, frame, Dual::constant(0.0), None);
        }
        let frozen = self.frame(card, frame.volts.frozen());
        // Without a shift.
        let mut at = self.surface(card, &frozen, frozen.bulk, None).source.value;
        let mut guess = None;
        let mut slope = 1.0;
        for _ in 0..STEPS {
            let surface = Dual::variables([at])[0];
            let found = self.surface(card, &frozen, surface, guess);
            let rest = surface - self.balanced_source(card, &frozen, &found);
            guess = Some([found.source.value, found.drain().value]);
            slope = rest.slope[0];
            let step = (-rest.value / slope).clamp(-0.5, 0.5);
            at += step;
            if step.abs() <= CLOSE {
                break;
            }
        }
        // How the potential follows the voltages, by the rule for implicit functions.
        let found = self.surface(card, frame, Dual::constant(at), guess);
        let rest = at - self.balanced_source(card, frame, &found);
        let surface = Dual { value: at, slope: rest.slope.map(|by| -by / slope) };
        let guess = [found.source.value, found.drain().value];
        self.surface(card, frame, surface, Some(guess))
    }

    /// `Ps0z`.
    pub(super) fn balanced_source<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: &Surface<N>,
    ) -> Dual<N> {
        let half = (frame.volts.drain - surface.rise) / 2.0;
        let extra = balanced(half, card.plain.pzadd0);
        surface.source + if extra.value < ROUNDING { Dual::constant(ROUNDING) } else { extra }
    }

    /// The channel at `frame`, without resistances.
    pub(super) fn channel<const N: usize>(&self, card: &Card, frame: &Frame<N>) -> Channel<N> {
        let surface = self.solve(card, frame);
        let balanced = self.balanced_source(card, frame, &surface);
        match &surface.layers {
            None => self.gathered(frame, surface, balanced),
            Some(layers) => self.inverted(card, frame, surface, balanced, layers),
        }
    }

    /// Without a channel.
    fn gathered<const N: usize>(
        &self,
        frame: &Frame<N>,
        surface: Surface<N>,
        balanced: Dual<N>,
    ) -> Channel<N> {
        let none = Dual::constant(0.0);
        Channel {
            surface,
            balanced,
            conducts: false,
            bulk: frame.oxide * (surface.gate - surface.source),
            mobile: none,
            noisy: none,
            share: Dual::constant(0.5),
            at_source: none,
            overdrive: none,
            drift: none,
            pinch: none,
            length: Dual::constant(self.size.length),
            edge: self.pinch_off(frame, &surface),
            mobility: Mobility { low: none, actual: none, field: none },
            current: none,
        }
    }

    fn inverted<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: Surface<N>,
        balanced: Dual<N>,
        layers: &[Layer<N>; 2],
    ) -> Channel<N> {
        let heat = &self.heat;
        let [source, drain] = layers;
        let at_source = heat.charge * source.channel() + LEAST_CHARGE;
        let overdrive = at_source / frame.oxide;
        let integrals = self.integrals(frame, &surface, source, drain);
        let drift = surface.rise * integrals.current;
        let none = Dual::constant(0.0);
        // The first part of weak inversion has the charges of the source.
        let blend = weight(source.chi);
        let conducts = source.chi.value >= WEAK;
        let edge = self.pinch_off(frame, &surface);
        let delta = 2.0 * frame.body * integrals.gained;
        let pinch = 1.0 - saturated((surface.rise + delta) / overdrive, 1.0, 8);
        let strong = Strong {
            bulk: self.bulk_charge_along(frame, &surface, source, &integrals),
            pinched: self.pinched_length(frame, &surface, edge, at_source, drift),
            ..mobile_charge(overdrive * frame.oxide, pinch)
        };
        let join = |strong: Dual<N>, weak: Dual<N>| weak + blend * (strong - weak);
        let bulk = not_below_zero(join(strong.bulk, heat.charge * source.bulk));
        let mobile = not_below_zero(join(strong.mobile, at_source));
        let share = join(strong.share, Dual::constant(0.5));
        let length = self.size.length - join(strong.pinched, none);
        let length = if length.value < 1e-9 { Dual::constant(1e-9) } else { length };
        let mut channel = Channel {
            surface,
            balanced,
            conducts,
            bulk,
            mobile,
            noisy: mobile,
            share,
            at_source,
            overdrive,
            drift,
            pinch,
            length,
            edge,
            mobility: Mobility { low: none, actual: none, field: none },
            current: none,
        };
        channel.mobility = self.mobility(card, &channel);
        channel.current = self.current(card, frame, &channel);
        channel
    }

    /// `F10`, `F11` and `Fdd`: the integrals over the potential, by its rise.
    fn integrals<const N: usize>(
        &self,
        frame: &Frame<N>,
        surface: &Surface<N>,
        source: &Layer<N>,
        drain: &Layer<N>,
    ) -> Integrals<N> {
        let heat = &self.heat;
        let eta = heat.beta * surface.rise / source.square;
        let root = (eta + 1.0).sqrt();
        let cube = root * (eta + 1.0);
        let ending = eta * (3.0 + eta);
        let fifth = cube * (eta + 1.0);
        let zeroth = (root + 1.0).recip() / source.bulk;
        let first = 2.0 / 3.0 * source.bulk * (3.0 + ending) / (cube + 1.0);
        // The same without a loss of digits, which counts in weak inversion.
        let less = 2.0 + 2.0 / 3.0 * eta - (3.0 + ending) / (cube + 1.0);
        let gained = source.bulk * eta * less / (cube + 1.0);
        let third = 4.0 / (15.0 * heat.beta)
            * source.cube
            * (5.0 + eta * (10.0 + eta * (10.0 + eta * (5.0 + eta))))
            / (fifth + 1.0);
        let second = surface.source * first + 2.0 / 3.0 * heat.volts * drain.cube - third;
        let above = surface.gate + heat.volts - 0.5 * (2.0 * surface.source + surface.rise);
        let current = heat.beta * frame.oxide * above + heat.beta * heat.charge * (zeroth - first);
        Integrals { first, gained, second, current }
    }

    /// `Qbu` in strong inversion.
    fn bulk_charge_along<const N: usize>(
        &self,
        frame: &Frame<N>,
        surface: &Surface<N>,
        source: &Layer<N>,
        integrals: &Integrals<N>,
    ) -> Dual<N> {
        let (beta, charge) = (self.heat.beta, self.heat.charge);
        let by_gate = (surface.gate + self.heat.volts) * integrals.first - integrals.second;
        let own = 1.5 - (source.square + 1.0) - 0.5 * beta * surface.rise;
        beta * charge * (charge * own + frame.oxide * by_gate) / integrals.current
    }

    /// The potential where the channel is pinched off: `Psdl`.
    pub(super) fn pinch_off<const N: usize>(
        &self,
        frame: &Frame<N>,
        surface: &Surface<N>,
    ) -> Dual<N> {
        let most = surface.source + frame.volts.drain;
        let drain = surface.drain();
        let edge = if self.has_modulation() {
            self.p.clm1 * most + (1.0 - self.p.clm1) * drain
        } else {
            drain
        };
        if edge.value > most.value - ROUNDING { most - ROUNDING } else { edge }
    }

    fn has_modulation(&self) -> bool {
        !(self.p.clm2 < ROUNDING && self.p.clm3 < ROUNDING)
    }

    /// The length that is pinched off: `Lred`.
    fn pinched_length<const N: usize>(
        &self,
        frame: &Frame<N>,
        surface: &Surface<N>,
        edge: Dual<N>,
        at_source: Dual<N>,
        drift: Dual<N>,
    ) -> Dual<N> {
        /// Square of the field where the velocity saturates: `E0`.
        const FIELD: f64 = 1e9;
        if !self.has_modulation() {
            return Dual::constant(0.0);
        }
        let size = &self.size;
        let doping = CHARGE * size.doping;
        let drain = surface.drain();
        let width = size.depletion * (drain - frame.volts.bulk).sqrt();
        let layer = SILICON / (self.p.clm2 * doping + self.p.clm3 * at_source / width);
        let beyond = edge - drain;
        let field = drift / (self.heat.beta * at_source);
        let curvature = 2.0 * doping / SILICON * beyond;
        let slope = (2.0 * field + (curvature + FIELD) * layer) / size.length * layer;
        let square = 4.0 * (curvature + FIELD) * layer.square();
        let root = (slope.square() + square).sqrt();
        // The difference of root and slope, without a loss of digits.
        0.5 * square / (root + slope) * frame.symmetry * size.modulation
    }

    /// The mobility at the mean field across the channel.
    fn mobility<const N: usize>(&self, card: &Card, channel: &Channel<N>) -> Mobility<N> {
        let (plain, size) = (&card.plain, &self.size.mobility);
        let [of_bulk, of_channel] = size.shares.map(|share| share / 1e2);
        let across = of_bulk * channel.bulk + of_channel * channel.mobile;
        let field = across / self.by_drain(card, channel.surface.rise);
        let coulomb = size.coulomb[0] + size.coulomb[1] * channel.mobile / (CHARGE * 1e15);
        let resistance = coulomb.recip()
            + self.heat.phonon * power(field, plain.mueph0)
            + power(field, size.surface) / self.p.muesr1;
        let low = 1e-4 / resistance;
        let along = channel.drift / (self.heat.beta * (channel.at_source + SMALL) * channel.length);
        self.slowed(card, low, along)
    }

    /// The factor by which a drain voltage weakens the field across the channel.
    pub(super) fn by_drain<const N: usize>(&self, card: &Card, rise: Dual<N>) -> Dual<N> {
        let bend = card.plain.vzadd0;
        1.0 + ((rise.square() + bend).sqrt() - bend.sqrt()) * self.size.mobility.by_drain
    }

    /// The mobility `low` where the field `along` the channel lowers it.
    pub(super) fn slowed<const N: usize>(
        &self,
        card: &Card,
        low: Dual<N>,
        along: Dual<N>,
    ) -> Mobility<N> {
        let most = self.heat.velocity;
        let least = 0.2 * most / low;
        let field = (along.square() + least.square()).sqrt();
        Mobility { low, actual: low / slowing(low * field / most, card.plain.bb), field }
    }

    /// Factor from `Idd` to amperes, without the mobility: `betaWL`.
    pub(super) fn width_by_length<const N: usize>(&self, length: Dual<N>) -> Dual<N> {
        self.size.whole_width * self.heat.volts / length
    }

    fn current<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        channel: &Channel<N>,
    ) -> Dual<N> {
        let factor = self.width_by_length(channel.length) * channel.mobility.actual;
        let mut current = factor * channel.drift;
        let beside = self.beside(card, frame, &channel.surface);
        if beside.value > 0.0 {
            current = current + factor * channel.surface.rise * beside;
        }
        current = self.with_resistance(card, frame.volts.drain, current);
        if card.choices.isolation {
            current = current + self.isolation(card, frame, channel);
        }
        current
    }

    /// The conductance beside the channel: `ptl` and `gdl`.
    pub(super) fn beside<const N: usize>(
        &self,
        card: &Card,
        frame: &Frame<N>,
        surface: &Surface<N>,
    ) -> Dual<N> {
        let (plain, size) = (&card.plain, &self.size.parasitic);
        let scale = self.heat.beta * frame.oxide;
        let mut sum = Dual::constant(0.0);
        if plain.ptl != 0.0 {
            let half = 0.5 * (frame.volts.drain - surface.rise);
            let potential = surface.source + balanced(half, 0.01);
            let room = above_zero(1.1 - potential, 0.05) + SMALL;
            let by_drain = plain.pt2 + size.by_potential * (potential - frame.bulk);
            sum = scale * size.punch * room.powf(plain.ptp) * (1.0 + frame.drain * by_drain);
        }
        if plain.gdl != 0.0 {
            sum = sum + scale * size.drift * frame.drain;
        }
        sum
    }

    /// The current with the resistance of the drain by a formula: `corsrd=2`.
    pub(super) fn with_resistance<const N: usize>(
        &self,
        card: &Card,
        drain: Dual<N>,
        current: Dual<N>,
    ) -> Dual<N> {
        let resistance = self.size.series[0];
        if card.choices.resistances != Resistances::Formula || resistance == 0.0 {
            return current;
        }
        if drain.value < 1e-12 {
            // Both are zero there, and their quotient is the conductance.
            let [by_current, by_drain] = [&current, &drain]
                .map(|x| x.slope.iter().zip(&drain.slope).map(|(a, b)| a * b).sum::<f64>());
            return current / (1.0 + resistance * (by_current / by_drain).max(0.0));
        }
        current / (1.0 + resistance * current / drain)
    }

    /// The channel at `volts` from outside, where resistances may lie between.
    /// Returns the voltages inside with it.
    pub(super) fn conduct<const N: usize>(
        &self,
        card: &Card,
        volts: Volts<N>,
        series: [f64; 2],
    ) -> (Frame<N>, Channel<N>) {
        let evaluate = |volts: Volts<N>| {
            let frame = self.frame(card, volts);
            let channel = if card.choices.depletion {
                self.doped_channel(card, &frame)
            } else {
                self.channel(card, &frame)
            };
            (frame, channel)
        };
        let [drain, source] = series;
        if drain + source == 0.0 {
            return evaluate(volts);
        }
        let current = self.current_inside(card, volts, series);
        evaluate(inside(volts, series, current))
    }

    /// The current that flows through the resistances of drain and source.
    fn current_inside<const N: usize>(
        &self,
        card: &Card,
        volts: Volts<N>,
        series: [f64; 2],
    ) -> Dual<N> {
        const STEPS: usize = 60;
        let of = |current: Dual<1>| {
            let frame = self.frame(card, inside(volts.frozen(), series, current));
            self.channel(card, &frame).current
        };
        // The current falls with the voltage that it takes: there is one solution.
        let (mut least, mut most) = (0.0, volts.drain.value.max(0.0) / (series[0] + series[1]));
        let mut current = 0.0;
        let mut slope = 1.0;
        for _ in 0..STEPS {
            let variable = Dual::variables([current])[0];
            let rest = variable - of(variable);
            slope = rest.slope[0];
            if rest.value > 0.0 {
                most = current;
            } else {
                least = current;
            }
            let newton = current - rest.value / slope;
            let next =
                if newton >= least && newton <= most { newton } else { 0.5 * (least + most) };
            let step = (next - current).abs();
            current = next;
            if step <= 1e-13 * current.abs() + 1e-25 {
                break;
            }
        }
        let frame = self.frame(card, inside(volts, series, Dual::constant(current)));
        let rest = current - self.channel(card, &frame).current;
        Dual { value: current, slope: rest.slope.map(|by| -by / slope) }
    }
}

/// The voltages inside of the resistances of drain and source.
fn inside<const N: usize>(volts: Volts<N>, series: [f64; 2], current: Dual<N>) -> Volts<N> {
    let [drain, source] = series;
    let across = volts.drain - current * (drain + source);
    Volts {
        gate: volts.gate - current * source,
        drain: if across.value < 0.0 { Dual::constant(0.0) } else { across },
        bulk: volts.bulk - current * source,
        follows: volts.follows,
    }
}

/// `x / (1 + (x / edge)^power)^(1 / power)` for `x` and `edge` above zero.
pub(super) fn smoothly_below<const N: usize>(x: Dual<N>, edge: Dual<N>, power: f64) -> Dual<N> {
    if x.value <= 0.0 {
        return x;
    }
    let ratio = x.value / edge.value;
    let raised = ratio.powf(power);
    let share = (1.0 + raised).powf(-1.0 / power);
    let by_x = share / (1.0 + raised);
    Dual::of_two(x.value * share, (x, by_x), (edge, by_x * raised * ratio))
}

/// `(1 + x^power)^(1 / power)`.
pub(super) fn slowing<const N: usize>(x: Dual<N>, power: f64) -> Dual<N> {
    if power == 1.0 {
        1.0 + x
    } else if power == 2.0 {
        (1.0 + x.square()).sqrt()
    } else {
        (1.0 + x.powf(power)).powf(1.0 / power)
    }
}

/// How much strong inversion counts between the ends of weak inversion: `FD2`.
pub(super) fn weight<const N: usize>(chi: Dual<N>) -> Dual<N> {
    if chi.value >= STRONG {
        return Dual::constant(1.0);
    }
    if chi.value <= WEAK {
        return Dual::constant(0.0);
    }
    let x = (chi - WEAK) / (STRONG - WEAK);
    x.square() * x * (10.0 + x * (x * 6.0 - 15.0))
}

fn not_below_zero<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value < 0.0 { Dual::constant(0.0) } else { x }
}

/// The charge of the channel, and the part of the drain, for a charge that
/// falls from `at_source` to the share `pinch` of it.
fn mobile_charge<const N: usize>(at_source: Dual<N>, pinch: Dual<N>) -> Strong<N> {
    let square = 1.0 + pinch * (1.0 + pinch);
    let sum = 1.0 + pinch;
    let share = 0.6 - 0.4 * (0.5 + pinch) / (sum * square);
    let none = Dual::constant(0.0);
    Strong {
        bulk: none,
        mobile: 2.0 / 3.0 * at_source * square / sum,
        share: if share.value > 0.5 { Dual::constant(0.5) } else { share },
        pinched: none,
    }
}
