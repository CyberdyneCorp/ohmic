//! Values that the equations cannot take, and those that are replaced.
//!
//! Derived from `b3check.c` of BSIM3 3.3.0 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::device_error;

use super::card::Card;
use super::size::Size;

/// Fails if a value for this size and temperature is impossible.
pub(super) fn require_valid(name: &str, card: &Card, size: &Size) -> SimResult<()> {
    let p = &size.p;
    let has_charge = card.charge_law > 0;
    let is_overlapped = has_charge && (p.cgsl != 0.0 || p.cgdl != 0.0);
    let rules = [
        ("nlx", p.nlx, p.nlx >= -size.length, "at least minus the effective length"),
        (
            "lintnoi",
            card.noise.length_offset,
            card.noise.length_offset < size.length / 2.0,
            "less than half the effective length",
        ),
        ("nch", p.nch, p.nch > 0.0, "greater than zero"),
        ("nsub", p.nsub, p.nsub > 0.0, "greater than zero"),
        ("ngate", p.ngate, (0.0..=1e25).contains(&p.ngate), "from 0 to 1e25"),
        ("xj", p.xj, p.xj > 0.0, "greater than zero"),
        ("dvt1", p.dvt1, p.dvt1 >= 0.0, "zero or more"),
        ("dvt1w", p.dvt1w, p.dvt1w >= 0.0, "zero or more"),
        ("w0", p.w0, p.w0 != -size.width, "other than minus the effective width"),
        ("b1", p.b1, p.b1 != -size.width, "other than minus the effective width"),
        ("dsub", p.dsub, p.dsub >= 0.0, "zero or more"),
        ("u0", size.mobility, size.mobility > 0.0, "greater than zero"),
        ("delta", p.delta, p.delta >= 0.0, "zero or more"),
        ("vsat", size.velocity, size.velocity > 0.0, "greater than zero"),
        ("pclm", p.pclm, p.pclm > 0.0, "greater than zero"),
        ("drout", p.drout, p.drout >= 0.0, "zero or more"),
        ("clc", p.clc, p.clc >= 0.0, "zero or more"),
        ("ckappa", p.ckappa, !is_overlapped || p.ckappa > 0.0, "greater than zero"),
        ("noff", p.noff, !has_charge || p.noff > 0.0, "greater than zero"),
        ("moin", p.moin, card.charge_law != 3 || p.moin > 0.0, "greater than zero"),
    ];
    match rules.into_iter().find(|(_, value, valid, _)| !valid || !value.is_finite()) {
        None => Ok(()),
        Some((parameter, value, _, rule)) => {
            let message =
                format!("`{parameter}` = {value} for this size and temperature must be {rule}");
            Err(device_error(name, message))
        }
    }
}

/// Replaces a value.
type Replace = fn(&mut Size);

/// A value that is replaced.
pub(super) struct Correction {
    pub(super) parameter: &'static str,
    /// What is wrong and what is taken instead.
    pub(super) message: String,
    pub(super) apply: Replace,
}

/// The values that are replaced, which the original only does with `paramchk=1`.
pub(super) fn corrections(card: &Card, size: &Size) -> Vec<Correction> {
    if !card.thorough {
        return Vec::new();
    }
    let p = &size.p;
    let is_tiny = p.rdsw >= 0.0 && size.series > 0.0 && size.series < 0.001;
    let [source, drain, bulk] = card.overlaps;
    let saturation: Replace = |size| (size.p.a1, size.p.a2) = (0.0, 1.0);
    let over_source: Replace = |size| size.overlaps[0] = size.p.cf * size.charge_width;
    let over_drain: Replace = |size| size.overlaps[1] = size.p.cf * size.charge_width;
    let negative = "is negative, so it is set to 0";
    let mut found = Vec::new();
    let mut check = |is_wrong, parameter, value: f64, what: &str, apply: Replace| {
        if is_wrong {
            let message = format!("`{parameter}` = {value} {what}");
            found.push(Correction { parameter, message, apply });
        }
    };
    check(p.a2 < 0.01, "a2", p.a2, "is too small, so it is set to 0.01", |size| size.p.a2 = 0.01);
    check(p.a2 > 1.0, "a2", p.a2, "is above 1, so it is set to 1 and `a1` to 0", saturation);
    check(p.rdsw < 0.0, "rdsw", p.rdsw, negative, |size| size.series = 0.0);
    let what = "gives less than 0.001 ohm, so it is set to 0";
    check(is_tiny, "rdsw", p.rdsw, what, |size| size.series = 0.0);
    check(source < 0.0, "cgso", source, negative, over_source);
    check(drain < 0.0, "cgdo", drain, negative, over_drain);
    check(bulk < 0.0, "cgbo", bulk, negative, |size| size.overlaps[2] = 0.0);
    found
}
