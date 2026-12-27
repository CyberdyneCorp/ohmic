//! The functions of the language.

use crate::form::{Analysis, Binary, Math};

/// A function that a model can call by a plain name.
#[derive(Clone, Copy, Debug)]
pub(super) enum Builtin {
    /// One real number.
    Math(Math),
    /// One number, whose type stays.
    Absolute,
    /// Two real numbers.
    Real2(Binary),
    /// Two numbers, which are real if one of them is.
    Any2(Binary),
    TimeDerivative,
    TimeIntegral,
    /// `idtmod`
    WrappedIntegral,
    PartialDerivative,
    WhiteNoise,
    FlickerNoise,
    NoiseTable {
        is_logarithmic: bool,
    },
    Laplace {
        has_zeros: bool,
        has_poles: bool,
    },
    Analysis,
    Transition,
    Slew,
    Delay,
    LastCrossing,
    /// Part of the standard, but not of this compiler.
    Unsupported,
    /// Only stands in `@(...)`.
    Event,
}

/// Finds a function by its name.
pub(super) fn find(name: &str) -> Option<Builtin> {
    Some(match name {
        "abs" => Builtin::Absolute,
        "min" => Builtin::Any2(Binary::Minimum),
        "max" => Builtin::Any2(Binary::Maximum),
        "ddt" => Builtin::TimeDerivative,
        "idt" => Builtin::TimeIntegral,
        "idtmod" => Builtin::WrappedIntegral,
        "ddx" => Builtin::PartialDerivative,
        "white_noise" => Builtin::WhiteNoise,
        "flicker_noise" => Builtin::FlickerNoise,
        "noise_table" => Builtin::NoiseTable { is_logarithmic: false },
        "noise_table_log" => Builtin::NoiseTable { is_logarithmic: true },
        "laplace_zp" => Builtin::Laplace { has_zeros: true, has_poles: true },
        "laplace_zd" => Builtin::Laplace { has_zeros: true, has_poles: false },
        "laplace_np" => Builtin::Laplace { has_zeros: false, has_poles: true },
        "laplace_nd" => Builtin::Laplace { has_zeros: false, has_poles: false },
        "analysis" => Builtin::Analysis,
        "limexp" => Builtin::Math(Math::LimitedExponential),
        "absdelay" => Builtin::Delay,
        "transition" => Builtin::Transition,
        "slew" => Builtin::Slew,
        "last_crossing" => Builtin::LastCrossing,
        "ac_stim" | "zi_zp" | "zi_zd" | "zi_np" | "zi_nd" => Builtin::Unsupported,
        "cross" | "above" | "absdelta" | "timer" | "initial_step" | "final_step" => Builtin::Event,
        _ => return math(name),
    })
}

/// The functions that also exist with a dollar sign.
pub(super) fn math(name: &str) -> Option<Builtin> {
    Some(match name {
        "pow" => Builtin::Real2(Binary::Power),
        "atan2" => Builtin::Real2(Binary::ArcTangent),
        "hypot" => Builtin::Real2(Binary::Hypotenuse),
        "exp" => Builtin::Math(Math::Exponential),
        "ln" => Builtin::Math(Math::Logarithm),
        "log" => Builtin::Math(Math::Logarithm10),
        "sqrt" => Builtin::Math(Math::SquareRoot),
        "floor" => Builtin::Math(Math::Floor),
        "ceil" => Builtin::Math(Math::Ceiling),
        "sin" => Builtin::Math(Math::Sine),
        "cos" => Builtin::Math(Math::Cosine),
        "tan" => Builtin::Math(Math::Tangent),
        "asin" => Builtin::Math(Math::ArcSine),
        "acos" => Builtin::Math(Math::ArcCosine),
        "atan" => Builtin::Math(Math::ArcTangent),
        "sinh" => Builtin::Math(Math::HyperbolicSine),
        "cosh" => Builtin::Math(Math::HyperbolicCosine),
        "tanh" => Builtin::Math(Math::HyperbolicTangent),
        "asinh" => Builtin::Math(Math::AreaSine),
        "acosh" => Builtin::Math(Math::AreaCosine),
        "atanh" => Builtin::Math(Math::AreaTangent),
        _ => return None,
    })
}

pub(super) fn is_known(name: &str) -> bool {
    find(name).is_some()
}

/// The analysis behind a name for `analysis()` and `@(initial_step())`.
pub(super) fn analysis(name: &str) -> Option<Analysis> {
    Some(match name {
        "ac" => Analysis::SmallSignal,
        "dc" => Analysis::Direct,
        "noise" => Analysis::Noise,
        "tran" => Analysis::Transient,
        "ic" => Analysis::InitialPoint,
        "static" => Analysis::Static,
        "nodeset" => Analysis::NodeSet,
        _ => return None,
    })
}
