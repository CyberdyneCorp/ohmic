//! A layer that is doped like source and drain, between the gate and a junction
//! with the substrate.
//!
//! Derived from `hsm2eval_dep.h` of HiSIM2 2.8.0 of Hiroshima University and
//! STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::{CHARGE, ROUNDING, SILICON};
use super::maths::{SMALL, above_by, below_by};

/// Steps of the iterations, and the one in volts that is the last.
const STEPS: usize = 150;
const CLOSE: f64 = 5e-13;
/// Largest step in volts.
const LARGEST: f64 = 0.5;

/// Constants of the doped layer and the substrate below it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Doping<const N: usize> {
    beta: Dual<N>,
    /// Thickness of the layer.
    thickness: f64,
    /// Doping of the layer by that of the substrate.
    ratio: f64,
    /// Charge per volume of layer and substrate.
    layer: f64,
    substrate: f64,
    built_in: Dual<N>,
    /// `cnst0` and `cnst1`.
    constant: Dual<N>,
    minority: Dual<N>,
    /// Twice the Fermi potential of the layer.
    potential: Dual<N>,
}

/// The potentials at one end: at the surface, and where the layer is neutral.
#[derive(Clone, Copy)]
pub(crate) struct Potentials<const N: usize> {
    pub(crate) surface: Dual<N>,
    pub(crate) body: Dual<N>,
}

/// What does not change while the potentials of one end are found.
#[derive(Clone, Copy)]
pub(crate) struct End<const N: usize> {
    /// Voltage of this end, of the gate as `Vgp`, and of the bulk.
    pub(crate) volts: Dual<N>,
    pub(crate) gate: Dual<N>,
    pub(crate) bulk: Dual<N>,
    pub(crate) oxide: Dual<N>,
}

impl<const N: usize> End<N> {
    /// The same without derivatives.
    fn still<const M: usize>(&self) -> End<M> {
        End {
            volts: frozen(self.volts),
            gate: frozen(self.gate),
            bulk: frozen(self.bulk),
            oxide: frozen(self.oxide),
        }
    }
}

/// Charges per area at one end.
pub(crate) struct Charges<const N: usize> {
    /// Of the electrons at the surface and of the whole surface: `Q_n`, `Q_s`.
    pub(crate) electrons: Dual<N>,
    pub(crate) surface: Dual<N>,
    /// `Q_sub`, `Q_s_dep`, `Q_b_dep` and `Q_sub_dep`.
    pub(crate) holes: Dual<N>,
    pub(crate) depleted: Dual<N>,
    pub(crate) at_junction: Dual<N>,
    pub(crate) in_substrate: Dual<N>,
    /// Electrons for the current: `Q_n_cur`.
    pub(crate) current: Dual<N>,
}

/// How the gate depletes the layer at one end.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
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

/// What [`Doping::new`] needs of the temperature.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Warm<const N: usize> {
    pub(crate) beta: Dual<N>,
    pub(crate) built_in: Dual<N>,
    /// `cnst0` and `cnst1`.
    pub(crate) constant: Dual<N>,
    pub(crate) minority: Dual<N>,
    /// Twice the Fermi potential of the layer.
    pub(crate) potential: Dual<N>,
}

impl<const N: usize> Doping<N> {
    /// Of a layer of `thickness` with the density `layer` on `substrate`.
    pub(crate) fn new(thickness: f64, layer: f64, substrate: f64, warm: Warm<N>) -> Self {
        let Warm { beta, built_in, constant, minority, potential } = warm;
        Self {
            beta,
            thickness,
            ratio: layer / substrate,
            layer: CHARGE * layer,
            substrate: CHARGE * substrate,
            built_in,
            constant,
            minority,
            potential,
        }
    }

    /// The same without derivatives.
    fn still<const M: usize>(&self) -> Doping<M> {
        Doping {
            beta: frozen(self.beta),
            thickness: self.thickness,
            ratio: self.ratio,
            layer: self.layer,
            substrate: self.substrate,
            built_in: frozen(self.built_in),
            constant: frozen(self.constant),
            minority: frozen(self.minority),
            potential: frozen(self.potential),
        }
    }

