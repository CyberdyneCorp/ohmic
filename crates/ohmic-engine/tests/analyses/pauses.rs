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
    let mut pauses = Pauses { times, after_step: &mut after_step };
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
