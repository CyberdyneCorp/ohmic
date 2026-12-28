use super::*;

/// A history of `charge(t)` at `times`, latest first, with exact rates.
fn history(times: &[f64], charge: impl Fn(f64) -> f64, rate: impl Fn(f64) -> f64) -> History {
    let mut history = History::new(&[0.0; 2], &[0.0; 2], 1.0);
    for &time in times.iter().rev() {
        let (q, i) = (charge(time), rate(time));
        history.push(time, &[0.0, q], &mut vec![0.0, q], &mut vec![0.0, i]);
    }
    history
}

const UNEVEN: [f64; 7] = [1.0, 0.7, 0.55, 0.2, -0.1, -0.5, -0.6];

#[test]
fn constant_steps_give_the_textbook_coefficients() {
    let history = history(&[0.0, -1.0, -2.0, -3.0], |t| if t == 0.0 { 1.0 } else { 0.0 }, |_| 0.0);
    let mut formula = Formula::new(2, Vec::new());
    for (order, rate, weight) in [(1, 1.0, -1.0), (2, 1.5, -2.0), (3, 11.0 / 6.0, -3.0)] {
        formula.prepare(Integration::Gear, order, 1.0, &history);
        assert!((formula.rate - rate).abs() < 1e-14);
        assert!((formula.history[1] - weight).abs() < 1e-14);
    }
}

#[test]
fn a_formula_of_order_k_is_exact_for_degree_k_on_uneven_steps() {
    let mut formula = Formula::new(2, Vec::new());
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
fn the_equation_of_a_derivative_forgets_an_error_of_the_last_rate() {
    // A parabola, whose slopes so far are recorded with an error.
    let power = |t: f64| (t - 0.3).powi(2);
    let history = history(&UNEVEN, power, |t| 2.0 * (t - 0.3) + 5.0);
    let mut rates = Vec::new();
    for (derivatives, error) in [(vec![], 5.0), (vec![1], 0.0)] {
        let mut formula = Formula::new(2, derivatives);
        formula.prepare(Integration::Trapezoidal, 2, 1.25, &history);
        formula.rates(&[0.0, power(1.25)], &mut rates);
        assert!(((rates[1] - 1.9).abs() - error).abs() < 1e-10, "{rates:?}");
        assert!(formula.excess() >= 0.0);
    }
}

/// The rate that the next step of the trapezoidal rule starts from.
fn rate_carried_on(rates: [f64; 3]) -> f64 {
    let at = |time: f64| rates[(-time).round() as usize];
    let history = history(&[0.0, -1.0, -2.0], |_| 0.0, at);
    let mut formula = Formula::new(2, Vec::new());
    formula.prepare(Integration::Trapezoidal, 2, 1.0, &history);
    -formula.history[1]
}

#[test]
fn only_a_rate_that_swings_undamped_is_no_rate() {
    assert!(rate_carried_on([5.0, -5.0, 5.0]).abs() < 1e-12);
    // A steady current under the swing stays.
    assert!((rate_carried_on([5.1, -4.9, 5.1]) - 0.1).abs() < 1e-12);
    for real in [[5.0, 5.0, 5.0], [5.0, -5.0, -5.0], [5.0, 5.0, -5.0], [1.0, -2.0, 4.0]] {
        assert!((rate_carried_on(real) - real[0]).abs() < 1e-12, "{real:?}");
    }
}

#[test]
fn the_error_estimate_predicts_the_step_for_a_given_tolerance() {
    // The third divided difference of a t^3 is a, everywhere.
    let a = 5.0;
    let history = history(&UNEVEN, |t| a * t.powi(3), |t| 3.0 * a * t * t);
    let options = Options { abstol: 1e-3, reltol: 1e-30, ..Options::default() };
    let candidate = Candidate { time: 1.25, charge: &[0.0, a * 1.25f64.powi(3)], rate: &[0.0; 2] };
    let truncation = Truncation::new(&options, 2, candidate, &history);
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
        let truncation = Truncation::new(&options, order, candidate, &history);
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