    /// The potential at the junction for that in the neutral layer: `phi_j`.
    fn junction(&self, body: Dual<N>, bulk: Dual<N>) -> Dual<N> {
        (self.ratio * body + bulk - self.built_in) / (1.0 + self.ratio)
    }

    /// Width in the layer that a voltage depletes.
    fn width(&self, volts: Dual<N>) -> Dual<N> {
        (2.0 * SILICON / self.layer * volts + SMALL).sqrt()
    }

    /// That of the junction, less than the thickness of the layer.
    fn junction_width(&self, volts: Dual<N>, bend: f64) -> Dual<N> {
        below_by(self.width(volts), Dual::constant(self.thickness), bend, 4)
    }

    /// The charge in the substrate.
    fn substrate_charge(&self, junction: Dual<N>, bulk: Dual<N>) -> Dual<N> {
        let volts = junction - bulk + self.built_in;
        -(2.0 * SILICON * self.substrate * volts + SMALL).sqrt()
    }

    /// `phib_ref`.
    fn reference(&self, junction: Dual<N>, surface: Dual<N>) -> Dual<N> {
        let whole = self.layer * self.thickness * self.thickness / SILICON;
        0.5 * (junction - surface).square() / whole + 0.5 * (junction + surface) + whole / 8.0
    }

    /// The charge at the surface: `Q_s`.
    fn surface_charge(&self, at: &Potentials<N>, bulk: Dual<N>) -> Dual<N> {
        let across = self.beta * (at.surface - at.body);
        let electrons = beyond_linear(across) + 1e-15;
        if across.value >= 0.0 {
            return -(self.constant * electrons.sqrt());
        }
        self.constant * (electrons + self.holes(at, bulk)).sqrt()
    }

    fn holes(&self, at: &Potentials<N>, bulk: Dual<N>) -> Dual<N> {
        let of = |x: Dual<N>| (self.beta * (bulk - x)).exp();
        self.minority * (of(at.surface) - of(at.body))
    }

