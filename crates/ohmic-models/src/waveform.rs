//! The value of source waveforms over time, and where they have corners.

use std::f64::consts::TAU;

use ohmic_device::Waveform;

/// Two instants closer than this fraction are the same instant. It hides the
/// rounding between, for example, the end of one period and the start of the next.
const SAME_INSTANT: f64 = 8.0 * f64::EPSILON;

/// Checks a waveform. The error says what is wrong.
pub(crate) fn check(waveform: &Waveform) -> Result<(), String> {
    let (finite, positive): (Vec<f64>, Vec<(&str, f64)>) = match waveform {
        Waveform::Pulse { v1, v2, td, tr, tf, pw, np, .. } => {
            for (name, time) in [("tr", tr), ("tf", tf), ("pw", pw)] {
                if time.is_nan() || *time < 0.0 {
                    return Err(format!("pulse `{name}` = {time} cannot be negative"));
                }
            }
            (vec![*v1, *v2, *td], vec![("np", *np)])
        }
        Waveform::Sin { vo, va, freq, td, theta, phase } => {
            (vec![*vo, *va, *freq, *td, *theta, *phase], vec![])
        }
        Waveform::Exp { v1, v2, td1, tau1, td2, tau2 } => {
            if td2 < td1 {
                return Err(format!("exp `td2` = {td2} comes before `td1` = {td1}"));
            }
            (vec![*v1, *v2, *td1, *td2], vec![("tau1", *tau1), ("tau2", *tau2)])
        }
        Waveform::Sffm { vo, va, fc, mdi, fs, td, phases: [a, b] } => {
            (vec![*vo, *va, *fc, *mdi, *fs, *td, *a, *b], vec![])
        }
        Waveform::Am { vo, vmo, vma, fm, fc, td, phases: [a, b] } => {
            (vec![*vo, *vmo, *vma, *fm, *fc, *td, *a, *b], vec![])
        }
        Waveform::Modulated(modulation) => return modulation.check(),
        Waveform::Random { points } => return check_pwl(points, None, 0.0),
        // Without points until a program sets them.
        Waveform::External { points } if points.is_empty() => return Ok(()),
        Waveform::External { points } => return check_pwl(points, None, 0.0),
        Waveform::Pwl { points, repeat, delay } => return check_pwl(points, *repeat, *delay),
    };
    if finite.iter().any(|value| !value.is_finite()) {
        return Err("the waveform has a value that is not finite".to_owned());
    }
    match positive.iter().find(|(_, value)| value.is_nan() || *value <= 0.0) {
        Some((name, value)) => Err(format!("`{name}` = {value} must be greater than zero")),
        None => Ok(()),
    }
}

fn check_pwl(points: &[(f64, f64)], repeat: Option<f64>, delay: f64) -> Result<(), String> {
    let Some(&(end, _)) = points.last() else {
        return Err("pwl needs at least one point".to_owned());
    };
    let finite = points.iter().all(|(time, value)| time.is_finite() && value.is_finite());
    if !finite || !delay.is_finite() {
        return Err("pwl has a value that is not finite".to_owned());
    }
    if let Some(pair) = points.windows(2).find(|pair| pair[1].0 < pair[0].0) {
        return Err(format!("pwl times must increase, but {} follows {}", pair[1].0, pair[0].0));
    }
    match repeat {
        Some(from) if !(from >= 0.0 && from < end) => {
            Err(format!("pwl cannot repeat from {from}; its last time is {end}"))
        }
        _ => Ok(()),
    }
}

/// The value of `waveform` at `time`.
pub(crate) fn value(waveform: &Waveform, time: f64) -> f64 {
    modulated(waveform, time, time)
}

