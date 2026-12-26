//! Parameters of a card that depend on the size of the channel.
//!
//! Names, units and defaults are those of `b3.c` and `b3set.c` of BSIM3 3.3.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::Reader;

use crate::common::{InverseSize, Scaled, names_of};

/// What some defaults depend on.
pub(super) struct Defaults {
    /// 1 for `nmos`, -1 for `pmos`.
    pub(super) polarity: f64,
    /// `mobmod`.
    pub(super) mobility_law: i32,
    /// `drout`, which is also the default of `dsub`.
    pub(super) drout: f64,
    /// Fringe capacitance of a gate with this oxide, in farads per metre.
    pub(super) fringe: f64,
}

/// Makes `Scales`, which holds every parameter with its dependences, and
/// `Sized`, which holds their values for one size.
macro_rules! scaled_parameters {
    ($given:ident => $( $(#[$doc:meta])* $field:ident, $name:literal, $default:expr; )*) => {
        /// The parameters as the card gives them.
        #[derive(Clone, Debug)]
        pub(super) struct Scales { $( pub(super) $field: Scaled, )* }

        /// The parameters of a channel of one size.
        #[derive(Clone, Copy, Debug)]
        pub(super) struct Sized { $( $(#[$doc])* pub(super) $field: f64, )* }

        impl Scales {
            /// Reads all of them.
            pub(super) fn read(reader: &mut Reader<'_>, $given: &Defaults) -> SimResult<Self> {
                Ok(Self { $( $field: Scaled::read(reader, names_of!($name), $default)?, )* })
            }

            /// Their values for one size.
            pub(super) fn at(&self, size: InverseSize) -> Sized {
                Sized { $( $field: self.$field.at(size), )* }
            }
        }
    };
}

scaled_parameters! { given =>
    // Threshold voltage.
    /// Threshold of a long channel without body bias, in volts, with its real sign.
    vth0, "vth0", if given.polarity > 0.0 { 0.7 } else { -0.7 };
    /// Another name of `vth0`: what it adds to that.
    vtho, "vtho", 0.0;
    /// Flat-band voltage in volts.
    vfb, "vfb", -1.0;
    /// First body-effect coefficient in V^0.5.
    k1, "k1", 0.53;
    /// Second body-effect coefficient.
    k2, "k2", -0.0186;
    /// Narrow-width coefficient, and its body effect in 1/V.
    k3, "k3", 80.0;
    k3b, "k3b", 0.0;
    /// Narrow-width parameter in metres.
    w0, "w0", 2.5e-6;
    /// Lateral non-uniform doping in metres.
    nlx, "nlx", 1.74e-7;
    /// Short-channel effect: coefficients, and body effect in 1/V.
    dvt0, "dvt0", 2.2;
    dvt1, "dvt1", 0.53;
    dvt2, "dvt2", -0.032;
    /// The same for narrow and short channels; `dvt1w` in 1/m.
    dvt0w, "dvt0w", 0.0;
    dvt1w, "dvt1w", 5.3e6;
    dvt2w, "dvt2w", -0.032;
    /// Drain-induced barrier lowering, its body effect in 1/V and its exponent.
    eta0, "eta0", 0.08;
    etab, "etab", -0.07;
    dsub, "dsub", given.drout;
    /// Doping of the channel and the substrate in 1/cm^3.
    nch, "nch", 1.7e17;
    nsub, "nsub", 6e16;
    /// Doping of the gate in 1/cm^3, or 0 for a metal gate.
    ngate, "ngate", 0.0;
    /// Body-effect coefficients near the surface and in the bulk, in V^0.5.
    gamma1, "gamma1", 0.0;
    gamma2, "gamma2", 0.0;
    /// Body voltage at which the depletion layer is `xt` deep, in volts.
    vbx, "vbx", 0.0;
    /// Largest body voltage in volts.
    vbm, "vbm", -3.0;
    /// Depth of the doping in metres.
    xt, "xt", 1.55e-7;
    /// Depth of the junctions in metres.
    xj, "xj", 0.15e-6;

    // Subthreshold.
    /// Offset voltage in volts.
    voff, "voff", -0.08;
    nfactor, "nfactor", 1.0;
    /// Coupling of drain and source to the channel in F/m^2, and per volt of
    /// body and drain voltage.
    cdsc, "cdsc", 2.4e-4;
    cdscb, "cdscb", 0.0;
    cdscd, "cdscd", 0.0;
    /// Capacitance of interface traps in F/m^2.
    cit, "cit", 0.0;

    // Mobility and saturation.
    /// Low-field mobility in m^2/Vs, or in cm^2/Vs when above 1.
    u0, "u0", if given.polarity > 0.0 { 0.067 } else { 0.025 };
    /// Degradation by the gate voltage in m/V and (m/V)^2, and by the body
    /// voltage in m/V^2 or, for `mobmod=3`, in 1/V.
    ua, "ua", 2.25e-9;
    ub, "ub", 5.87e-19;
    uc, "uc", if given.mobility_law == 3 { -0.0465 } else { -0.0465e-9 };
    /// Saturation velocity in m/s.
    vsat, "vsat", 8e4;
    /// Bulk charge: its size, and dependence on gate (1/V) and body (1/V).
    a0, "a0", 1.0;
    ags, "ags", 0.0;
    keta, "keta", -0.047;
    /// Bulk charge of narrow channels in metres.
    b0, "b0", 0.0;
    b1, "b1", 0.0;
    /// Non-saturation: per volt of gate voltage, and constant.
    a1, "a1", 0.0;
    a2, "a2", 1.0;
    /// Change of the width with gate (m/V) and body (m/V^0.5) voltage.
    dwg, "dwg", 0.0;
    dwb, "dwb", 0.0;
    /// Smoothness of the edge of saturation in volts.
    delta, "delta", 0.01;
    /// Resistance of the lightly doped ends in ohm um^wr, and its dependence
    /// on gate (1/V) and body (V^-0.5).
    rdsw, "rdsw", 0.0;
    wr, "wr", 1.0;
    prwg, "prwg", 0.0;
    prwb, "prwb", 0.0;

    // Output resistance and substrate current.
    pclm, "pclm", 1.3;
    pdibl1, "pdiblc1", 0.39;
    pdibl2, "pdiblc2", 0.0086;
    /// In 1/V.
    pdiblb, "pdiblcb", 0.0;
    drout, "drout", 0.56;
    /// Substrate current that raises the output conductance: V/m and m/V.
    pscbe1, "pscbe1", 4.24e8;
    pscbe2, "pscbe2", 1e-5;
    pvag, "pvag", 0.0;
    /// Impact ionisation: m/V, 1/V and V.
    alpha0, "alpha0", 0.0;
    alpha1, "alpha1", 0.0;
    beta0, "beta0", 30.0;

    // Temperature, by the ratio to `tnom`.
    /// Threshold in volts, V m, and by body voltage.
    kt1, "kt1", -0.11;
    kt1l, "kt1l", 0.0;
    kt2, "kt2", 0.022;
    /// Exponent of the mobility.
    ute, "ute", -1.5;
    ua1, "ua1", 4.31e-9;
    ub1, "ub1", -7.61e-18;
    uc1, "uc1", if given.mobility_law == 3 { -0.056 } else { -0.056e-9 };
    /// Saturation velocity in m/s.
    at, "at", 3.3e4;
    /// Resistance in ohm um.
    prt, "prt", 0.0;

    // Charge.
    /// Elmore constant of the channel for `nqsmod`.
    elm, "elm", 5.0;
    /// Overlap over the lightly doped ends in F/m, and its voltage in volts.
    cgsl, "cgsl", 0.0;
    cgdl, "cgdl", 0.0;
    ckappa, "ckappa", 0.6;
    /// Fringe capacitance in F/m.
    cf, "cf", given.fringe;
    /// Length of the bulk charge in metres, and its exponent.
    clc, "clc", 0.1e-6;
    cle, "cle", 0.6;
    /// Flat-band voltage of `capmod=0` in volts.
    vfbcv, "vfbcv", -1.0;
    /// Thickness of the charge layer in accumulation, in m/V.
    acde, "acde", 1.0;
    /// Surface potential that rises with the gate voltage.
    moin, "moin", 15.0;
    /// Turn-on of the charge: slope, and shift in volts.
    noff, "noff", 1.0;
    voffcv, "voffcv", 0.0;
}
