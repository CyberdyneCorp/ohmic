//! What versions 3.0 and 3.1 do not have, or do in another way.
//!
//! Derived from `b3v0set.c`, `b3v0ld.c`, `b3v1set.c` and `b3v1ld.c` of BSIM3 3.0
//! and 3.1 of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_device::ModelCard;
use ohmic_models::kit::Dual;

use crate::common::{above_a_tenth, above_a_twentieth, above_three_eighths, keep_above};
use crate::version::Bsim3;

/// Parameters that came with 3.2, those that depend on the size first.
const SCALED_OF_3_2: [&str; 6] = ["acde", "alpha1", "moin", "noff", "vfb", "voffcv"];
const PLAIN_OF_3_2: [&str; 28] = [
    "acm", "calcacm", "ijth", "ld", "ldif", "llc", "lmlt", "lwc", "lwlc", "rd", "rdc", "rs", "rsc",
    "tcj", "tcjsw", "tcjswg", "toxm", "tpb", "tpbsw", "tpbswg", "wlc", "wmlt", "wwc", "wwlc", "xl",
    "xw", "acnqsmod", "lintnoi",
];

/// Parameters that came with 3.1.
const SCALED_OF_3_1: [&str; 1] = ["vfbcv"];
const PLAIN_OF_3_1: [&str; 9] =
    ["cjswg", "hdif", "jsw", "mjswg", "nj", "paramchk", "pbswg", "version", "xti"];

/// Least factor where 3.0 lets one become zero or negative, which gives no
/// usable current.
const LEAST: f64 = 0.01;

/// Whether `release` lacks the parameter `name`.
fn lacks(release: Bsim3, name: &str) -> bool {
    let has = |scaled: &[&str], plain: &[&str]| {
        let base = name.strip_prefix(['l', 'w', 'p']).unwrap_or(name);
        plain.contains(&name) || scaled.contains(&name) || scaled.contains(&base)
    };
    release < Bsim3::V3_2 && has(&SCALED_OF_3_2, &PLAIN_OF_3_2)
        || release < Bsim3::V3_1 && has(&SCALED_OF_3_1, &PLAIN_OF_3_1)
}

/// The card with what `release` knows, and the names of all others.
pub(super) fn known(card: &ModelCard, release: Bsim3) -> (ModelCard, Vec<&str>) {
    let names = card.params.iter().map(|(name, _)| name);
    let unknown: Vec<&str> = names.filter(|name| lacks(release, name)).collect();
    let mut known = card.clone();
    for name in &unknown {
        known.params.remove(name);
    }
    // The choice of the release has used it.
    (known, unknown.into_iter().filter(|name| *name != "version").collect())
}

/// The values of `capmod`, and its default.
pub(super) fn charge_laws(release: Bsim3) -> (&'static [i32], i32) {
    match release {
        Bsim3::V3_0 => (&[1, 2], 1),
        Bsim3::V3_1 => (&[0, 1, 2], 2),
        _ => (&[0, 1, 2, 3], 3),
    }
}

/// The factors of the form `1 + x`, which 3.0 bounds abruptly or not at all and
/// all others smoothly.
impl Bsim3 {
    fn is_abrupt(self) -> bool {
        self == Self::V3_0
    }

    /// Of the characteristic length by the body voltage.
    pub(super) fn length_factor<const N: usize>(self, x: Dual<N>) -> Dual<N> {
        if self.is_abrupt() { floored(x + 1.0, 1e-10) } else { above_three_eighths(x) }
    }

    /// Emission coefficient of the subthreshold current.
    pub(super) fn emission<const N: usize>(self, x: Dual<N>) -> Dual<N> {
        if self.is_abrupt() { floored(x + 1.0, 1.0) } else { above_three_eighths(x) }
    }

    /// Fall of the threshold by the drain voltage.
    pub(super) fn barrier_lowering<const N: usize>(self, x: Dual<N>) -> Dual<N> {
        if self.is_abrupt() { x } else { keep_above(x, 1e-4) }
    }

    /// Of the bulk charge and of the output voltages.
    pub(super) fn factor<const N: usize>(self, x: Dual<N>) -> Dual<N> {
        if self.is_abrupt() { floored(x + 1.0, LEAST) } else { above_a_twentieth(x) }
    }

    /// Of the resistance of the lightly doped ends.
    pub(super) fn series_factor<const N: usize>(self, x: Dual<N>) -> Dual<N> {
        if self.is_abrupt() { floored(x + 1.0, 0.0) } else { above_a_twentieth(x) }
    }

    /// Fall of the mobility.
    pub(super) fn mobility_reduction<const N: usize>(self, x: Dual<N>) -> Dual<N> {
        if self.is_abrupt() { floored(x + 1.0, LEAST) } else { above_a_tenth(x) }
    }

    /// Effective width of the channel in metres.
    pub(super) fn width<const N: usize>(self, x: Dual<N>) -> Dual<N> {
        if self.is_abrupt() { floored(x, 1e-8) } else { keep_above(x, 2e-8) }
    }

    /// Coefficient `x` of the bulk charge by its `factor` with `keta`.
    pub(super) fn bulk_charge<const N: usize>(self, x: Dual<N>, factor: Dual<N>) -> Dual<N> {
        if self.is_abrupt() { floored(x * factor, LEAST) } else { keep_above(x, 0.1) * factor }
    }

    /// The share `a1 drive + a2` of the velocity that saturates in 3.0.
    pub(super) fn sharp_share<const N: usize>([a1, a2]: [f64; 2], drive: Dual<N>) -> Dual<N> {
        let share = floored(drive * a1 + a2, LEAST);
        if share.value > 1.0 { Dual::constant(1.0) } else { share }
    }
}

fn floored<const N: usize>(x: Dual<N>, least: f64) -> Dual<N> {
    if x.value > least { x } else { Dual::constant(least) }
}
