use proptest::prelude::*;

use super::*;

fn linear(low: f64, high: f64, buckets: usize) -> View {
    View { low, high, buckets, scale: AxisScale::Linear }
}

/// Sorts every sample into its bucket one by one.
fn brute_force(x: &[f64], y: &[f64], view: &View) -> Vec<Bucket> {
    let place = |at: f64| if view.scale == AxisScale::Logarithmic { at.ln() } else { at };
    let mut buckets: Vec<Bucket> = Vec::new();
    let mut order: Vec<usize> = (0..x.len()).collect();
    if x.first() > x.last() {
        order.reverse();
    }
    for i in order {
        if !(view.low..=view.high).contains(&x[i]) {
            continue;
        }
        let share = (place(x[i]) - place(view.low)) / (place(view.high) - place(view.low));
        let index = ((share * view.buckets as f64) as usize).min(view.buckets - 1);
        if buckets.last().is_none_or(|bucket| bucket.index != index) {
            buckets.push(Bucket { index, samples: i..i + 1, extent: None, gap: false });
        }
        let bucket = buckets.last_mut().unwrap();
        bucket.samples = bucket.samples.start.min(i)..bucket.samples.end.max(i + 1);
        if y[i].is_finite() {
            let (min, max) = bucket.extent.unwrap_or((y[i], y[i]));
            bucket.extent = Some((min.min(y[i]), max.max(y[i])));
        } else {
            bucket.gap = true;
        }
    }
    buckets
}

#[test]
fn a_single_spike_in_a_million_samples_is_kept() {
    let n = 1_000_000;
    let x: Vec<f64> = (0..n).map(f64::from).collect();
    let mut y = vec![0.0; n as usize];
    y[777_777] = 5.0;
    y[123] = f64::NAN;
    let decimator = Decimator::new(&x, &y).unwrap();
    let trace = decimator.view(&x, &y, &linear(0.0, f64::from(n), 100)).unwrap();
    assert_eq!(trace.buckets.len(), 100);
    assert_eq!(trace.buckets[77].extent, Some((0.0, 5.0)));
    assert!(trace.buckets[0].gap && !trace.buckets[1].gap);
    assert!(trace.buckets.iter().filter(|b| b.extent == Some((0.0, 0.0))).count() == 99);
    let entries: usize = decimator.levels.iter().map(Vec::len).sum();
    assert!(entries < y.len() / 10);
}

#[test]
fn a_view_between_samples_names_its_neighbours() {
    let (x, y) = ([0.0, 1.0, 2.0], [0.0, 1.0, f64::NAN]);
    let decimator = Decimator::new(&x, &y).unwrap();
    let trace = decimator.view(&x, &y, &linear(1.2, 1.8, 10)).unwrap();
    assert_eq!(trace, Trace { buckets: vec![], samples: 2..2 });
    let trace = decimator.view(&x, &y, &linear(1.5, 2.0, 10)).unwrap();
    let last = Bucket { index: 9, samples: 2..3, extent: None, gap: true };
    assert_eq!(trace.buckets, [last]);
}

#[test]
fn logarithmic_axes_skip_values_at_or_below_zero() {
    let (x, y) = ([0.0, 1.0, 10.0, 100.0, 1000.0], [9.0, 1.0, 2.0, 3.0, 4.0]);
    let decimator = Decimator::new(&x, &y).unwrap();
    let view = View { low: 1.0, high: 1000.0, buckets: 3, scale: AxisScale::Logarithmic };
    let trace = decimator.view(&x, &y, &view).unwrap();
    let indices: Vec<usize> = trace.buckets.iter().map(|bucket| bucket.index).collect();
    assert_eq!(trace.samples, 1..5);
    assert_eq!(indices, [0, 1, 2]);
    assert!(decimator.view(&x, &y, &View { low: 0.0, ..view }).is_err());
}

#[test]
fn bad_input_is_refused() {
    let new = |x: &[f64]| Decimator::new(x, &vec![0.0; x.len()]);
    assert!(new(&[0.0, f64::NAN]).is_err());
    assert!(new(&[0.0, 1.0, 0.5]).is_err());
    assert!(new(&[0.0, 1.0, 0.0]).is_err());
    assert!(new(&[2.0, 1.0, 1.5, 0.0]).is_err());
    assert!(Decimator::new(&[0.0], &[]).is_err());
    let decimator = new(&[0.0, 1.0]).unwrap();
    for view in [linear(1.0, 1.0, 4), linear(1.0, 0.0, 4), linear(0.0, 1.0, 0)] {
        assert!(decimator.view(&[0.0, 1.0], &[0.0; 2], &view).is_err());
    }
    assert!(decimator.view(&[0.0, 1.0], &[0.0; 2], &linear(0.0, f64::INFINITY, 1)).is_err());
    assert!(decimator.view(&[0.0], &[0.0], &linear(0.0, 1.0, 4)).is_err());
}

#[test]
fn growth_must_keep_the_direction() {
    let mut decimator = Decimator::new(&[1.0, 0.5], &[0.0; 2]).unwrap();
    assert!(decimator.update(&[1.0, 0.5, 2.0], &[0.0; 3]).is_err());
    assert!(decimator.update(&[1.0], &[0.0]).is_err());
    decimator.update(&[1.0, 0.5, 0.2], &[0.0; 3]).unwrap();
    let mut empty = Decimator::new(&[], &[]).unwrap();
    assert!(empty.view(&[], &[], &linear(0.0, 1.0, 4)).unwrap().buckets.is_empty());
    empty.update(&[1.0], &[0.0]).unwrap();
}

fn samples() -> impl Strategy<Value = Vec<(f64, f64)>> {
    let step = prop_oneof![3 => 0.0..1.0f64, 1 => Just(0.0), 1 => 0.0..50.0f64];
    let value = prop_oneof![9 => -10.0..10.0f64, 1 => Just(f64::NAN), 1 => Just(f64::INFINITY)];
    prop::collection::vec((step, value), 0..2000)
}

proptest! {
    #[test]
    fn views_match_brute_force(
        samples in samples(),
        first in 0.0..1.0f64,
        ends in (0.0..1.0f64, 0.0..1.0f64),
        buckets in 1usize..200,
        falling: bool,
        logarithmic: bool,
        split in 0.0..1.0f64,
    ) {
        let mut at = first;
        let mut x = Vec::new();
        let mut y: Vec<f64> = Vec::new();
        for (step, value) in samples {
            at += step;
            x.push(at);
            y.push(value);
        }
        if falling {
            x.reverse();
        }
        let split = (x.len() as f64 * split) as usize;
        let mut decimator = Decimator::new(&x[..split], &y[..split]).unwrap();
        decimator.update(&x, &y).unwrap();

        let (a, b) = (ends.0 * at, ends.1 * at);
        let (low, high) = (a.min(b).max(1e-9), a.max(b).max(1e-6));
        let scale = if logarithmic { AxisScale::Logarithmic } else { AxisScale::Linear };
        let view = View { low, high, buckets, scale };
        let trace = decimator.view(&x, &y, &view).unwrap();
        prop_assert!(trace.buckets.len() <= buckets);
        prop_assert_eq!(&trace.buckets, &brute_force(&x, &y, &view));
        let inside = x.iter().filter(|at| (low..=high).contains(at)).count();
        prop_assert_eq!(trace.samples.len(), inside);
    }
}
