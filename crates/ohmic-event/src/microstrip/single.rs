//! One strip at rest: its impedance and effective permittivity.
//!
//! All take the width over the height as `u`. The impedance of a strip in air is
//! in ohms, and a strip with a thickness counts as a wider one without.

use std::f64::consts::{E, FRAC_2_PI, FRAC_PI_2, PI, TAU};

use super::{Static, Substrate, VACUUM_IMPEDANCE};

/// The impedance in air, by E. Hammerstad and O. Jensen, "Accurate models for
/// microstrip computer-aided design" (IEEE MTT-S Digest, 1980).
pub(super) fn impedance_in_air(u: f64) -> f64 {
    let bulge = 6.0 + (TAU - 6.0) * (-(30.666 / u).powf(0.7528)).exp();
    VACUUM_IMPEDANCE / TAU * (bulge / u + (1.0 + 4.0 / (u * u)).sqrt()).ln()
}

/// How the share of the field in the substrate falls for narrow strips, from the
/// same paper.
pub(super) fn filling(u: f64, permittivity: f64) -> f64 {
    let fourth = u.powi(4);
    let a = 1.0
        + ((fourth + (u / 52.0).powi(2)) / (fourth + 0.432)).ln() / 49.0
        + (1.0 + (u / 18.1).powi(3)).ln() / 18.7;
    let b = 0.564 * ((permittivity - 0.9) / (permittivity + 3.0)).powf(0.053);
    (1.0 + 10.0 / u).powf(-a * b)
}

/// The effective permittivity for a [`filling`].
pub(super) fn effective(permittivity: f64, filling: f64) -> f64 {
    f64::midpoint(permittivity, 1.0) + (permittivity - 1.0) / 2.0 * filling
}

/// The formulas of Hammerstad and Jensen, with their correction for the thickness.
pub(super) fn hammerstad(u: f64, substrate: &Substrate) -> Static {
    let Substrate { permittivity, .. } = *substrate;
    let thickness = substrate.thickness / substrate.height;
    let wider = if thickness > 0.0 {
        let slope = (6.517 * u).sqrt().tanh().powi(2);
        thickness / PI * (1.0 + 4.0 * E / thickness * slope).ln()
    } else {
        0.0
    };
    let mixed = u + wider / 2.0 * (1.0 + 1.0 / (permittivity - 1.0).sqrt().cosh());
    let in_air = impedance_in_air(mixed);
    let effective = effective(permittivity, filling(mixed, permittivity));
    Static {
        impedance: in_air / effective.sqrt(),
        effective: effective * (impedance_in_air(u + wider) / in_air).powi(2),
    }
}

/// The formulas of H. A. Wheeler, "Transmission-line properties of a strip on a
/// dielectric sheet on a plane" (IEEE Trans. MTT 25, 1977), and for the
/// permittivity those of 1965.
pub(super) fn wheeler(u: f64, substrate: &Substrate) -> Static {
    let er = substrate.permittivity;
    let thickness = substrate.thickness / substrate.height;
    let wider = if thickness > 0.0 {
        let corner = 1.0 / (PI * (u / thickness + 1.10));
        thickness / PI * (4.0 * E / thickness.hypot(corner)).ln()
    } else {
        0.0
    };
    let wide = u + wider * (1.0 + 1.0 / er) / 2.0;
    let mix = (er - 1.0) / (er + 1.0) / 2.0 * (FRAC_PI_2.ln() + (4.0 / PI).ln() / er);
    let impedance = if u < 3.3 {
        let log = (4.0 / wide + ((4.0 / wide).powi(2) + 2.0).sqrt()).ln();
        (log - mix) * VACUUM_IMPEDANCE / PI / (2.0 * (er + 1.0)).sqrt()
    } else {
        let edge = 1.0 + FRAC_PI_2.ln() + (wide / 2.0 + 0.94).ln();
        let depth = (1.0 + (PI * PI / 16.0).ln()) * (er - 1.0) / (er * er) / TAU;
        let sum = FRAC_2_PI * 2_f64.ln() + wide / 2.0 + (er + 1.0) / (TAU * er) * edge + depth;
        VACUUM_IMPEDANCE / 2.0 / sum / er.sqrt()
    };
    let effective = if u < 1.3 {
        let log = (8.0 / wide).ln() + wide * wide / 32.0;
        f64::midpoint(er, 1.0) * (log / (log - mix)).powi(2)
    } else {
        let edge = (PI * E / 2.0 * (wide / 2.0 + 0.94)).ln() - (E * PI * PI / 16.0).ln() / er;
        let part = (er - 1.0) / (TAU * er) * edge;
        let whole = wide / 2.0 + (PI * E * wide + 16.0547).ln() / PI;
        er * ((whole - part) / whole).powi(2)
    };
    Static { impedance, effective }
}

/// The formulas of M. V. Schneider, "Microstrip lines for microwave integrated
/// circuits" (Bell System Technical Journal 48, 1969).
pub(super) fn schneider(u: f64, substrate: &Substrate) -> Static {
    let er = substrate.permittivity;
    let thickness = substrate.thickness / substrate.height;
    let wide = u + if thickness > 0.0 && thickness < u / 2.0 {
        let ratio = if u < 1.0 / TAU { TAU * u / thickness } else { 1.0 / thickness };
        let wider = thickness / PI * (1.0 + (2.0 * ratio).ln());
        if thickness < 0.75 * wider { wider } else { 0.0 }
    } else {
        0.0
    };
    let effective = effective(er, 1.0 / (1.0 + 10.0 / wide).sqrt());
    let shape = if wide < 1.0 {
        (8.0 / wide + wide / 4.0).ln() / TAU
    } else {
        1.0 / (wide + 2.42 - 0.44 / wide + (1.0 - 1.0 / wide).powi(6))
    };
    Static { impedance: VACUUM_IMPEDANCE * shape / effective.sqrt(), effective }
}
