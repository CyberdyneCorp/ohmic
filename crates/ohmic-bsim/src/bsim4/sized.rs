//! The parameters of a BSIM4 card that depend on the size of the channel.
//!
//! Names and defaults are those of `b4set.c` and `b4temp.c` of BSIM4 4.8.3,
//! 4.7.0, 4.6.5 and 4.5.0 of the UC Berkeley BSIM Research Group, and changed;
//! see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::Reader;

use crate::common::{InverseSize, Scaled};
use crate::version::Bsim4;

/// What the defaults depend on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Defaults {
    /// Whether the transistor is n-channel.
    pub(super) n_channel: bool,
    /// `mobmod`.
    pub(super) mobility_law: i32,
    pub(super) release: Bsim4,
}

impl Defaults {
    /// `n` or `p`, by the type of the transistor.
    fn by_type(self, n: f64, p: f64) -> f64 {
        if self.n_channel { n } else { p }
    }

    /// Whether the coefficient of the body bias is without a unit of field.
    fn body_factor(self) -> bool {
        self.mobility_law == 1 || self.mobility_law == 5
    }
}

/// Makes the struct with the parameters of a card, and that with their values
/// for one size. Every parameter `x` also has `lx`, `wx` and `px`.
macro_rules! sized_parameters {
    (|$given:ident| $($(#[$doc:meta])* $name:ident = $default:expr,)*) => {
        /// The parameters as the card gives them.
        #[derive(Clone, Debug)]
        pub(super) struct SizedCard {
            $($name: Scaled,)*
        }

        /// Their values for one size of the channel, named as on the card.
        #[derive(Clone, Copy, Debug)]
        pub(super) struct Sized {
            $($(#[$doc])* pub(super) $name: f64,)*
        }

        impl SizedCard {
            /// Reads every parameter with its three dependences.
            #[allow(clippy::too_many_lines, reason = "one line for each parameter")]
            pub(super) fn read(reader: &mut Reader<'_>, $given: Defaults) -> SimResult<Self> {
                Ok(Self {
                    $($name: Scaled::read(
                        reader,
                        [
                            stringify!($name),
                            concat!("l", stringify!($name)),
                            concat!("w", stringify!($name)),
                            concat!("p", stringify!($name)),
                        ],
                        $default,
                    )?,)*
                })
            }

            /// The values for a transistor of this size.
            pub(super) fn at(&self, size: InverseSize) -> Sized {
                Sized { $($name: self.$name.at(size),)* }
            }

            /// The value of each parameter for a large transistor.
            pub(super) fn bases(&self) -> Sized {
                Sized { $($name: self.$name.base,)* }
            }
        }
    };
}

sized_parameters! {
    |given|

    // Doping and flat band.
    /// Depth of the source and drain junctions in metres.
    xj = 0.15e-6,
    /// Doping of the substrate in cm⁻³.
    nsub = 6e16,
    /// Doping of the channel at the edge of the depletion region in cm⁻³.
    ndep = 1.7e17,
    /// Doping of source and drain in cm⁻³.
    nsd = 1e20,
    /// Doping of the gate in cm⁻³; 0 for a metal gate.
    ngate = 0.0,
    /// Change of the surface potential by non-uniform doping in volts.
    phin = 0.0,
    /// Body effect near the surface and in the bulk in V½.
    gamma1 = 0.0,
    gamma2 = 0.0,
    /// Bulk voltage at which the depletion region is `xt` deep.
    vbx = 0.0,
    /// Lowest bulk voltage in volts.
    vbm = -3.0,
    /// Depth of the implanted doping in metres.
    xt = 1.55e-7,
    /// Flat-band voltage in volts.
    vfb = -1.0,

    // Threshold.
    /// Threshold of a long channel without body bias in volts.
    vth0 = given.by_type(0.7, -0.7),
    /// Body effect of first (V½) and second order.
    k1 = 0.0,
    k2 = 0.0,
    /// Narrow-width effect, with its dependence on the bulk (1/V).
    k3 = 80.0,
    k3b = 0.0,
    /// Offset of the width in the narrow-width effect in metres.
    w0 = 2.5e-6,
    /// Temperature dependence of the threshold: for all lengths (V), by
    /// length (V m) and by the bulk voltage.
    kt1 = -0.11,
    kt1l = 0.0,
    kt2 = 0.022,
    /// Lateral non-uniform doping, without and with body bias, in metres.
    lpe0 = 1.74e-7,
    lpeb = 0.0,
    /// Short-channel effect: size, exponent and dependence on the bulk (1/V).
    dvt0 = 2.2,
    dvt1 = 0.53,
    dvt2 = -0.032,
    /// The same for narrow and short channels.
    dvt0w = 0.0,
    dvt1w = 5.3e6,
    dvt2w = -0.032,
    /// Lowering of the barrier by the drain, with its dependence on the bulk (1/V).
    eta0 = 0.08,
    etab = -0.07,
    /// Change of `eta0` with temperature.
    teta0 = 0.0,
    /// Exponents of the lowering of the barrier in the threshold and in the
    /// output resistance.
    drout = 0.56,
    dsub = 0.56,
    /// Shift of the threshold by the drain in long pocket-implanted channels.
    dvtp0 = 0.0,
    dvtp1 = 0.0,
    dvtp2 = 0.0,
    dvtp3 = 0.0,
    dvtp4 = 0.0,
    dvtp5 = 0.0,

    // Subthreshold.
    /// Swing factor, and its change with temperature.
    nfactor = 1.0,
    tnfactor = 0.0,
    /// Coupling between the channel and drain and source (F/m²), with its
    /// dependence on bulk and drain (F/(V m²)).
    cdsc = 2.4e-4,
    cdscb = 0.0,
    cdscd = 0.0,
    /// Capacitance of interface traps in F/m².
    cit = 0.0,
    /// Offset of the threshold below it in volts, and its change with
    /// temperature (1/K).
    voff = -0.08,
    tvoff = 0.0,
    /// Moderate inversion of the current and of the charges.
    minv = 0.0,
    minvcv = 0.0,

    // Mobility and saturation.
    /// Mobility at low fields in m²/(V s), or cm²/(V s) if above 1.
    u0 = given.by_type(0.067, 0.025),
    /// Its exponent of temperature.
    ute = -1.5,
    /// Fall of the mobility with the vertical field.
    ua = if given.mobility_law == 2 || given.mobility_law == 6 { 1e-15 } else { 1e-9 },
    ub = 1e-19,
    uc = if given.body_factor() { -0.0465 } else { -0.0465e-9 },
    /// Coulomb scattering (1/m²).
    ud = if given.release == Bsim4::V4_5 { 1e14 } else { 0.0 },
    /// Changes of these four with temperature.
    ua1 = 1e-9,
    ub1 = -1e-18,
    uc1 = if given.body_factor() { -0.056 } else { -0.056e-9 },
    ud1 = 0.0,
    /// Fall of the mobility in short channels, with its length in metres.
    up = 0.0,
    lp = 1e-8,
    /// Exponent of the vertical field for `mobmod=2`.
    eu = given.by_type(1.67, 1.0),
    /// Exponent of Coulomb scattering for `mobmod=3`, and its own of temperature.
    ucs = given.by_type(1.67, 1.0),
    ucste = -4.775e-3,
    /// Saturation velocity and its fall with temperature in m/s.
    vsat = 8e4,
    at = 3.3e4,
    /// Bulk charge, with its dependence on the gate (1/V), the width (m) and
    /// the bulk (1/V).
    a0 = 1.0,
    ags = 0.0,
    b0 = 0.0,
    b1 = 0.0,
    keta = -0.047,
    /// `keta` of the charges.
    ketac = -0.047,
    /// Current that is not saturated: slope (1/V) and lowest value.
    a1 = 0.0,
    a2 = 1.0,
    /// Smoothness of the change to saturation in volts.
    delta = 0.01,
    /// Velocity overshoot, and the limit of velocity at the source in m/s
    /// with its back-scattering.
    lambda = 0.0,
    vtl = 2e5,
    xn = 3.0,

    // Series resistance.
    /// Resistance of both sides with `rdsmod=0`, and of source and drain
    /// with `rdsmod=1`, in ohm µm^wr.
    rdsw = 200.0,
    rsw = 100.0,
    rdw = 100.0,
    /// Dependence on the gate (1/V), on the bulk (V^-½) and on temperature.
    prwg = 1.0,
    prwb = 0.0,
    prt = 0.0,
    /// Exponent of the width.
    wr = 1.0,
    /// Changes of the width with the gate (m/V) and the bulk (m/V½).
    dwg = 0.0,
    dwb = 0.0,

    // Output resistance.
    /// Modulation of the channel length.
    pclm = 1.3,
    /// Lowering of the barrier: for short and for all channels, and its
    /// dependence on the bulk (1/V).
    pdiblc1 = 0.39,
    pdiblc2 = 0.0086,
    pdiblcb = 0.0,
    /// Fall of the output resistance by pocket implants (V/m½).
    fprout = 0.0,
    /// Shift of the threshold by the drain, and its dependence on it (1/V).
    pdits = 0.0,
    pditsd = 0.0,
    /// Current into the bulk that lowers the output resistance (V/m, m/V).
    pscbe1 = 4.24e8,
    pscbe2 = 1e-5,
    /// Dependence of the Early voltage on the gate.
    pvag = 0.0,

    // Currents into the bulk.
    /// Impact ionisation (m/V, 1/V) and its exponent (1/V).
    alpha0 = 0.0,
    alpha1 = 0.0,
    beta0 = 0.0,
    /// Tunnelling at the drain by the gate: factor (S), field (V/m), body
    /// effect (V³) and band bending (V).
    agidl = 0.0,
    bgidl = 2.3e9,
    cgidl = 0.5,
    egidl = 0.8,
    /// The other law of it: weight of the gate, and the bulk effect (V, V).
    rgidl = 1.0,
    kgidl = 0.0,
    fgidl = if given.release >= Bsim4::V4_8 { 1.0 } else { 0.0 },
    /// The same at the source.
    agisl = 0.0,
    bgisl = 2.3e9,
    cgisl = 0.5,
    egisl = 0.8,
    rgisl = 1.0,
    kgisl = 0.0,
    fgisl = if given.release >= Bsim4::V4_8 { 1.0 } else { 0.0 },

    // Currents through the oxide: each with factors in (F s²/g)½/m and
    // (F s²/g)½/(m V), and one in 1/V.
    /// Into the channel.
    aigc = given.by_type(1.36e-2, 9.8e-3),
    bigc = given.by_type(1.71e-3, 7.59e-4),
    cigc = given.by_type(0.075, 0.03),
    /// Into the source.
    aigs = given.by_type(1.36e-2, 9.8e-3),
    bigs = given.by_type(1.71e-3, 7.59e-4),
    cigs = given.by_type(0.075, 0.03),
    /// Into the drain.
    aigd = given.by_type(1.36e-2, 9.8e-3),
    bigd = given.by_type(1.71e-3, 7.59e-4),
    cigd = given.by_type(0.075, 0.03),
    /// Into the bulk in accumulation.
    aigbacc = 1.36e-2,
    bigbacc = 1.71e-3,
    cigbacc = 0.075,
    /// Into the bulk in inversion.
    aigbinv = 1.11e-2,
    bigbinv = 9.49e-4,
    cigbinv = 0.006,
    /// Factors on the thermal voltage of these currents.
    nigc = 1.0,
    nigbinv = 3.0,
    nigbacc = 1.0,
    /// Exponent of the thickness of the oxide.
    ntox = 1.0,
    /// Band bending of the current into the bulk in inversion in volts.
    eigbinv = 1.1,
    /// Dependence of the division between drain and source on `vds`.
    pigcd = 1.0,
    /// Thickness of the oxide over source and drain by that over the channel.
    poxedge = 1.0,

    // Charges.
    /// Overlap with the lightly doped source and drain in F/m, and the
    /// voltages of its bias dependence.
    cgsl = 0.0,
    cgdl = 0.0,
    ckappas = 0.6,
    ckappad = 0.6,
    /// Fringing capacitance in F/m.
    cf = 0.0,
    /// Length (m) and exponent of the bulk charge in short channels.
    clc = 1e-7,
    cle = 0.6,
    /// Flat-band voltage for `capmod=0` in volts.
    vfbcv = -1.0,
    /// Thickness of the charge in accumulation and depletion (m/V).
    acde = 1.0,
    /// Surface potential in strong inversion.
    moin = 15.0,
    /// Swing factor and offset (V) of the charge, and its change with
    /// temperature (1/K).
    noff = 1.0,
    voffcv = 0.0,
    tvoffcv = 0.0,
    /// Resistance between the gate and the channel.
    xrcrg1 = 12.0,
    xrcrg2 = 1.0,
    /// Offset of the flat band over source and drain in volts, and its change
    /// with temperature (1/K).
    vfbsdoff = 0.0,
    tvfbsdoff = 0.0,

    // Nearness of a well.
    /// Effect on the threshold (V) and on `k2`.
    kvth0we = 0.0,
    k2we = 0.0,
}
