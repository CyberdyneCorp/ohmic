//! Two equal strips side by side: their even and odd waves at rest.
//!
//! In the even wave both strips have the same voltage, in the odd one opposite
//! ones. `u` is the width of a strip and `g` the gap between them, both over the
//! height of the substrate.

use std::f64::consts::{E, PI, TAU};

use super::single::{effective, filling, impedance_in_air};
use super::{Static, Substrate, VACUUM_IMPEDANCE};

/// What Kirschning and Jansen use for the impedance of the vacuum.
const ROUND_IMPEDANCE: f64 = 377.0;

/// Whose formulas count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoupledLaw {
    /// Hammerstad and Jensen, in the same paper as for one strip.
    Hammerstad,
    /// M. Kirschning and R. H. Jansen, "Accurate wide-range design equations for the
    /// frequency-dependent characteristic of parallel coupled microstrip lines"
    /// (IEEE Trans. MTT 32, 1984; corrections in 33, 1985).
    Kirschning,
}

impl CoupledLaw {
    /// The even and the odd wave, with the widths that the thickness gives them.
    pub(super) fn waves(self, u: f64, g: f64, substrate: &Substrate) -> [Static; 2] {
        let widths = widths(u, g, substrate);
        let er = substrate.permittivity;
        let [even, odd] = match self {
            Self::Hammerstad => widths.map(|wide| hammerstad(wide, g, er)),
            Self::Kirschning => widths.map(|wide| kirschning(wide, g, er)),
        };
        [even[0], odd[1]]
    }
}

/// The widths of strips without a thickness that have the same even and odd
/// waves, by R. H. Jansen, "High-speed computation of single and coupled
/// microstrip parameters including dispersion, high-order modes, loss and finite
/// strip thickness" (IEEE Trans. MTT 26, 1978), with the wider strip of
/// E. O. Hammerstad and F. Bekkadal, "Microstrip handbook" (1975). It holds for a gap
/// and a width of more than twice the thickness; others count as thin.
fn widths(u: f64, g: f64, substrate: &Substrate) -> [f64; 2] {
    let thickness = substrate.thickness / substrate.height;
    if thickness <= 0.0 || g <= 2.0 * thickness || u <= 2.0 * thickness {
        return [u; 2];
    }
    let ratio = if u <= 1.0 / TAU { 4.0 * PI * u / thickness } else { 2.0 / thickness };
    let alone = thickness / PI * (1.0 + ratio.ln());
    let inside = 2.0 * thickness / (g * substrate.permittivity);
    let even = u + alone * (1.0 - 0.5 * (-0.69 * alone / inside).exp());
    [even, even + inside]
}

/// `ln(g^10 / (1 + (g / knee)^10))`, which stops to grow at the knee.
fn bounded_log(g: f64, knee: f64) -> f64 {
    10.0 * g.ln() - (1.0 + (g / knee).powi(10)).ln()
}

/// The width at which one strip has the even permittivity of two.
fn even_width(u: f64, g: f64) -> f64 {
    u * (20.0 + g * g) / (10.0 + g * g) + g * (-g).exp()
}

fn hammerstad(u: f64, g: f64, er: f64) -> [Static; 2] {
    let share = 0.5 * (-g).exp();
    let m = 0.2175 + (4.113 + (20.36 / g).powi(6)).powf(-0.251) + bounded_log(g, 13.8) / 323.0;
    let psi = 1.0 + g / 1.45 + g.powf(2.09) / 3.95;
    let even = 0.8645 * u.powf(0.172) / (psi * (share * u.powf(m) + (1.0 - share) * u.powf(-m)));
    let narrow = (-6.424 - 0.76 * g.ln() - (g / 0.23).powi(5)).exp();
    let n = (1.0 / 17.7 + narrow) * ((10.0 + 68.3 * g * g) / (1.0 + 32.5 * g.powf(3.093))).ln();
    let beta = 0.2306 + bounded_log(g, 3.73) / 301.8 + (1.0 + 0.646 * g.powf(1.175)).ln() / 5.3;
    let theta = 1.729 + 1.175 * (1.0 + 0.627 / (g + 0.327 * g.powf(2.17))).ln();
    let odd = even - theta / psi * (beta * u.powf(-n) * u.ln()).exp();

    let p = (-0.745 * g.powf(0.295)).exp() / g.powf(0.68).cosh();
    let q = (-1.366 - g).exp();
    let r = 1.0 + 0.15 * (1.0 - (1.0 - (er - 1.0).powi(2) / 8.2).exp() / (1.0 + g.powi(-6)));
    let far = (E + (g / 7.0).powf(2.8)).ln();
    let first = 1.0 - (-0.179 * g.powf(0.15) - 0.328 * g.powf(r) / far).exp();
    let odd_filling = first * (p * u.ln() + q * (PI * u.log10()).sin()).exp() * filling(u, er);
    let fillings = [filling(even_width(u, g), er), odd_filling];

    let alone = impedance_in_air(u);
    let of_mode = |coupling: f64, filling: f64| {
        let effective = effective(er, filling);
        let in_air = alone / (1.0 - alone * coupling / VACUUM_IMPEDANCE);
        Static { impedance: in_air / effective.sqrt(), effective }
    };
    [of_mode(even, fillings[0]), of_mode(odd, fillings[1])]
}

fn kirschning(u: f64, g: f64, er: f64) -> [Static; 2] {
    let alone = effective(er, filling(u, er));
    let even = effective(er, filling(even_width(u, g), er));
    let a = 0.7287 * (alone - f64::midpoint(er, 1.0)) * (1.0 - (-0.179 * u).exp());
    let b = 0.747 * er / (0.15 + er);
    let c = b - (b - 0.207) * (-0.414 * u).exp();
    let d = 0.593 + 0.694 * (-0.562 * u).exp();
    let near = f64::midpoint(er, 1.0) + a - alone;
    let odd = near * (-c * g.powf(d)).exp() + alone;

    let q1 = 0.8695 * u.powf(0.194);
    let q2 = 1.0 + 0.7519 * g + 0.189 * g.powf(2.31);
    let q3 = 0.1975 + (16.6 + (8.4 / g).powi(6)).powf(-0.387) + bounded_log(g, 3.4) / 241.0;
    let share = (-g).exp();
    let q4 = 2.0 * q1 / (q2 * (share * u.powf(q3) + (2.0 - share) * u.powf(-q3)));
    let q5 = 1.794 + 1.14 * (1.0 + 0.638 / (g + 0.517 * g.powf(2.43))).ln();
    let q6 = 0.2305 + bounded_log(g, 5.8) / 281.3 + (1.0 + 0.598 * g.powf(1.154)).ln() / 5.1;
    let q7 = (10.0 + 190.0 * g * g) / (1.0 + 82.3 * g.powi(3));
    let q8 = (-6.5 - 0.95 * g.ln() - (g / 0.15).powi(5)).exp();
    let q9 = q7.ln() * (q8 + 1.0 / 16.5);
    let q10 = q4 - q5 * (u.ln() * q6 * u.powf(-q9)).exp() / q2;

    let in_air = impedance_in_air(u);
    let of_mode = |coupling: f64, effective: f64| {
        let impedance = in_air / effective.sqrt() / (1.0 - in_air * coupling / ROUND_IMPEDANCE);
        Static { impedance, effective }
    };
    [of_mode(q4, even), of_mode(q10, odd)]
}
