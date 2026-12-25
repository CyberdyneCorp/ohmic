use super::*;

const ALL: RangeInclusive<f64> = f64::NEG_INFINITY..=f64::INFINITY;

fn scale(x: &[f64]) -> Scale {
    Scale::new(x.to_vec())
}

/// All events of one direction, as scale values.
fn events(x: &[f64], y: &[f64], edge: Edge) -> Vec<f64> {
    let scale = scale(x);
    (1..)
        .map_while(|n| scale.event(y, &ALL, Occurrence { edge, count: Count::Number(n) }))
        .map(|position| position.x)
        .collect()
}

#[test]
fn a_crossing_between_the_first_two_samples_counts() {
    let (x, y) = ([0.0, 1.0, 2.0, 3.0], [-1.0, 1.0, 3.0, -1.0]);
    assert_eq!(events(&x, &y, Edge::Rise), [0.5]);
    assert_eq!(events(&x, &y, Edge::Fall), [2.75]);
    assert_eq!(events(&x, &y, Edge::Either), [0.5, 2.75]);
}

#[test]
fn reaching_a_level_and_staying_counts_once() {
    let x = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    // Up to zero, stay, and on: one rise, where zero is reached.
    assert_eq!(events(&x, &[-1.0, 0.0, 0.0, 0.0, 1.0, 1.0], Edge::Either), [1.0]);
    // Up to zero, stay, and back: a rise and a fall.
    assert_eq!(events(&x, &[-1.0, 0.0, 0.0, 0.0, -1.0, -1.0], Edge::Either), [1.0, 3.0]);
    // Down to zero and back up.
    assert_eq!(events(&x, &[1.0, 1.0, 0.0, 1.0, 1.0, 1.0], Edge::Fall), [2.0]);
    assert_eq!(events(&x, &[1.0, 1.0, 0.0, 1.0, 1.0, 1.0], Edge::Rise), [2.0]);
    // Leaving the level a waveform starts at is not an event.
    assert_eq!(events(&x, &[0.0, 0.0, 1.0, 1.0, -1.0, -1.0], Edge::Either), [3.5]);
    assert!(events(&x, &[0.0; 6], Edge::Either).is_empty());
}

#[test]
fn events_do_not_jump_between_sweeps_or_over_gaps() {
    let x = [0.0, 1.0, 2.0, 0.0, 1.0, 2.0];
    let y = [-1.0, 1.0, 1.0, -1.0, -1.0, 1.0];
    assert_eq!(events(&x, &y, Edge::Either), [0.5, 1.5]);
    let y = [-1.0, f64::NAN, 1.0, -1.0, f64::NEG_INFINITY, 1.0];
    assert_eq!(events(&x, &y, Edge::Either), [2.0]);
}

#[test]
fn last_and_range_select_events() {
    let x: Vec<f64> = (0..9).map(f64::from).collect();
    let y: Vec<f64> = (0..9).map(|i| if i % 2 == 0 { -1.0 } else { 1.0 }).collect();
    let find = |range: RangeInclusive<f64>, edge, count| {
        scale(&x).event(&y, &range, Occurrence { edge, count }).map(|position| position.x)
    };
    assert_eq!(find(ALL, Edge::Rise, Count::Last), Some(6.5));
    assert_eq!(find(ALL, Edge::Fall, Count::Last), Some(7.5));
    assert_eq!(find(0.5..=8.0, Edge::Rise, Count::Number(1)), Some(0.5));
    assert_eq!(find(0.6..=8.0, Edge::Rise, Count::Number(1)), Some(2.5));
    assert_eq!(find(0.6..=4.0, Edge::Rise, Count::Last), Some(2.5));
    assert_eq!(find(0.6..=4.0, Edge::Rise, Count::Number(2)), None);
}

#[test]
fn windows_end_between_samples() {
    // y = x on 0..=4, read from uneven samples, rising and falling.
    let up = [0.0, 0.5, 2.0, 2.25, 4.0];
    let down = [4.0, 2.25, 2.0, 0.5, 0.0];
    for x in [up, down] {
        let part = scale(&x).summarize(&x, &(1.0..=3.0)).unwrap();
        assert!((part.length - 2.0).abs() < 1e-15);
        assert!((part.integral - 4.0).abs() < 1e-15);
        assert!((part.square_integral - 26.0 / 3.0).abs() < 1e-14);
        assert_eq!(part.minimum, (1.0, 1.0));
        assert_eq!(part.maximum, (3.0, 3.0));
        let point = scale(&x).summarize(&x, &(1.0..=1.0)).unwrap();
        assert_eq!((point.length, point.minimum), (0.0, (1.0, 1.0)));
        assert_eq!(scale(&x).summarize(&x, &(4.5..=5.0)), None);
    }
}

#[test]
fn a_jump_at_one_instant_has_no_area() {
    let (x, y) = ([0.0, 1.0, 1.0, 2.0], [0.0, 0.0, 5.0, 5.0]);
    let all = scale(&x).summarize(&y, &ALL).unwrap();
    assert_eq!((all.length, all.integral, all.square_integral), (2.0, 5.0, 25.0));
    assert_eq!(scale(&x).locate(1.0).map(|at| scale(&x).value(&y, at)), Some(0.0));
    let single = scale(&[3.0]).summarize(&[7.0], &ALL).unwrap();
    assert_eq!(single.maximum, (3.0, 7.0));
}

#[test]
fn slopes_of_a_parabola_are_exact() {
    let x = [0.0, 0.3, 1.0, 1.1, 2.0];
    let falling: Vec<f64> = x.iter().rev().copied().collect();
    for x in [x.to_vec(), falling] {
        let y: Vec<f64> = x.iter().map(|x| 3.0 * x * x - x + 2.0).collect();
        let scale = scale(&x);
        for at in [0.0, 0.1, 0.3, 0.9, 1.0, 1.05, 1.9, 2.0] {
            let slope = scale.slope(&y, scale.locate(at).unwrap()).unwrap();
            assert!((slope - (6.0 * at - 1.0)).abs() < 1e-12, "{at}: {slope}");
        }
    }
}

#[test]
fn slopes_need_two_samples() {
    let single = scale(&[1.0]);
    assert_eq!(single.slope(&[1.0], single.locate(1.0).unwrap()), None);
    let pair = scale(&[1.0, 2.0]);
    assert_eq!(pair.slope(&[1.0, 5.0], pair.locate(1.5).unwrap()), Some(4.0));
    let repeated = scale(&[1.0, 2.0, 2.0]);
    assert_eq!(repeated.slope(&[1.0, 5.0, 9.0], repeated.locate(1.5).unwrap()), Some(4.0));
}
