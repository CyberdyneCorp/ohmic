//! How the even and odd waves of two strips change with the frequency, by the
//! paper of Kirschning and Jansen that [`super::coupled`] names. The letters are
//! those of the paper; `f` is the frequency times the height in GHz mm.

use std::f64::consts::FRAC_2_PI;

use super::Static;
use super::dispersion::{Powers, approach, progress};

/// Two strips on a substrate at one frequency.
#[derive(Clone, Copy, Debug)]
struct Pair {
    u: f64,
    g: f64,
    f: f64,
    er: f64,
}

/// The even and the odd wave at `f` for the same two at `rest` and one strip
/// `alone`.
pub(super) fn waves([u, g, er]: [f64; 3], f: f64, rest: [Static; 2], alone: Static) -> [Static; 2] {
    let pair = Pair { u, g, f, er };
    let [even, odd] = pair.permittivities(rest.map(|wave| wave.effective));
    let powers = Powers::new(u, f, er);
    let [shape, slope] = progress(u, f, er);
    let single = approach(er, alone.effective, shape * ((0.1844 + slope) * f).powf(1.5763));
    let impedance = alone.impedance * powers.ratio(single, alone.effective, powers.rise);
    let even_powers = Powers { offset: pair.even_offset(), ..powers };
    let ratio = even_powers.ratio(single, alone.effective, pair.even_rise(powers.rise));
    let of_odd = rest[1].impedance * (odd / rest[1].effective).powf(pair.odd_power());
    [
        Static { impedance: rest[0].impedance * ratio, effective: even },
        Static { impedance: pair.odd_impedance(impedance, of_odd), effective: odd },
    ]
}

impl Pair {
    fn permittivities(&self, [even, odd]: [f64; 2]) -> [f64; 2] {
        let Self { u, g, f, er } = *self;
        let [shape, slope] = progress(u, f, er);
        let p5 = 0.334 * (-3.3 * (er / 15.0).powi(3)).exp() + 0.746;
        let p6 = p5 * (-(f / 18.0).powf(0.368)).exp();
        let near = (-1.347 * g.powf(0.595) - 0.17 * g.powf(2.5)).exp();
        let p7 = 1.0 + 4.069 * p6 * g.powf(0.479) * near;
        let p8 = 0.7168 * (1.0 + 1.076 / (1.0 + 0.0576 * (er - 1.0)));
        let bend = (2.481 * (er / 8.0).powf(0.946)).atan();
        let p9 = p8 - 0.7913 * (1.0 - (-(f / 20.0).powf(1.424)).exp()) * bend;
        let p10 = 0.242 * (er - 1.0).powf(0.55);
        let p11 = FRAC_2_PI * ((-0.3401 * f).exp() - 1.0) * (1.263 * (u / 3.0).powf(1.629)).atan();
        let p12 = p9 + (1.0 - p9) / (1.0 + 1.183 * u.powf(1.376));
        let p13 = 1.695 * p10 / (0.414 + 1.605 * p10);
        let p14 = 0.8928 + 0.1072 * (1.0 - (-0.42 * (f / 20.0).powf(3.215)).exp());
        let close = (-p13 * g.powf(1.092)).exp();
        let p15 = (1.0 - 0.8928 * (1.0 + p11) * close * p12 / p14).abs();
        let of_even = shape * ((slope + 0.1844 * p7) * f).powf(1.5763);
        let of_odd = shape * ((slope + 0.1844) * f * p15).powf(1.5763);
        [approach(er, even, of_even), approach(er, odd, of_odd)]
    }

    /// `Ce`, from the exponent of one strip.
    fn even_rise(&self, single: f64) -> f64 {
        let Self { u, g, f, er } = *self;
        let above = er - 1.0;
        let fifth = (f / 20.0).powf(4.91);
        let q11 = 0.893 * (1.0 - 0.3 / (1.0 + 0.7 * above));
        let q12 = 2.121 * fifth / (1.0 + q11 * fifth) * (-2.87 * g).exp() * g.powf(0.902);
        let q13 = 1.0 + 0.038 * (er / 8.0).powf(5.1);
        let fourth = (er / 15.0).powi(4);
        let q14 = 1.0 + 1.203 * fourth / (1.0 + fourth);
        let wide = u.powf(2.0 / q13) / (0.125 + u.powf(1.626 / q13));
        let q15 = 1.887 * (-1.5 * g.powf(0.84)).exp() * g.powf(q14)
            / (1.0 + 0.41 * (f / 15.0).powi(3) * wide);
        let q16 = q15 * (1.0 + 9.0 / (1.0 + 0.403 * above * above));
        let q17 = 0.394
            * (1.0 - (-1.47 * (u / 7.0).powf(0.672)).exp())
            * (1.0 - (-4.25 * (f / 20.0).powf(1.87)).exp());
        let q18 =
            0.61 * (1.0 - (-2.13 * (u / 8.0).powf(1.593)).exp()) / (1.0 + 6.544 * g.powf(4.17));
        let bounds = (1.0 + 0.18 * g.powf(4.9)) * (1.0 + 0.1 * u * u) * (1.0 + (f / 24.0).powi(3));
        let q19 = 0.21 * g.powi(4) / bounds;
        let q20 = q19 * (0.09 + 1.0 / (1.0 + 0.1 * above.powf(2.7)));
        single - q12 + q16 - q17 + q18 + q20
    }

    /// `de`.
    fn even_offset(&self) -> f64 {
        let Self { u, g, f, er } = *self;
        let wide = u.powf(2.5);
        let near = g.powf(0.133) * (-0.812 * g).exp();
        let q21 = (1.0 - 42.54 * near * wide / (1.0 + 0.033 * wide)).abs();
        Powers::offset(u, f, er, 0.0514 * er * q21)
    }

    /// `Q22`.
    fn odd_power(&self) -> f64 {
        let Self { f, er, .. } = *self;
        let q29 = 15.16 / (1.0 + 0.196 * (er - 1.0).powi(2));
        let twelfth = ((er - 1.0) / 13.0).powi(12);
        let q26 = 30.0 - 22.2 * twelfth / (1.0 + 3.0 * twelfth) - q29;
        0.925 * (f / q26).powf(1.536) / (1.0 + 0.3 * (f / 30.0).powf(1.536))
    }

    /// From the impedance of one strip and that of the odd wave alone.
    fn odd_impedance(&self, single: f64, odd: f64) -> f64 {
        let Self { u, g, f, er } = *self;
        let above = er - 1.0;
        let q28 = 0.149 * above.powi(3) / (94.5 + 0.038 * above.powi(3));
        let bend = above.powf(1.5);
        let q27 = 0.4 * g.powf(0.84) * (1.0 + 2.5 * bend / (5.0 + bend));
        let square = above * above;
        let q25 = 0.3 * f * f / (10.0 + f * f) * (1.0 + 2.333 * square / (5.0 + square));
        let wide = u.powf(0.894);
        let q24 = 2.506 * q28 * wide / (3.575 + wide) * ((1.0 + 1.3 * u) * f / 99.25).powf(4.29);
        let q23 =
            1.0 + 0.005 * f * q27 / ((1.0 + 0.812 * (f / 15.0).powf(1.9)) * (1.0 + 0.025 * u * u));
        single + (odd - single * q23) / (1.0 + q24 + (0.46 * g).powf(2.2) * q25)
    }
}
