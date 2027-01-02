//! Live analyses, and several threads at once.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod common;

use std::ptr::{null, null_mut, without_provenance_mut};
use std::thread;
use std::time::{Duration, Instant};

use common::*;
use ohmic_capi::*;

const PIN: &str = "A pin and a capacitor
Vpin pin 0   external rser=1k
C1   pin 0   1u ic=0
";

fn begin(circuit: *const OhmicCircuit, tran: &str) -> *mut OhmicLive {
    let (mut live, tran) = (null_mut(), c_text(tran));
    let place = &raw mut live;
    let status = c!(ohmic_circuit_live(circuit, tran.as_ptr(), null(), place, null_mut()));
    assert_eq!(status, OK, "{}", error());
    live
}

fn drive(live: *mut OhmicLive, source: &str, points: &[(f64, f64)]) -> i32 {
    let points: Vec<_> = points.iter().map(|&(time, value)| OhmicPoint { time, value }).collect();
    let source = c_text(source);
    c!(ohmic_live_drive(live, source.as_ptr(), points.as_ptr(), points.len()))
}

fn go_on(live: *mut OhmicLive, until: f64) -> *mut OhmicResults {
    let mut slice = null_mut();
    let status = c!(ohmic_live_go_on(live, until, null(), &raw mut slice));
    assert_eq!(status, OK, "{}", error());
    slice
}

fn value(live: *const OhmicLive, signal: &str) -> f64 {
    let (mut value, signal) = (0.0, c_text(signal));
    assert_eq!(c!(ohmic_live_value(live, signal.as_ptr(), &raw mut value)), OK, "{}", error());
    value
}

fn time(live: *const OhmicLive) -> f64 {
    let mut time = -1.0;
    assert_eq!(c!(ohmic_live_time(live, &raw mut time)), OK);
    time
}

fn has_ended(live: *const OhmicLive) -> i32 {
    let mut ended = 7;
    assert_eq!(c!(ohmic_live_has_ended(live, &raw mut ended)), OK);
    ended
}

#[test]
fn slices_follow_a_source() {
    let circuit = load(PIN);
    let live = begin(circuit, ".tran 10u 1");
    // The circuit is not needed any more.
    ohmic_circuit_free(circuit);
    assert_eq!((time(live), value(live, "v(pin)"), has_ended(live)), (0.0, 0.0, 0));
    assert_eq!(drive(live, "Vpin", &[(0.0, 0.0), (1e-6, 5.0)]), OK, "{}", error());
    let (mut times, mut levels) = (Vec::new(), Vec::new());
    for slice in 1..=5 {
        let slice = go_on(live, f64::from(slice) * 1e-3);
        times.extend(scale(table(slice)).unwrap());
        levels.extend(real(table(slice), "v(pin)").unwrap());
        ohmic_results_free(slice);
    }
    assert_eq!((time(live), levels.last().copied()), (5e-3, Some(value(live, "v(pin)"))));
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
    for (time, level) in times.iter().zip(&levels).filter(|(time, _)| **time > 1e-6) {
        // The middle of the ramp counts as the jump.
        let exact = 5.0 * (1.0 - (-(time - 0.5e-6) / 1e-3).exp());
        assert!((level - exact).abs() < 1e-3, "{level} at {time}");
    }

    // An open pin leaves the capacitor alone.
    let held = value(live, "v(pin)");
    let resistance = |ohms| c!(ohmic_live_set_resistance(live, c"vpin".as_ptr(), ohms));
    assert_eq!(resistance(f64::INFINITY), OK);
    ohmic_results_free(go_on(live, 9e-3));
    assert!((value(live, "v(pin)") - held).abs() < 1e-5);
    assert_eq!(resistance(f64::NAN), ARGUMENT);
    ohmic_live_free(live);
}

#[test]
fn the_start_and_the_end() {
    let circuit = load(&format!("{PIN}.tran 10u 2m\n"));
    let (mut live, mut start) = (null_mut(), null_mut());
    let places = (&raw mut live, &raw mut start);
    assert_eq!(c!(ohmic_circuit_live(circuit, null(), null(), places.0, places.1)), OK);
    assert_eq!(scale(table(start)).unwrap(), [0.0]);
    assert_eq!(ohmic_table_is_complete(table(start)), 0);
    ohmic_results_free(start);
    let slice = go_on(live, 1e-3);
    assert_eq!(ohmic_table_is_complete(table(slice)), 0, "the analysis goes on");
    ohmic_results_free(slice);
    // A time that has passed.
    let slice = go_on(live, 1e-3);
    assert_eq!(ohmic_table_row_count(table(slice)), 0);
    assert!(real(table(slice), "v(pin)").unwrap().is_empty());
    ohmic_results_free(slice);
    // Nobody has to look at a slice.
    assert_eq!(c!(ohmic_live_go_on(live, 1.5e-3, null(), null_mut())), OK);
    let slice = go_on(live, 5e-3);
    assert_eq!(ohmic_table_is_complete(table(slice)), 1);
    ohmic_results_free(slice);
    assert_eq!((has_ended(live), time(live), value(live, "v(pin)")), (1, 2e-3, 0.0));
    assert_eq!(c!(ohmic_live_go_on(live, 6e-3, null(), null_mut())), ARGUMENT);
    assert_eq!(error(), "the live analysis has ended");
    ohmic_live_free(live);
    ohmic_circuit_free(circuit);
}