/// The same with a signal of the time `slow` on the carrier of a modulated waveform.
pub(crate) fn modulated(waveform: &Waveform, time: f64, slow: f64) -> f64 {
    match waveform {
        Waveform::Modulated(modulation) => modulation.value(time, slow),
        Waveform::Pulse { v1, v2, td, tr, tf, pw, per, np } => {
            let mut t = time - td;
            if repeats(*per) && t >= np * per {
                return *v1;
            }
            if repeats(*per) && t > *per {
                t -= per * (t / per).floor();
            }
            let (top, end) = (tr + pw, tr + pw + tf);
            match t {
                _ if t <= 0.0 || t >= end => *v1,
                _ if t < *tr => v1 + (v2 - v1) * t / tr,
                _ if t <= top => *v2,
                _ => v2 + (v1 - v2) * (t - top) / tf,
            }
        }
        Waveform::Sin { vo, va, freq, td, theta, phase } => {
            // Before the delay the sine stands still at its starting phase.
            let t = (time - td).max(0.0);
            vo + va * (TAU * freq * t + phase.to_radians()).sin() * (-theta * t).exp()
        }
        Waveform::Exp { v1, v2, td1, tau1, td2, tau2 } => {
            let rise = |start: f64, tau: f64| -(-(time - start).max(0.0) / tau).exp_m1();
            v1 + (v2 - v1) * (rise(*td1, *tau1) - rise(*td2, *tau2))
        }
        Waveform::Pwl { points, repeat, delay } => pwl(points, *repeat, time - delay),
        // As in ngspice, modulated sources are off until their delay is over.
        Waveform::Sffm { td, .. } | Waveform::Am { td, .. } if slow <= *td => 0.0,
        Waveform::Sffm { vo, va, fc, mdi, fs, td, phases } => {
            let [t, slow] = [time, slow].map(|time| TAU * (time - td));
            let [signal, carrier] = phases.map(f64::to_radians);
            vo + va * (fc * t + carrier + mdi * (fs * slow + signal).sin()).sin()
        }
        Waveform::Am { vo, vmo, vma, fm, fc, td, phases } => {
            let [t, slow] = [time, slow].map(|time| TAU * (time - td));
            let [signal, carrier] = phases.map(f64::to_radians);
            vo + (vmo + vma * (fm * slow + signal).sin()) * (fc * t + carrier).sin()
        }
        Waveform::Random { points } | Waveform::External { points } => pwl(points, None, time),
    }
}

fn pwl(points: &[(f64, f64)], repeat: Option<f64>, mut t: f64) -> f64 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return 0.0 };
    if let Some(from) = repeat
        && t > last.0
    {
        t = from + (t - from).rem_euclid(last.0 - from);
    }
    let next = points.partition_point(|point| point.0 < t);
    match (next, points.get(next)) {
        (0, _) => first.1,
        (_, None) => last.1,
        (_, Some(end)) => {
            let start = points[next - 1];
            start.1 + (end.1 - start.1) * (t - start.0) / (end.0 - start.0)
        }
    }
}

fn repeats(period: f64) -> bool {
    period > 0.0 && period.is_finite()
}

/// The first corner of `waveform` strictly after `time`.
pub(crate) fn next_corner(waveform: &Waveform, time: f64) -> Option<f64> {
    match waveform {
        Waveform::Pulse { td, tr, tf, pw, per, np, .. } => {
            let corners = [0.0, *tr, tr + pw, tr + pw + tf];
            if !repeats(*per) {
                return first_after(time, corners.iter().map(|corner| td + corner));
            }
            let cycle = ((time - td) / per).floor().max(0.0);
            // The corner may lie in the next cycle, and rounding may misplace `time` by one.
            let cycles = [(cycle - 1.0).max(0.0), cycle, cycle + 1.0, cycle + 2.0];
            // A cycle cut short by the period never reaches its later corners.
            let reached = |corner: &&f64| **corner <= *per;
            let end = td + np * per;
            let all = cycles.iter().flat_map(|cycle| {
                let start = td + cycle * per;
                corners.iter().filter(reached).map(move |corner| start + corner)
            });
            first_after(time, all.filter(|corner| *corner < end).chain([end]))
        }
        Waveform::Sin { td, .. } => first_after(time, [*td]),
        Waveform::Exp { td1, td2, .. } => first_after(time, [*td1, *td2]),
        Waveform::Pwl { points, repeat, delay } => {
            let Some(from) = repeat else { return next_point(points, time, *delay) };
            let given = points.iter().map(|point| point.0 + delay);
            let end = points.last()?.0;
            let period = end - from;
            let cycle = ((time - delay - from) / period).floor().max(0.0);
            let cycles = [(cycle - 1.0).max(0.0), cycle, cycle + 1.0, cycle + 2.0];
            let later = cycles.iter().flat_map(|cycle| {
                let inside = points.iter().filter(|point| point.0 >= *from);
                inside.map(move |point| delay + cycle * period + point.0)
            });
            // Repeating starts where the pattern ends, even if no point marks its start.
            let joins = cycles.iter().map(|cycle| delay + end + cycle * period);
            first_after(time, given.chain(later).chain(joins))
        }
        Waveform::Sffm { td, .. } | Waveform::Am { td, .. } => first_after(time, [*td]),
        Waveform::Modulated(modulation) => modulation.next_corner(time),
        Waveform::Random { points } | Waveform::External { points } => {
            next_point(points, time, 0.0)
        }
    }
}

/// The first point after `time`, of points in order.
fn next_point(points: &[(f64, f64)], time: f64, delay: f64) -> Option<f64> {
    let threshold = time + SAME_INSTANT * time.abs();
    let next = points.partition_point(|point| point.0 + delay <= threshold);
    points.get(next).map(|point| point.0 + delay)
}

