//! Work on another thread, without Python.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

#[path = "../src/watch.rs"]
mod watch;

use std::time::{Duration, Instant};

use ohmic_base::CancelToken;
use watch::{Stopped, watch};

fn never() -> Result<(), ()> {
    Ok(())
}

#[test]
fn results_come_back_at_once() {
    let started = Instant::now();
    for number in 0..20 {
        assert_eq!(watch(|| number, &CancelToken::default(), never), Ok(number));
    }
    // Waiting for the next look every time would take a second.
    assert!(started.elapsed() < Duration::from_millis(500), "{:?}", started.elapsed());
}

#[test]
fn a_panic_becomes_a_value() {
    let cancel = CancelToken::default();
    let found = watch(|| panic!("no {}", 5), &cancel, never);
    assert_eq!(found, Err::<(), _>(Stopped::Panicked("no 5".to_owned())));
    let found = watch(|| panic!("plain"), &cancel, never);
    assert_eq!(found, Err::<(), _>(Stopped::Panicked("plain".to_owned())));
}

#[test]
fn a_reason_to_stop_cancels_the_work_once() {
    let cancel = CancelToken::default();
    let mut looks = 0;
    let work = || {
        while cancel.check().is_ok() {
            std::thread::sleep(Duration::from_millis(1));
        }
        // Long enough for further looks.
        std::thread::sleep(Duration::from_millis(200));
    };
    let found = watch(work, &cancel, || {
        looks += 1;
        if looks == 2 { Err("enough") } else { Ok(()) }
    });
    assert_eq!((found, looks), (Err(Stopped::Asked("enough")), 2));
}