    /// The two equations for the potentials.
    fn balance(&self, end: &End<N>, at: &Potentials<N>) -> [Dual<N>; 2] {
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

    /// Solves for the potentials at one end.
    pub(crate) fn solve(&self, end: &End<N>) -> (Potentials<N>, Mode) {
        let ([mut surface, mut body], mode) = self.still::<1>().guess(&end.still());
        let (doping, still) = (self.still::<2>(), end.still::<2>());
        let mut slopes = [Dual::constant(0.0); 2];
        for _ in 0..STEPS {
            let [s, b] = Dual::variables([surface, body]);
            slopes = doping.balance(&still, &Potentials { surface: s, body: b });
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
    pub(crate) fn charges(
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
    /// `Qn_res0` and `Qn_bac0`, with the sign turned. The bends are those of the
    /// voltage at the surface, and the least width of the open part with its bend.
    pub(crate) fn resistive(
        &self,
        end: &End<N>,
        at: &Potentials<N>,
        mode: Mode,
        [bend, least, edge]: [f64; 3],
    ) -> [Dual<N>; 2] {
        let zero = Dual::constant(0.0);
        let junction = self.junction(at.body, end.bulk);
        let below = self.junction_width(above_by(at.body - junction, zero, 0.1, 4), 1e-8);
        let above = self.width(above_by(at.body - at.surface, zero, bend, 4));
        let open = above_by(self.thickness - below - above, Dual::constant(least), edge, 4);
        let potential =
            if mode == Mode::Full { at.surface } else { self.reference(junction, at.surface) };
        let potential = below_by(potential, end.volts, 0.8, 4);
        let density = (self.beta * (potential - end.volts)).exp();
        [self.layer * open, self.layer * density * below]
    }
}

impl Doping<1> {
    /// Whether the junction alone depletes the whole layer.
    fn is_full(&self, end: &End<1>) -> bool {
        let volts = end.volts.value - end.bulk.value + self.built_in.value;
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
            let junction =
                self.substrate / (2.0 * SILICON) * depth * depth + bulk - self.built_in.value;
            let body = junction + per_square * self.thickness * self.thickness;
            (first, body, body, body)
        } else {
            let body = self.neutral(end);
            (volts, volts, body, volts)
        };
        let mode = if is_full && gate > second.min(first) { Mode::Full } else { Mode::Partial };
        let factor = (end.oxide.value / self.constant.value).powi(2);
        if gate > first {
            let surface = (factor * (gate - volts).powi(2)).ln()
                / (self.beta.value + 2.0 / (gate - volts))
                + volts;
            return ([surface.max(volts + 1e-7), volts], mode);
        }
        if gate > second {
            return ([body, body], mode);
        }
        let depth = 2.0 * SILICON * self.layer * (most + self.potential.value - bulk);
        let threshold = bulk - self.potential.value - depth.max(0.0).sqrt() / end.oxide.value;
        let guess = if gate > threshold {
            self.depleted(end, factor, body, most)
        } else {
            self.inverted(end, factor, body)
        };
        (guess, mode)
    }

    /// The neutral potential where only a part of the layer is depleted.
    fn neutral(&self, end: &End<1>) -> f64 {
        let volts = end.volts.value - end.bulk.value + self.built_in.value;
        // The parts of the voltage in layer and substrate.
        let junction =
            end.bulk.value - self.built_in.value + volts * self.ratio / (1.0 + self.ratio);
        junction + volts / (1.0 + self.ratio)
    }

    /// A guess for a depleted surface.
    fn depleted(&self, end: &End<1>, factor: f64, body: f64, most: f64) -> [f64; 2] {
        let gate = end.gate.value;
        let linear = self.beta.value - 2.0 * factor * gate;
        let surface = |body: f64| {
            let constant = factor * gate * gate - self.beta.value * body;
            let root = (linear * linear - 4.0 * factor * constant).max(0.0).sqrt();
            ((root - linear) / (2.0 * factor)).min(most - 1e-7)
        };
        self.fit(end, body, surface)
    }

    /// A guess for an inverted surface.
    fn inverted(&self, end: &End<1>, factor: f64, body: f64) -> [f64; 2] {
        let gate = end.gate.value;
        let carriers = factor / self.minority.value;
        let surface = ((carriers * gate * gate).ln() - self.beta.value * end.bulk.value)
            / (2.0 / gate - self.beta.value);
        self.fit(end, body, |_| surface)
    }

    /// Lowers the neutral potential until both depleted parts fit into the layer.
    fn fit(&self, end: &End<1>, mut body: f64, surface: impl Fn(f64) -> f64) -> [f64; 2] {
        let least = end.bulk.value - self.built_in.value + ROUNDING;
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
}

impl<const N: usize> Doping<N> {
    /// `Idd`, the current by drift and diffusion of the electrons at the surface.
    /// `least` is a voltage that keeps their charge off zero.
    pub(crate) fn drift(
        &self,
        source: &Charges<N>,
        drain: &Charges<N>,
        rise: Dual<N>,
        least: f64,
    ) -> Dual<N> {
        let charge = {
            let x = self.beta * least;
            self.constant * (x.exp() - 1.0 - x).sqrt()
        };
        let sum = above_by(-(source.surface + drain.surface), Dual::constant(0.0), charge.value, 4);
        0.5 * self.beta * sum * rise + drain.current - source.current
    }
}

/// Keeps the neutral potential below that of the surface where the junction
/// depletes the layer. `bend` is in volts.
pub(crate) fn settle<const N: usize>(at: &mut Potentials<N>, mode: Mode, bend: f64) {
    if mode == Mode::Full {
        at.body = below_by(at.body, at.surface, bend, 4);
    }
}

/// `x`, but less than `limit`, from which it differs only within the part 0.8 of
/// it. Both are above zero.
pub(crate) fn below_part<const N: usize>(x: Dual<N>, limit: Dual<N>) -> Dual<N> {
    limit * below_by(x / limit, Dual::constant(1.0), 0.8, 4)
}
