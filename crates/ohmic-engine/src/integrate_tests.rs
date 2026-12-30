use num_complex::Complex64;

use super::*;

/// A history of `charge(t)` at `times`, latest first, with exact rates.
fn history(times: &[f64], charge: impl Fn(f64) -> f64, rate: impl Fn(f64) -> f64) -> History {
    let mut history = History::new(&[0.0; 2], &[0.0; 2], 1.0, 6);
    for &time in times.iter().rev() {
        let (q, i) = (charge(time), rate(time));
        history.push(time, &[0.0, q], &mut vec![0.0, q], &mut vec![0.0, i]);
    }
    history
}

#[test]
fn a_history_keeps_only_the_points_that_its_methods_need() {
    let depth = |order| History::new(&[0.0], &[0.0], 1.0, order).points.len();
    assert_eq!([1, 2, 3, 6].map(depth), [3, 3, 4, 7]);

    let mut history = History::new(&[0.0], &[5.0], 1.0, 2);
    history.push(0.5, &[0.0], &mut vec![7.0], &mut vec![4.0]);
    history.deepen(1.0, 4);
    let points: Vec<_> = history.points.iter().map(|p| (p.time, p.charge[0], p.rate[0])).collect();
    let rest = [0.0, -1.0, -2.0, -3.0].map(|time| (time, 5.0, 0.0));
    assert_eq!((points[0], &points[1..]), ((0.5, 7.0, 4.0), &rest[..]));
}

const UNEVEN: [f64; 7] = [1.0, 0.7, 0.55, 0.2, -0.1, -0.5, -0.6];

#[test]
fn constant_steps_give_the_textbook_coefficients() {
    let history = history(&[0.0, -1.0, -2.0, -3.0], |t| if t == 0.0 { 1.0 } else { 0.0 }, |_| 0.0);
    let mut formula = Formula::new(2, Vec::new(), Vec::new());
    for (order, rate, weight) in [(1, 1.0, -1.0), (2, 1.5, -2.0), (3, 11.0 / 6.0, -3.0)] {
        formula.prepare(Integration::Gear, order, 1.0, &history);
        assert!((formula.rate - rate).abs() < 1e-14);
        assert!((formula.history[1] - weight).abs() < 1e-14);
    }
}

#[test]
fn a_formula_of_order_k_is_exact_for_degree_k_on_uneven_steps() {
    let mut formula = Formula::new(2, Vec::new(), Vec::new());
    let mut rates = Vec::new();
    for (method, highest) in [(Integration::Gear, 6), (Integration::Trapezoidal, 2)] {
        for order in 1..=highest {
            let power = |t: f64| (t - 0.3).powi(order as i32);
            let slope = |t: f64| f64::from(order) * (t - 0.3).powi(order as i32 - 1);
            let history = history(&UNEVEN, power, slope);
            formula.prepare(method, order, 1.25, &history);
            formula.rates(&[0.0, power(1.25)], &mut rates);
            assert!((rates[1] - slope(1.25)).abs() < 1e-10, "{method:?} {order}: {rates:?}");
        }
    }
}

#[test]
fn derivatives_and_fast_charges_forget_an_error_of_the_last_rate() {
    // A parabola, whose slopes so far are recorded with an error.
    let power = |t: f64| (t - 0.3).powi(2);
    let history = history(&UNEVEN, power, |t| 2.0 * (t - 0.3) + 5.0);
    let mut rates = Vec::new();
    for (derivatives, fast, error) in
        [(vec![], vec![], 5.0), (vec![1], vec![], 0.0), (vec![], vec![1], 0.0)]
    {
        let mut formula = Formula::new(2, derivatives, fast);
        formula.prepare(Integration::Trapezoidal, 2, 1.25, &history);
        formula.settle(1.25, &history, 5);
        formula.rates(&[0.0, power(1.25)], &mut rates);
        assert!(((rates[1] - 1.9).abs() - error).abs() < 1e-10, "{rates:?}");
        assert!(formula.excess() >= 0.0);
    }
}

#[test]
fn only_a_rate_that_swings_undamped_changes_the_method() {
    let options = Options::default();
    let method = |rates: [f64; 3]| {
        let at = |time: f64| rates[(-time).round() as usize];
        history(&[0.0, -1.0, -2.0], |_| 0.0, at).method(&options, 2)
    };
    assert_eq!(method([5.0, -5.0, 5.0]), Integration::Gear);
    assert_eq!(method([5.1, -4.9, 5.1]), Integration::Gear);
    for real in [[5.0, 5.0, 5.0], [5.0, -5.0, -5.0], [5.0, 5.0, -5.0], [1.0, -2.0, 4.0]] {
        assert_eq!(method(real), Integration::Trapezoidal, "{real:?}");
    }
    // Below the tolerance of a current it is only noise.
    assert_eq!(method([1e-13, -1e-13, 1e-13]), Integration::Trapezoidal);
}