#[test]
fn mistakes_with_a_live_analysis() {
    let circuit = load(PIN);
    let refused = |tran: &str| {
        let (mut live, tran) = (null_mut(), c_text(tran));
        let place = &raw mut live;
        let status = c!(ohmic_circuit_live(circuit, tran.as_ptr(), null(), place, null_mut()));
        assert!(live.is_null());
        (status, error())
    };
    assert_eq!(refused(".op"), (ARGUMENT, "a live analysis is one `.tran`".to_owned()));
    assert_eq!(refused("tran"), (ARGUMENT, "the netlist has no `.tran` analysis".to_owned()));
    assert_eq!(refused(".tran 1u").0, NETLIST);

    let live = begin(circuit, ".tran 10u 2m");
    assert_eq!(drive(live, "v9", &[(0.0, 1.0)]), ARGUMENT);
    assert_eq!(error(), "the netlist has no source `v9` with `external`");
    assert_eq!(drive(live, "vpin", &[(1.0, 1.0), (0.5, 1.0)]), ARGUMENT);
    assert_eq!(drive(live, "vpin", &[(f64::NAN, 1.0)]), ARGUMENT);
    assert_eq!(c!(ohmic_live_go_on(live, f64::NAN, null(), null_mut())), ARGUMENT);
    assert_eq!(c!(ohmic_live_set_resistance(live, c"vpin".as_ptr(), -1.0)), ARGUMENT);
    let mut value = 0.0;
    assert_eq!(c!(ohmic_live_value(live, c"v(q)".as_ptr(), &raw mut value)), NOT_FOUND);
    // None of this has ended it.
    assert_eq!(has_ended(live), 0);
    ohmic_live_free(live);
    assert_eq!(c!(ohmic_live_time(live, &raw mut value)), ARGUMENT);
    assert_eq!(error(), "the live analysis was freed, or never was one");
    ohmic_circuit_free(circuit);
}

/// Handles are numbers, so a thread can get one as such.
fn address<T>(handle: *mut T) -> usize {
    handle.addr()
}

#[test]
fn a_stop_handle_ends_work_in_another_thread() {
    let circuit = load(ENDLESS);
    let stop = stop_handle();
    let number = address(stop);
    let button = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        assert_eq!(ohmic_stop_request(without_provenance_mut::<OhmicStop>(number)), OK);
    });
    let options = OhmicRunOptions { stop, ..run_options() };
    let (status, results) = run_with(circuit, None, Some(options));
    button.join().unwrap();
    assert_eq!((status, &*error()), (STOPPED, "stopped by the program"));
    assert!(ohmic_table_row_count(table(results)) > 0);
    ohmic_results_free(results);

    // It stays stopped, so nothing begins.
    assert_eq!(run_with(circuit, None, Some(options)), (STOPPED, null_mut()));
    let options = OhmicLoadOptions { stop, ..load_options() };
    let (mut made, text) = (null_mut(), c_text(ENDLESS));
    let (options, place) = (&raw const options, &raw mut made);
    let status = c!(ohmic_circuit_from_text(text.as_ptr(), options, place, null_mut()));
    assert_eq!((status, made), (STOPPED, null_mut()));
    let live = begin(circuit, ".tran 1n 10");
    assert_eq!(c!(ohmic_live_go_on(live, 1.0, stop, null_mut())), STOPPED);
    assert_eq!(has_ended(live), 0, "it did not begin");
    ohmic_live_free(live);
    ohmic_stop_free(stop);
    ohmic_circuit_free(circuit);
}

#[test]
fn a_live_analysis_has_one_user() {
    let circuit = load(ENDLESS);
    let (live, stop) = (begin(circuit, ".tran 1n 10"), stop_handle());
    let numbers = (address(live), address(stop));
    let user = thread::spawn(move || {
        let live = without_provenance_mut(numbers.0);
        let stop = without_provenance_mut(numbers.1);
        c!(ohmic_live_go_on(live, 10.0, stop, null_mut()))
    });
    let begun = Instant::now();
    let mut now = 0.0;
    while c!(ohmic_live_time(live, &raw mut now)) == OK {
        assert!(begun.elapsed() < Duration::from_secs(20), "the other thread never began");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        (ohmic_error_status(), &*error()),
        (BUSY, "another thread is using the live analysis")
    );
    // The call goes on without its handle, until it is stopped.
    ohmic_live_free(live);
    assert_eq!(ohmic_stop_request(stop), OK);
    assert_eq!(user.join().unwrap(), STOPPED);
    ohmic_stop_free(stop);
    ohmic_circuit_free(circuit);
}

