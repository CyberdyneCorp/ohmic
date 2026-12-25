//! Assembles shader source from its parts.

const PARAMS: &str = include_str!("shaders/params.wgsl");
const GUARD_ON: &str = include_str!("shaders/guard_on.wgsl");
const GUARD_OFF: &str = include_str!("shaders/guard_off.wgsl");
const DOUBLE_FLOAT: &str = include_str!("shaders/df.wgsl");
const PROBE: &str = include_str!("shaders/probe.wgsl");
const REAL_DOUBLE_FLOAT: &str = include_str!("shaders/real_df.wgsl");
const REAL_FLOAT64: &str = include_str!("shaders/real_f64.wgsl");
/// naga only knows 64-bit floats after this line, which must come first.
const ENABLE_FLOAT64: &str = "enable wgpu_f64;";
const ELIMINATION: &str = include_str!("shaders/lu.wgsl");

/// Entry point of [`probe_source`].
pub const PROBE_ENTRY: &str = "run_probe";
/// Entry point of [`elimination_source`].
pub const ELIMINATION_ENTRY: &str = "solve_batch";
/// Invocations per workgroup in every kernel.
pub const WORKGROUP_SIZE: u32 = 64;

/// How double-float shaders are protected from the optimiser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Not at all. Right only where the compiler happens to keep the arithmetic as written.
    Plain,
    /// Every rounded result passes through an integer operation the compiler cannot simplify.
    Guarded,
}

/// The number format a batch is solved in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    /// Native 64-bit floats, about 16 digits.
    Float64,
    /// Pairs of 32-bit floats, about 14 digits.
    DoubleFloat,
}

/// The kernel that runs one double-float operation on many cases.
pub fn probe_source(route: Route) -> String {
    let guard = match route {
        Route::Plain => GUARD_OFF,
        Route::Guarded => GUARD_ON,
    };
    [PARAMS, guard, DOUBLE_FLOAT, PROBE].join("\n")
}

/// The kernel that solves many small systems. Double-float always uses [`Route::Guarded`].
pub fn elimination_source(precision: Precision) -> String {
    match precision {
        Precision::Float64 => [ENABLE_FLOAT64, PARAMS, REAL_FLOAT64, ELIMINATION].join("\n"),
        Precision::DoubleFloat => {
            [PARAMS, GUARD_ON, DOUBLE_FLOAT, REAL_DOUBLE_FLOAT, ELIMINATION].join("\n")
        }
    }
}