#[test]
fn a_fast_charge_settles_at_once_and_a_slow_oscillation_keeps_its_size() {
    // The growth in one time step of the solution of `dq/dt = pole q`.
    let growth = |pole: Complex64| {
        let part = |t: f64| (pole * t).exp();
        let formula = |of: &dyn Fn(f64) -> f64, slope: &dyn Fn(f64) -> f64| {
            let history = history(&[0.0, -1.0, -2.0, -3.0], of, slope);
            let mut formula = Formula::new(2, Vec::new(), vec![1]);
            formula.prepare(Integration::Trapezoidal, 2, 1.0, &history);
            formula.settle(1.0, &history, 5);
            (formula.share() * formula.rate, formula.history[1])
        };
        let (rate, re) = formula(&|t| part(t).re, &|t| (pole * part(t)).re);
        let (_, im) = formula(&|t| part(t).im, &|t| (pole * part(t)).im);
        Complex64::new(re, im) / (pole - rate)
    };
    let swing = Complex64::new(0.0, 0.1);
    assert!((growth(swing).norm() - 1.0).abs() < 1e-5, "{}", growth(swing).norm());
    // From a state that has already settled, `q = 1`, to one a thousand times faster than a step.
    for (is_fast, swings) in [(false, true), (true, false)] {
        let history = history(&[0.0, -1.0, -2.0, -3.0], |_| 1.0, |_| -1e3);
        let mut formula = Formula::new(2, Vec::new(), if is_fast { vec![1] } else { vec![] });
        formula.prepare(Integration::Trapezoidal, 2, 1.0, &history);
        formula.settle(1.0, &history, 5);
        let next = -formula.history[1] / (formula.share() * formula.rate + 1e3);
        assert_eq!(next.abs() > 0.9, swings, "{next}");
    }
}

#[test]
fn the_error_estimate_predicts_the_step_for_a_given_tolerance() {
    // The third divided difference of a t^3 is a, everywhere.
    let a = 5.0;
    let history = history(&UNEVEN, |t| a * t.powi(3), |t| 3.0 * a * t * t);
    let options = Options { abstol: 1e-3, reltol: 1e-30, ..Options::default() };
    let candidate = Candidate { time: 1.25, charge: &[0.0, a * 1.25f64.powi(3)], rate: &[0.0; 2] };
    let truncation = Truncation::new(&options, options.method, 2, candidate, &history);
    let limit = truncation.limit();
    let expected = (7.0 * 1e-3 / (a / 12.0)).sqrt();
    assert!((limit.step / expected - 1.0).abs() < 1e-9, "{limit:?}");
    assert_eq!(limit.row, 1);
    assert!(truncation.allows(0.999 * expected) && !truncation.allows(1.001 * expected));
}

#[test]
fn both_ways_to_judge_an_error_agree_for_every_order() {
    let history = history(&UNEVEN, |t| (3.0 * t).sin(), |t| 3.0 * (3.0 * t).cos());
    let options = Options { method: Integration::Gear, ..Options::default() };
    let candidate = Candidate { time: 1.25, charge: &[0.0, 3.75f64.sin()], rate: &[0.0, 2.0] };
    for order in 1..=6 {
        let truncation = Truncation::new(&options, options.method, order, candidate, &history);
        let step = truncation.limit().step;
        assert!(step.is_finite() && truncation.allows(0.9999 * step), "{order}: {step}");
        assert!(!truncation.allows(1.0001 * step), "{order}: {step}");
    }
}

#[test]
fn extrapolation_follows_a_line_and_then_a_parabola() {
    let line = |t: f64| 3.0 * t - 1.0;
    let parabola = |t: f64| 2.0 * t * t + line(t);
    let guess = |charge: fn(f64) -> f64, smooth_points| {
        let mut x = [0.0, 9.0];
        history(&UNEVEN, charge, |_| 0.0).extrapolate(2.0, smooth_points, &mut x);
        x[1]
    };
    // Before the second smooth point there is nothing to continue.
    assert_eq!(guess(|t| 3.0 * t - 1.0, 1), 9.0);
    assert!((guess(|t| 3.0 * t - 1.0, 2) - line(2.0)).abs() < 1e-12);
    for smooth_points in [3, 7] {
        let x = guess(|t| 2.0 * t * t + 3.0 * t - 1.0, smooth_points);
        assert!((x - parabola(2.0)).abs() < 1e-12);
    }
}