#[test]
fn threads_share_a_circuit_and_results() {
    let circuit =
        load("Filter\nV1 a 0 pulse(0 5 0 1u 1u 1m 2m)\nR1 a b 1k\nC1 b 0 1u\n.tran 10u 4m\n");
    let results = run(circuit, None);
    let expected = real(table(results), "v(a,b)").unwrap();
    let numbers = (address(circuit), address(results));
    let work = || {
        let results = without_provenance_mut::<OhmicResults>(numbers.1);
        let own = run(without_provenance_mut::<OhmicCircuit>(numbers.0), None);
        for _ in 0..50 {
            assert_eq!(real(table(results), "v(a,b)").unwrap(), expected);
            assert_eq!(real(table(own), "v(a,b)").unwrap(), expected);
        }
        ohmic_results_free(own);
    };
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(work);
        }
    });
    // Another thread may free them.
    let last = thread::spawn(move || {
        ohmic_results_free(without_provenance_mut(numbers.1));
        ohmic_circuit_free(without_provenance_mut(numbers.0));
    });
    last.join().unwrap();
    assert_eq!(ohmic_results_point_count(results), 0);
}

#[test]
fn each_thread_has_its_own_error() {
    let mut value = 0.0;
    assert_ne!(c!(ohmic_parse_number(c"here".as_ptr(), &raw mut value)), OK);
    let other = thread::spawn(|| (error(), ohmic_error_status()));
    assert_eq!(other.join().unwrap(), (String::new(), OK));
    assert_eq!(error(), "`here` is not a number");
}

/// Runs another analysis, and frees the circuit whose rows come here.
unsafe extern "C" fn call_ohmic(rows: *const OhmicRows, user: *mut std::ffi::c_void) -> i32 {
    // SAFETY: the test passes a pointer to a circuit that lives longer than the call.
    let circuit = unsafe { *user.cast::<*mut OhmicCircuit>() };
    if record(rows).event == 1 {
        let other = load("Load\nV1 a 0 5\nR1 a 0 1k\n.op\n");
        let results = run(other, None);
        assert_eq!(real(table(results), "v(a)").unwrap(), [5.0]);
        ohmic_results_free(results);
        ohmic_circuit_free(other);
        ohmic_circuit_free(circuit);
    }
    0
}

#[test]
fn a_function_for_rows_may_call_everything() {
    let mut circuit = load("Filter\nV1 a 0 sin(0 1 1k)\nR1 a 0 1k\n.tran 1u 10m\n");
    let rows = OhmicRowsOptions {
        function: Some(call_ohmic),
        user: (&raw mut circuit).cast(),
        ..zeroed!(OhmicRowsOptions)
    };
    let mut results = null_mut();
    let place = &raw mut results;
    let status = c!(ohmic_circuit_run_rows(circuit, null(), null(), &raw const rows, place));
    assert_eq!(status, OK, "{}", error());
    assert_eq!(ohmic_table_is_complete(table(results)), 1);
    assert!(ohmic_circuit_title(circuit).is_null(), "it was freed");
    ohmic_results_free(results);
}

/// An address that several threads may use.
#[derive(Clone, Copy)]
struct Shared(usize);

#[test]
fn several_threads_read_the_same_records() {
    written("threads.cir", "Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {r}\n.op\n.meas op i find i(v1)\n");
    let text_of = ".netlist threads.cir\n.condition r=1k,2k,3k\n.limit i max=0\n";
    let path = c_text(&written("threads.spec", text_of));
    let mut made = null_mut();
    let place = &raw mut made;
    let status = c!(ohmic_specification_from_file(path.as_ptr(), null(), place, null_mut()));
    assert_eq!(status, OK, "{}", error());
    let shared = Shared(made.expose_provenance());
    let all: Vec<_> = thread::scope(|scope| {
        let verify = move || {
            let Shared(address) = shared;
            let specification = std::ptr::with_exposed_provenance::<OhmicSpecification>(address);
            let mut verification = null_mut();
            let status =
                c!(ohmic_specification_verify(specification, null(), &raw mut verification));
            assert_eq!(status, OK, "{}", error());
            let found = record(ohmic_verification_data_of(verification));
            assert_eq!(found.points, 3);
            let json = text(found.json);
            ohmic_verification_free(verification);
            json
        };
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(verify)).collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    assert!(all.iter().all(|json| *json == all[0]));
    ohmic_specification_free(made);
}
