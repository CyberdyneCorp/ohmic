//! The potential at the surface of the channel, from Poisson's equation.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::ROUNDING;
use super::maths::SMALL;

/// Where the polynomials for a small potential end, in thermal voltages.
pub(crate) const WEAK: f64 = 3.0;
pub(crate) const STRONG: f64 = 5.0;

/// The root of the charge of the bulk by the potential in thermal voltages, as a
/// polynomial: it meets `sqrt(x - 1)` at [`STRONG`].
const BULK: [f64; 6] = [
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
    -0.117_851_130_197_758,
    0.017_880_050_633_883_3,
    -0.001_637_301_627_791_91,
    6.369_649_188_663_52e-5,
];
/// The same for the root of the charge of the carriers.
const CARRIERS: [f64; 6] =
    [0.0, 0.0, 0.0, 0.296_931_548_557_71, -7.053_654_284_009_761e-2, 6.115_288_895_133_179e-3];

/// Largest number of steps, and the step that ends the iteration.
const STEPS: usize = 60;
const CLOSE: f64 = 5e-13;
/// Largest rest in volts.
const REST: f64 = 1e-8;

/// The charges below the surface in units of the constant of the doping.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layer<const N: usize> {
    /// Potential above the bulk in thermal voltages.
    pub(crate) chi: Dual<N>,
    /// The square of the part that the carriers have in `whole`.
    pub(crate) carriers: Dual<N>,
    /// Of bulk and carriers.
    pub(crate) whole: Dual<N>,
    /// The square of the charge of the bulk, itself, and its cube.
    pub(crate) square: Dual<N>,
    pub(crate) bulk: Dual<N>,
    pub(crate) cube: Dual<N>,
}

impl<const N: usize> Layer<N> {
    /// The charge of the carriers.
    pub(crate) fn channel(&self) -> Dual<N> {
        self.carriers / (self.whole + self.bulk)
    }
}

/// The balance of the charges in gate and silicon, at one end of the channel.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Balance<const N: usize> {
    pub(crate) beta: Dual<N>,
    /// Voltage of the gate less that of the flat bands and that lost in it.
    pub(crate) gate: Dual<N>,
    pub(crate) bulk: Dual<N>,
    /// Voltage of the carriers.
    pub(crate) end: Dual<N>,
    /// The charge constant by the oxide.
    pub(crate) body: Dual<N>,
    /// Minority carriers in the bulk by the doping, squared.
    pub(crate) minority: Dual<N>,
}

fn polynomial<const N: usize>(x: Dual<N>, terms: &[f64]) -> Dual<N> {
    let (mut value, mut slope) = (0.0, 0.0);
    for term in terms.iter().rev() {
        slope = slope * x.value + value;
        value = value * x.value + term;
    }
    x.chain(value, slope)
}

/// The values at `x` and at `x + step`, and their difference without a loss of
/// digits.
fn difference<const N: usize>(x: Dual<N>, step: Dual<N>, terms: &[f64]) -> [Dual<N>; 3] {
    let next = x + step;
    let (mut quotient, mut value) = (Dual::constant(0.0), Dual::constant(0.0));
    for term in terms.iter().rev() {
        quotient = quotient * next + value;
        value = value * x + *term;
    }
    let difference = quotient * step;
    [value, value + difference, difference]
}

/// `exp(x) - 1` without a loss of digits.
fn growth<const N: usize>(x: Dual<N>) -> Dual<N> {
    let value = x.value.exp_m1();
    x.chain(value, value + 1.0)
}

impl<const N: usize> Balance<N> {
    /// The carriers in the bulk.
    fn floor(&self) -> Dual<N> {
        self.minority * (self.beta * (self.bulk - self.end)).exp()
    }

    fn layer_above(&self, surface: Dual<N>, floor: Dual<N>) -> Layer<N> {
        let chi = self.beta * (surface - self.bulk);
        if chi.value < STRONG {
            let bulk = polynomial(chi, &BULK);
            let root = polynomial(chi, &CARRIERS);
            let carriers = floor * root.square();
            return Layer {
                chi,
                carriers,
                whole: (bulk.square() + carriers + SMALL).sqrt(),
                square: bulk.square() + ROUNDING,
                bulk: bulk + ROUNDING,
                cube: bulk.square() * bulk + ROUNDING,
            };
        }
        let carriers = self.minority * (self.beta * (surface - self.end)).exp() - floor;
        let square = chi - 1.0;
        let bulk = square.sqrt();
        Layer {
            chi,
            carriers,
            whole: (square + carriers).sqrt(),
            square,
            bulk,
            cube: square * bulk,
        }
    }

    /// The charges at the potential `surface`.
    pub(crate) fn layer(&self, surface: Dual<N>) -> Layer<N> {
        self.layer_above(surface, self.floor())
    }

    /// The same without derivatives.
    fn frozen(&self) -> Balance<1> {
        let of = |x: Dual<N>| Dual::constant(x.value);
        Balance {
            beta: of(self.beta),
            gate: of(self.gate),
            bulk: of(self.bulk),
            end: of(self.end),
            body: of(self.body),
            minority: of(self.minority),
        }
    }

    /// What the gate has more than the silicon, in volts.
    fn rest(&self, surface: Dual<N>, floor: Dual<N>) -> Dual<N> {
        self.gate - surface - self.body * self.layer_above(surface, floor).whole
    }

