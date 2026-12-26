//! Limits on how far the voltages of a device may move in one Newton step.
//!
//! These are the published SPICE rules (L. W. Nagel, *SPICE2*, 1975, with the
//! later treatment of negative junction voltages). Each function returns `new`
//! itself when no limit applies, so callers can detect a change by comparison.

/// Limits a junction voltage to a logarithmic step above the critical voltage,
/// and to doubling steps in reverse. `scale` is the emission coefficient times
/// the thermal voltage.
pub fn junction(new: f64, old: f64, scale: f64, critical: f64) -> f64 {
    // A large saturation current can put the critical voltage below zero.
    let critical = critical.max(scale);
    if new > critical && (new - old).abs() > 2.0 * scale {
        if old <= 0.0 {
            return scale * (new / scale).ln();
        }
        let step = scale * (2.0 + ((new - old).abs() / scale - 1.0).ln());
        return old + step.copysign(new - old);
    }
    let lowest = if old > 0.0 { -old - 1.0 } else { 2.0 * old - 1.0 };
    new.max(lowest)
}

/// Limits the gate voltage of a field-effect transistor around its threshold.
pub fn gate(new: f64, old: f64, threshold: f64) -> f64 {
    let rising = new > old;
    let drive = (old - threshold).abs();
    let (short, long) = (drive + 1.0, 2.0 * drive + 2.0);
    if old < threshold {
        // Off: approach the threshold, but cross it by at most half a volt.
        return match (rising, new <= threshold + 0.5) {
            (false, _) => new.max(old - long),
            (true, true) => new.min(old + short),
            (true, false) => threshold + 0.5,
        };
    }
    match (old >= threshold + 3.5, rising) {
        (true, true) => new.min(old + long),
        (true, false) if new >= threshold + 3.5 => new.max(old - short),
        (true, false) => new.max(threshold + 2.0),
        (false, true) => new.min(threshold + 4.0),
        (false, false) => new.max(threshold - 0.5),
    }
}

/// Limits the drain-source voltage of a transistor in forward operation.
pub fn drain(new: f64, old: f64) -> f64 {
    match (old >= 3.5, new > old) {
        (true, true) => new.min(3.0 * old + 2.0),
        (true, false) => new.max(2.0),
        (false, true) => new.min(4.0),
        (false, false) => new.max(-0.5),
    }
}

/// Limits `vgs` and `vds` of a MOS transistor, whichever end acts as the source.
/// `threshold` is that at the old voltages.
pub fn channel(new: [f64; 2], old: [f64; 2], threshold: f64) -> [f64; 2] {
    let [mut vgs, mut vds] = new;
    let [old_vgs, old_vds] = old;
    if old_vds >= 0.0 {
        let limited = gate(vgs, old_vgs, threshold);
        if limited != vgs {
            vds += limited - vgs;
            vgs = limited;
        }
        vds = drain(vds, old_vds);
    } else {
        let vgd = vgs - vds;
        let limited = gate(vgd, old_vgs - old_vds, threshold);
        if limited != vgd {
            vds = vgs - limited;
        }
        let reversed = -drain(-vds, -old_vds);
        if reversed != vds {
            vds = reversed;
            vgs = limited + vds;
        }
    }
    [vgs, vds]
}

/// Limits a junction voltage in breakdown as in forward bias. `breakdown` is
/// the voltage of its knee, counted positive, and the scale of its exponential.
pub(crate) fn diode(
    new: f64,
    old: f64,
    scale: f64,
    critical: f64,
    breakdown: Option<(f64, f64)>,
) -> f64 {
    if let Some((knee, avalanche)) = breakdown
        && new < (10.0 * avalanche - knee).min(0.0)
    {
        let mirrored = junction(-(new + knee), -(old + knee), avalanche, critical);
        let limited = -(mirrored + knee);
        // The two mirrorings must not leave a rounding error that looks like a limit.
        return if (limited - new).abs() <= 1e-12 * new.abs() { new } else { limited };
    }
    junction(new, old, scale, critical)
}

/// Limits `vgs`, `vds` and `vbs` of a MOS transistor: the gate and drain
/// voltages, then the junction that conducts.
///
/// `threshold` is that at the old voltages, as seen from the end that acted as
/// the source. `critical` belongs to the source and drain junctions.
///
/// A voltage is recomputed from another only when that one was limited;
/// otherwise rounding would look like a limit.
pub fn transistor(
    new: [f64; 3],
    old: [f64; 3],
    threshold: f64,
    scale: f64,
    critical: [f64; 2],
) -> [f64; 3] {
    let [vgs, vds, mut vbs] = new;
    let [old_vgs, old_vds, old_vbs] = old;
    let [vgs, vds] = channel([vgs, vds], [old_vgs, old_vds], threshold);
    let [source_critical, drain_critical] = critical;
    if vds >= 0.0 {
        vbs = junction(vbs, old_vbs, scale, source_critical);
    } else {
        let vbd = vbs - vds;
        let limited = junction(vbd, old_vbs - old_vds, scale, drain_critical);
        if limited != vbd {
            vbs = limited + vds;
        }
    }
    [vgs, vds, vbs]
}

#[cfg(test)]
mod tests {
    use super::*;

    const VT: f64 = 0.025_865;

    #[test]
    fn small_steps_pass_unchanged() {
        for old in [-5.0, -0.1, 0.0, 0.3, 0.7, 2.0, 6.0] {
            for step in [-0.04, -1e-9, 0.0, 1e-9, 0.04] {
                let new = old + step;
                assert_eq!(junction(new, old, VT, 0.6), new);
                assert_eq!(gate(new, old, 1.0), new);
                // The caller turns the device around when drain and source trade places.
                assert_eq!(drain(new.abs(), old.abs()), new.abs());
            }
        }
    }

    #[test]
    fn junction_steps_grow_only_logarithmically() {
        let limited = junction(100.0, 0.7, VT, 0.6);
        assert!(limited > 0.7 && limited < 1.0, "{limited}");
        // The limit takes over without a jump, two thermal voltages away.
        let edge = 0.7 + 2.0 * VT;
        assert!((junction(edge + 1e-9, 0.7, VT, 0.6) - edge).abs() < 1e-8);
        assert!(junction(100.0, -3.0, VT, 0.6) < 0.3);
        assert_eq!(junction(-100.0, 0.5, VT, 0.6), -1.5);
        assert_eq!(junction(-100.0, -1.5, VT, 0.6), -4.0);
    }

    #[test]
    fn repeated_limiting_reaches_every_target() {
        for target in [-200.0, -1.0, 0.65, 0.9, 5.0] {
            let (mut now, mut steps) = (0.6, 0);
            while now != target {
                now = junction(target, now, VT, 0.6);
                steps += 1;
                assert!(steps < 100, "{target} not reached, stuck at {now}");
            }
        }
        for (target, start) in [(10.0, -5.0), (-5.0, 10.0), (1.2, 0.0), (0.0, 1.2)] {
            let (mut vgs, mut vds, mut steps) = (start, start, 0);
            while vgs != target || vds != target {
                vgs = gate(target, vgs, 0.7);
                vds = if vds >= 0.0 { drain(target, vds) } else { -drain(-target, -vds) };
                steps += 1;
                assert!(steps < 30, "{target} not reached, stuck at {vgs} and {vds}");
            }
        }
    }
}
