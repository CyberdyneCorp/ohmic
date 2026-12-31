//! Transient analyses beside a program.

use std::ffi::c_char;
use std::ptr::null_mut;
use std::sync::Arc;

use crate::border::{OhmicPoint, Out, list, needed_text};
use crate::failure::{guard, guard_or};
use crate::handles::{OhmicLive, OhmicResults, OhmicStop, find, free, give};
use crate::work::Watch;

/// Frees a live analysis.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_live_free(live: *mut OhmicLive) {
    guard_or((), || free(live));
}

/// Says what a source does from the first of these points on.
///
/// # Safety
///
/// `source` must be null or a text that ends with a zero byte, and `points` null or have `count` elements.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_live_drive(
    live: *mut OhmicLive,
    source: *const c_char,
    points: *const OhmicPoint,
    count: usize,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `source`.
        let source = unsafe { needed_text(source, "the name of the source") }?;
        // SAFETY: as promised for `points`.
        let points = unsafe { list(points, count, "the list of points") }?;
        let points: Vec<_> = points.iter().map(|point| (point.time, point.value)).collect();
        find(live.cast_const())?.drive(&source, &points)
    })
}

/// Changes the resistance in series with a source.
///
/// # Safety
///
/// `source` must be null or a text that ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_live_set_resistance(
    live: *mut OhmicLive,
    source: *const c_char,
    ohms: f64,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `source`.
        let source = unsafe { needed_text(source, "the name of the source") }?;
        find(live.cast_const())?.set_resistance(&source, ohms)
    })
}

/// Goes on until a time.
///
/// # Safety
///
/// `slice` must be null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_live_go_on(
    live: *mut OhmicLive,
    until: f64,
    stop: *const OhmicStop,
    slice: *mut *mut OhmicResults,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `slice`.
        let mut slice = unsafe { Out::maybe(slice, "the place for the results") }?;
        if let Some(slice) = &mut slice {
            slice.set(null_mut());
        }
        let stop = if stop.is_null() { None } else { Some(find(stop)?) };
        let results = find(live.cast_const())?.go_on(until, &Watch { stop, teller: None })?;
        if let Some(slice) = &mut slice {
            slice.set(give(Arc::new(results))?);
        }
        Ok(())
    })
}

/// The present time.
///
/// # Safety
///
/// `time` must be null or room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_live_time(live: *const OhmicLive, time: *mut f64) -> i32 {
    guard(|| {
        // SAFETY: as promised for `time`.
        let mut time = unsafe { Out::new(time, "the place for the time") }?;
        time.set(find(live)?.time()?);
        Ok(())
    })
}

/// Whether the analysis has ended.
///
/// # Safety
///
/// `ended` must be null or room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_live_has_ended(live: *const OhmicLive, ended: *mut i32) -> i32 {
    guard(|| {
        // SAFETY: as promised for `ended`.
        let mut ended = unsafe { Out::new(ended, "the place for the answer") }?;
        ended.set(i32::from(find(live)?.has_ended()?));
        Ok(())
    })
}

/// The present value of a signal.
///
/// # Safety
///
/// `signal` must be null or a text that ends with a zero byte, and `value` null or room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_live_value(
    live: *const OhmicLive,
    signal: *const c_char,
    value: *mut f64,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `signal`.
        let signal = unsafe { needed_text(signal, "the name of the signal") }?;
        // SAFETY: as promised for `value`.
        let mut value = unsafe { Out::new(value, "the place for the value") }?;
        value.set(find(live)?.value(&signal)?);
        Ok(())
    })
}