    /// The potential at the surface, from the guess `start`.
    pub(crate) fn solve(&self, start: f64) -> Dual<N> {
        let frozen = self.frozen();
        let floor = frozen.floor();
        let least = self.bulk.value + CLOSE / 2.0;
        let mut surface = start.max(least);
        let mut slope = -1.0;
        for _ in 0..STEPS {
            let rest = frozen.rest(Dual::variables([surface])[0], floor);
            slope = rest.slope[0];
            let largest = 0.05 * (1.0 + surface.abs().max(1.0));
            let step = (-rest.value / slope).clamp(-largest, largest);
            surface = (surface + step).max(least);
            if step.abs() <= CLOSE && rest.value.abs() <= REST {
                break;
            }
        }
        // The slopes follow from those of the balance.
        let rest = self.rest(Dual::constant(surface), self.floor());
        Dual { value: surface, slope: rest.slope.map(|by| -by / slope) }
    }

    /// How much larger the square of [`Layer::whole`] is where the potential is
    /// `rise` above `surface`, which `chi` is in thermal voltages and where the
    /// carriers have the voltage zero.
    fn increase(&self, chi: Dual<N>, surface: Dual<N>, rise: Dual<N>) -> Dual<N> {
        let step = self.beta * rise;
        let carriers = |at: Dual<N>, above: Dual<N>| {
            let end = self.beta * self.end;
            self.minority * (self.beta * at).exp() * growth(self.beta * above - end)
        };
        let less = carriers(self.bulk, Dual::constant(0.0));
        if chi.value >= STRONG {
            return step + carriers(surface, rise) - less;
        }
        let [first, second, more] = difference(chi, step, &BULK);
        let bulk = more * (first + second);
        let [first, second, more] = difference(chi, step, &CARRIERS);
        bulk + self.floor() * more * (first + second) + less * first.square()
    }

    /// The rise of the potential from `surface`, where the charges are those of
    /// `source`, to this end. `start` is the difference of both potentials, whose
    /// rounding errors are larger than the rise in weak inversion.
    pub(crate) fn rise(&self, source: &Layer<N>, surface: Dual<N>, start: Dual<N>) -> Dual<N> {
        const STEPS: usize = 4;
        let is_strong = |chi: f64| chi >= STRONG;
        let chi = source.chi.value;
        if is_strong(chi) != is_strong(chi + self.beta.value * start.value) {
            return if start.value < 0.0 { Dual::constant(0.0) } else { start };
        }
        let frozen = self.frozen();
        let [chi, at, whole] =
            [source.chi, surface, source.whole].map(|x| Dual::<1>::constant(x.value));
        let mut rise = start.value.max(0.0);
        let mut slope = 1.0;
        for _ in 0..STEPS {
            let variable = Dual::variables([rise])[0];
            let more = frozen.increase(chi, at, variable);
            let rest = variable + frozen.body * more / (whole + (whole.square() + more).sqrt());
            slope = rest.slope[0];
            let step = rest.value / slope;
            rise = (rise - step).max(0.0);
            if step.abs() <= 1e-14 * rise {
                break;
            }
        }
        let more = self.increase(source.chi, surface, Dual::constant(rise));
        let whole = source.whole;
        let rest = rise + self.body * more / (whole + (whole.square() + more).sqrt());
        Dual { value: rise, slope: rest.slope.map(|by| -by / slope) }
    }

    /// A guess that is above the solution, for a gate above the flat bands.
    pub(crate) fn guess(&self) -> f64 {
        let above = self.gate.value - self.bulk.value;
        let (beta, body, gate) = (self.beta.value, self.body.value, self.gate.value);
        let scale = body * body * beta;
        let inner = 1.0 + 4.0 * (beta * above - 1.0) / (scale * beta);
        let depleted = gate + scale * 0.5 * (1.0 - inner.max(ROUNDING).sqrt());
        if beta * (depleted - self.bulk.value) < WEAK {
            return self.bulk.value + above / (1.0 + BULK[1] * body * beta);
        }
        let strong = (gate / body).powi(2) / self.minority.value;
        if gate <= 0.0 || strong <= 1.0 {
            return depleted;
        }
        let inverted = strong.ln() / (beta + 2.0 / gate) + self.end.value;
        depleted.min(inverted.max(self.bulk.value))
    }
}

/// The potential where the gate gathers carriers of the kind of the bulk, as
/// the solution of an equation of third degree. `scale` is the inverse of
/// [`Balance::body`] in thermal voltages, and `least` its lowest value.
pub(crate) fn accumulated<const N: usize>(
    beta: Dual<N>,
    above: Dual<N>,
    scale: Dual<N>,
    least: Dual<N>,
) -> Dual<N> {
    const ROOT: f64 = std::f64::consts::SQRT_2;
    let inner = 2.0 + 3.0 * ROOT * scale;
    let shifted = 9.0 * scale * (beta * above - 2.0);
    let first = 7.0 * ROOT - shifted;
    let discriminant = (8.0 * inner.square() * inner + first.square()).sqrt();
    // The two parts nearly cancel far below the flat bands.
    let sum = if first.value > 0.0 {
        8.0 * inner.square() * inner / (discriminant + first)
    } else {
        discriminant - first
    };
    let edge = sum.powf(1.0 / 3.0);
    let chi = (ROOT * edge.square() + 2.0 * edge - 4.0 * ROOT - 12.0 * scale) / edge;
    let potential = chi / beta;
    potential / (1.0 + (potential / least).square()).sqrt()
}
