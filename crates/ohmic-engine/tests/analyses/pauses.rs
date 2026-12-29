//! Analyses that wait, and what is new when they go on.

use std::cell::Cell;

use ohmic_base::{CancelToken, SimResult};
use ohmic_device::Circuit;
use ohmic_engine::{AfterStep, PausedTransient, Pauses, begin_transient, resume_transient};
use ohmic_results::{MemorySink, ResultSink, Run, Silent, Table, TableInfo};

use crate::devices::Wave;
use crate::net::{Net, column, tran};

const STOP: f64 = 0.1;

/// 10 kOhm and 1 uF behind a source that goes to and fro between 0 and 1 V at these times.
fn charge(corners: &[f64]) -> Circuit {
    let levels = corners.iter().enumerate().map(|(at, &time)| (time, (at / 2 % 2) as f64));
    let mut net = Net::default();
    net.voltage("v1", ["a", "0"], 0.0, Wave::Lines(levels.collect()))
        .resistor("r1", ["a", "b"], 1e4)
        .capacitor("c1", ["b", "0"], 1e-6);
    net.build()
}

/// Tells the time of the last row to whoever decides about a pause.
struct Clock<'a>(&'a mut MemorySink, std::sync::Arc<std::sync::Mutex<f64>>);

impl ResultSink for Clock<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.0.begin(info)
    }
    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        *self.1.lock().unwrap() = row[0];
        self.0.row(row)
    }
    fn end(&mut self) -> SimResult<()> {
        self.0.end()
    }
}

/// Goes on, or begins, until the first point from `from` on, with points at `times`.
fn go(
    circuit: &Circuit,
    waiting: Option<(PausedTransient, bool)>,
    times: &[f64],
    from: f64,
) -> (Table, Option<PausedTransient>) {
    let mut sink = MemorySink::default();
    let now = std::sync::Arc::default();
    let mut clock = Clock(&mut sink, std::sync::Arc::clone(&now));
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut clock, observer: &mut Silent, cancel: &cancel };
    let mut after_step =
        || if *now.lock().unwrap() >= from { AfterStep::Pause } else { AfterStep::GoOn };
    let mut pauses = Pauses { times, after_step: Some(&mut after_step), ..Pauses::default() };
    let paused = match waiting {
        Some(waiting) => resume_transient(circuit, waiting, &mut pauses, &mut run),
        None => begin_transient(circuit, &tran(1e-3, STOP), &mut pauses, &mut run),
    };
    let paused = paused.unwrap();
    (sink.into_tables().remove(0), paused)
}

#[test]
fn a_corner_that_is_new_after_a_pause_is_hit_wherever_it_paused() {
    let old = [0.0, 1e-3, 0.02, 0.021];
    let new = [0.0, 1e-3, 0.02, 0.021, 0.0366, 0.0376];
    let extra = 0.0348;
    for (times, has_changed) in [(&[0.0333][..], false), (&[], false), (&[], true)] {
        let (_, paused) = go(&charge(&old), None, times, 0.0333);
        let paused = paused.unwrap();
        assert_eq!(paused.time() == 0.0333, !times.is_empty());
        let (rest, _) = go(&charge(&new), Some((paused, has_changed)), &[extra], f64::INFINITY);
        for corner in [extra, 0.0366, 0.0376] {
            assert!(column(&rest, "time").contains(&corner), "{times:?} {has_changed}: {corner}");
        }
    }
}

/// The next corner is looked for again, and a corner that is gone leaves no trace.
#[test]
fn a_corner_that_is_gone_after_a_pause_is_not_kept() {
    let (_, paused) = go(&charge(&[0.0, 1e-3]), None, &[0.05], 0.0333);
    let (rest, _) = go(&charge(&[0.0, 1e-3]), Some((paused.unwrap(), false)), &[], f64::INFINITY);
    assert!(!column(&rest, "time").contains(&0.05));
}

/// Goes on, or begins, until a time.
fn go_until(
    circuit: &Circuit,
    waiting: Option<PausedTransient>,
    until: f64,
) -> SimResult<(Table, Option<PausedTransient>)> {
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let mut pauses = Pauses { until: Some(until), ..Pauses::default() };
    let paused = match waiting {
        Some(waiting) => resume_transient(circuit, (waiting, false), &mut pauses, &mut run),
        None => begin_transient(circuit, &tran(1e-3, STOP), &mut pauses, &mut run),
    }?;
    Ok((sink.into_tables().remove(0), paused))
}

#[test]
fn an_analysis_goes_on_until_a_time() {
    // The slices end at corners, next to them, and between them.
    let circuit = charge(&[0.0, 1e-3, 0.02, 0.021, 0.07, 0.0701]);
    let near = 0.07 * (1.0 + 1e-15);
    let mut paused = None;
    let mut last = 0.0;
    for until in [1.7e-3, 0.02, 0.0333, 0.0334, 0.07 - 1e-13, near, 0.07 + 1e-6, 0.0701] {
        let (table, waits) = go_until(&circuit, paused, until).unwrap();
        let times = column(&table, "time");
        paused = waits;
        assert_eq!(paused.as_ref().unwrap().time(), until);
        assert_eq!(times.last(), Some(&until));
        assert!(times[0] >= last && times.windows(2).all(|pair| pair[0] < pair[1]));
        last = until;
    }
    let (table, paused) = go_until(&circuit, paused, STOP).unwrap();
    assert!(paused.is_none() && column(&table, "time").last() == Some(&STOP));
}