fn first_after(time: f64, corners: impl IntoIterator<Item = f64>) -> Option<f64> {
    let threshold = time + SAME_INSTANT * time.abs();
    corners
        .into_iter()
        .filter(|corner| *corner > threshold && corner.is_finite())
        .min_by(f64::total_cmp)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PULSE: Waveform = Waveform::Pulse {
        v1: 1.0,
        v2: 5.0,
        td: 1.0,
        tr: 0.5,
        tf: 1.0,
        pw: 2.0,
        per: 4.0,
        np: f64::INFINITY,
    };

    fn corners(waveform: &Waveform, count: usize) -> Vec<f64> {
        let mut time = -1.0;
        std::iter::from_fn(|| {
            time = next_corner(waveform, time)?;
            Some(time)
        })
        .take(count)
        .collect()
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-12, "{actual} is not {expected}");
    }

    #[test]
    fn pulse_shape_and_repetition() {
        for (t, expected) in
            [(0.0, 1.0), (1.25, 3.0), (1.5, 5.0), (3.5, 5.0), (4.0, 3.0), (4.5, 1.0), (5.25, 3.0)]
        {
            close(value(&PULSE, t), expected);
        }
        assert_eq!(corners(&PULSE, 7), [1.0, 1.5, 3.5, 4.5, 5.0, 5.5, 7.5]);
    }

    #[test]
    fn a_square_wave_without_edges_jumps_and_never_repeats_a_corner() {
        let square = Waveform::Pulse {
            v1: 0.0,
            v2: 1.0,
            td: 0.0,
            tr: 0.0,
            tf: 0.0,
            pw: 0.1,
            per: 0.3,
            np: f64::INFINITY,
        };
        assert_eq!((value(&square, 0.0), value(&square, 0.05)), (0.0, 1.0));
        assert_eq!(value(&square, 0.2), 0.0);
        let found = corners(&square, 2000);
        assert!(found.windows(2).all(|pair| pair[1] - pair[0] > 0.09), "corners must not bunch");
        close(found[1999], 0.1 + 999.0 * 0.3);
    }

    #[test]
    fn a_pulse_that_fills_its_period_has_no_duplicate_corners() {
        let full = Waveform::Pulse {
            v1: 0.0,
            v2: 1.0,
            td: 0.1,
            tr: 0.1,
            tf: 0.1,
            pw: 0.1,
            per: 0.3,
            np: f64::INFINITY,
        };
        assert!(corners(&full, 3000).windows(2).all(|pair| pair[1] - pair[0] > 0.09));
    }

    #[test]
    fn one_shot_pulse() {
        for per in [0.0, f64::INFINITY] {
            let once = Waveform::Pulse {
                v1: 0.0,
                v2: 1.0,
                td: 1.0,
                tr: 1.0,
                tf: 1.0,
                pw: 1.0,
                per,
                np: 1.0,
            };
            assert_eq!(corners(&once, 9), [1.0, 2.0, 3.0, 4.0]);
            assert_eq!(value(&once, 1e9), 0.0);
        }
    }

    #[test]
    fn a_number_of_pulses_ends_them() {
        let two = |np| Waveform::Pulse {
            v1: 1.0,
            v2: 5.0,
            td: 1.0,
            tr: 0.5,
            tf: 1.0,
            pw: 2.0,
            per: 4.0,
            np,
        };
        assert_eq!(corners(&two(2.0), 99), [1.0, 1.5, 3.5, 4.5, 5.0, 5.5, 7.5, 8.5, 9.0]);
        assert_eq!((value(&two(2.0), 6.0), value(&two(2.0), 10.0)), (5.0, 1.0));
        // A part of a period cuts the last pulse off, as in ngspice.
        assert_eq!(corners(&two(1.5), 99), [1.0, 1.5, 3.5, 4.5, 5.0, 5.5, 7.0]);
        assert_eq!((value(&two(1.5), 6.9), value(&two(1.5), 7.1)), (5.0, 1.0));
        assert!(check(&two(0.0)).is_err());
    }

    #[test]
    fn sine_waits_then_decays() {
        let sine = Waveform::Sin { vo: 1.0, va: 2.0, freq: 1.0, td: 1.0, theta: 0.5, phase: 90.0 };
        close(value(&sine, 0.3), 3.0);
        close(value(&sine, 2.0), 1.0 + 2.0 * (-0.5f64).exp());
        assert_eq!(corners(&sine, 3), [1.0]);
    }

    #[test]
    fn exponential_rises_and_falls() {
        let exp = Waveform::Exp { v1: 1.0, v2: 3.0, td1: 1.0, tau1: 0.5, td2: 2.0, tau2: 0.25 };
        close(value(&exp, 1.0), 1.0);
        close(value(&exp, 1.5), 1.0 + 2.0 * (1.0 - (-1f64).exp()));
        close(value(&exp, 2.5), 1.0 + 2.0 * ((-2f64).exp() - (-3f64).exp()));
        assert_eq!(corners(&exp, 3), [1.0, 2.0]);
    }

    #[test]
    fn piecewise_linear_with_delay_and_step() {
        let points = vec![(0.0, 0.0), (1.0, 2.0), (1.0, 5.0), (2.0, 3.0)];
        let pwl = Waveform::Pwl { points, repeat: None, delay: 1.0 };
        for (t, expected) in [(0.0, 0.0), (1.5, 1.0), (2.0, 2.0), (2.5, 4.0), (9.0, 3.0)] {
            close(value(&pwl, t), expected);
        }
        assert_eq!(corners(&pwl, 9), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn piecewise_linear_repeats_from_the_middle() {
        let points = vec![(0.0, 0.0), (1.0, 1.0), (3.0, 5.0)];
        let pwl = Waveform::Pwl { points, repeat: Some(1.0), delay: 0.0 };
        close(value(&pwl, 4.0), 3.0);
        close(value(&pwl, 104.0), 3.0);
        assert_eq!(corners(&pwl, 5), [0.0, 1.0, 3.0, 5.0, 7.0]);
        // The start of the repeated part need not be a point.
        let points = vec![(0.0, 0.0), (3.0, 3.0)];
        let pwl = Waveform::Pwl { points, repeat: Some(1.0), delay: 0.0 };
        assert_eq!(corners(&pwl, 4), [0.0, 3.0, 5.0, 7.0]);
        close(value(&pwl, 4.0), 2.0);
    }

    #[test]
    fn frequency_modulation() {
        let (td, phases) = (0.5, [30.0, 90.0]);
        let fm = Waveform::Sffm { vo: 1.0, va: 2.0, fc: 10.0, mdi: 3.0, fs: 1.0, td, phases };
        let index = 3.0 * (0.25 * TAU + TAU / 12.0).sin();
        close(value(&fm, 0.75), 1.0 + 2.0 * (2.5 * TAU + TAU / 4.0 + index).sin());
        assert_eq!((value(&fm, 0.5), next_corner(&fm, 0.0)), (0.0, Some(0.5)));
        assert_eq!(next_corner(&fm, 0.5), None);
    }

    #[test]
    fn a_carrier_and_its_signal_can_follow_two_times() {
        let (td, phases) = (0.0, [0.0; 2]);
        let am = Waveform::Am { vo: 0.0, vmo: 2.0, vma: 1.0, fm: 1.0, fc: 10.0, td, phases };
        close(modulated(&am, 0.025, 0.25), 3.0);
        let fm = Waveform::Sffm { vo: 0.0, va: 2.0, fc: 10.0, mdi: 0.5, fs: 1.0, td, phases };
        close(modulated(&fm, 0.0, 0.25), 2.0 * 0.5_f64.sin());
        let late = Waveform::Am { vo: 0.0, vmo: 2.0, vma: 1.0, fm: 1.0, fc: 10.0, td: 1.0, phases };
        close(modulated(&late, 5.025, 0.5), 0.0);
    }

    #[test]
    fn amplitude_modulation() {
        let (td, phases) = (0.5, [90.0, 30.0]);
        let am = Waveform::Am { vo: 1.0, vmo: 2.0, vma: 0.5, fm: 1.0, fc: 10.0, td, phases };
        close(value(&am, 1.0), 1.0 + (2.0 - 0.5) * 0.5);
        assert_eq!((value(&am, 0.5), next_corner(&am, 0.0)), (0.0, Some(0.5)));
    }

    #[test]
    fn impossible_waveforms_are_rejected() {
        let exp = Waveform::Exp { v1: 0.0, v2: 1.0, td1: 0.0, tau1: 0.0, td2: 1.0, tau2: 1.0 };
        let backwards =
            Waveform::Pwl { points: vec![(1.0, 0.0), (0.5, 0.0)], repeat: None, delay: 0.0 };
        let stuck =
            Waveform::Pwl { points: vec![(0.0, 0.0), (1.0, 0.0)], repeat: Some(1.0), delay: 0.0 };
        let empty = Waveform::Pwl { points: vec![], repeat: None, delay: 0.0 };
        let pulse = Waveform::Pulse {
            v1: 0.0,
            v2: 1.0,
            td: 0.0,
            tr: -1.0,
            tf: 0.0,
            pw: 0.0,
            per: 0.0,
            np: 1.0,
        };
        for waveform in [exp, backwards, stuck, empty, pulse] {
            assert!(check(&waveform).is_err(), "{waveform:?}");
        }
        assert!(check(&PULSE).is_ok());
    }
}