#[test]
fn every_time_to_go_on_until_has_a_defined_result() {
    let circuit = charge(&[0.0, 1e-3]);
    let begin = || go_until(&circuit, None, 0.03).unwrap().1;
    // In the past, or now: no step.
    for until in [f64::NEG_INFINITY, -1.0, 0.0, 0.02, 0.03, 0.03 * (1.0 + 1e-15)] {
        let (table, paused) = go_until(&circuit, begin(), until).unwrap();
        assert_eq!((table.rows(), paused.unwrap().time()), (0, 0.03), "{until}");
    }
    // At the stop time or later: the end.
    for until in [STOP * (1.0 - 1e-15), STOP, 1.0, f64::INFINITY] {
        let (table, paused) = go_until(&circuit, begin(), until).unwrap();
        assert!(paused.is_none() && column(&table, "time").last() == Some(&STOP), "{until}");
    }
    let error = go_until(&circuit, begin(), f64::NAN).unwrap_err().to_string();
    assert!(error.contains("not a number"), "{error}");
}

/// At time zero there is the operating point, and nothing is lost for the first step.
#[test]
fn an_analysis_can_pause_at_its_start() {
    let circuit = charge(&[0.0, 1e-3]);
    let (whole, _) = go(&circuit, None, &[], f64::INFINITY);
    for has_changed in [false, true] {
        let (start, paused) = go_until(&circuit, None, 0.0).unwrap();
        assert_eq!((start.rows(), paused.as_ref().unwrap().time()), (1, 0.0));
        let waiting = Some((paused.unwrap(), has_changed));
        let (rest, _) = go(&circuit, waiting, &[], f64::INFINITY);
        let joined: Vec<Vec<f64>> =
            start.columns.iter().zip(rest.columns).map(|(a, b)| [&a[..], &b].concat()).collect();
        assert!(joined == whole.columns, "{has_changed}");
    }
}

#[test]
fn a_slice_can_end_before_its_time() {
    let circuit = charge(&[0.0, 1e-3]);
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut steps = 0;
    for (choice, pauses_early) in [(AfterStep::Pause, true), (AfterStep::End, false)] {
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        let mut after_step = || {
            steps += 1;
            if steps % 9 == 0 { choice } else { AfterStep::GoOn }
        };
        let mut pauses =
            Pauses { until: Some(0.05), after_step: Some(&mut after_step), ..Pauses::default() };
        let paused = begin_transient(&circuit, &tran(1e-3, STOP), &mut pauses, &mut run).unwrap();
        assert_eq!(paused.is_some(), pauses_early);
        assert!(paused.is_none_or(|paused| paused.time() < 0.05));
    }
    assert!(sink.into_tables().iter().all(|table| table.rows() == 10));
}

/// Nothing is remembered of a time that an analysis did not reach.
#[test]
fn another_time_replaces_the_last_one() {
    let circuit = charge(&[0.0, 1e-3]);
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let mut after_step = || AfterStep::Pause;
    let mut pauses =
        Pauses { until: Some(0.05), after_step: Some(&mut after_step), ..Pauses::default() };
    let paused = begin_transient(&circuit, &tran(1e-3, STOP), &mut pauses, &mut run).unwrap();
    let (first, paused) = go_until(&circuit, paused, 0.04).unwrap();
    let (rest, _) = go_until(&circuit, paused, 1.0).unwrap();
    assert_eq!(column(&first, "time").last(), Some(&0.04));
    assert!(!column(&rest, "time").contains(&0.05));
}

/// A pause at a corner, or so close to one that they count as the same, is a corner.
#[test]
fn a_pause_at_a_corner_changes_no_bit() {
    let circuit = charge(&[0.0, 1e-3, 0.02, 0.021, 0.07, 0.0701]);
    let (whole, _) = go(&circuit, None, &[], f64::INFINITY);
    let (first, paused) = go_until(&circuit, None, 0.02).unwrap();
    let (rest, _) = go_until(&circuit, paused, STOP).unwrap();
    let joined: Vec<Vec<f64>> =
        first.columns.iter().zip(rest.columns).map(|(a, b)| [&a[..], &b].concat()).collect();
    assert!(joined == whole.columns);

    let step_after = |until: f64| {
        let paused = go_until(&circuit, None, until).unwrap().1;
        let (rest, _) = go_until(&circuit, paused, STOP).unwrap();
        column(&rest, "time")[0] - until
    };
    let at_corner = step_after(0.02);
    for near in [0.02 * (1.0 - 1e-15), 0.02 * (1.0 + 1e-15)] {
        assert!((step_after(near) / at_corner - 1.0).abs() < 1e-6, "{near}");
    }
    assert!(step_after(0.05) > 5.0 * at_corner);
}

#[test]
fn pauses_between_corners_change_no_bit() {
    let circuit = charge(&[0.0, 1e-3, 0.02, 0.021, 0.07, 0.0701]);
    let (whole, _) = go(&circuit, None, &[], f64::INFINITY);
    // Every single point is a pause.
    let (first, mut paused) = go(&circuit, None, &[], 0.0);
    let mut joined = first.columns;
    let count = Cell::new(0);
    while let Some(waiting) = paused.take() {
        let (next, waits) = go(&circuit, Some((waiting, false)), &[], 0.0);
        joined.iter_mut().zip(next.columns).for_each(|(all, new)| all.extend(new));
        paused = waits;
        count.set(count.get() + 1);
    }
    assert!(count.get() > 50);
    assert!(joined == whole.columns);
}
