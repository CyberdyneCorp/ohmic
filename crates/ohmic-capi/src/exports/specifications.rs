//! Specifications, and what comes out for them.

use std::ffi::c_char;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use ohmic_session::verify::Selection;

use crate::border::{
    OhmicFaultsOptions, OhmicOptimizeOptions, OhmicRankOptions, OhmicSpecificationOptions,
    OhmicVerifyOptions, Out, needed_text, options as options_of, text, values,
};
use crate::circuit::{Loading, Source};
use crate::document::Document;
use crate::exports::circuit::{Places, watch};
use crate::failure::{Failure, Outcome, guard, guard_or};
use crate::handles::{
    OhmicFaultReport, OhmicMessages, OhmicRanking, OhmicSpecification, OhmicVerification, Opaque,
    Part, find, free, give,
};
use crate::records::{
    OhmicFaultReportData, OhmicRankingData, OhmicSpecificationData, OhmicVerificationData,
};
use crate::specification::{Answer, Made, Search, load};

/// # Safety
///
/// `given` must be as `ohmic_specification_options` says in the header.
unsafe fn loading(given: *const OhmicSpecificationOptions) -> Outcome<(Loading, Option<u64>)> {
    // SAFETY: as promised for the struct.
    let given = unsafe { options_of(given) }?;
    // SAFETY: as promised for this member.
    let path = unsafe { text(given.path, "`path`") }?;
    // SAFETY: as promised for this member.
    let dialect = unsafe { text(given.dialect, "`dialect`") }?;
    // SAFETY: as promised for these two members.
    let parameters = unsafe { values(given.parameters, given.parameter_count, "`parameters`") }?;
    // SAFETY: there is no function.
    let watch = unsafe { watch(None, null_mut(), given.stop) }?;
    let seed = (given.has_seed != 0).then_some(given.seed);
    Ok((Loading { path, dialect, parameters, watch }, seed))
}

fn fill(places: Places<OhmicSpecification>, (made, messages): Made) -> Outcome<()> {
    places.fill(made.map(Arc::new), messages)
}

/// # Safety
///
/// `place` must be null or room for a pointer, for as long as the answer lives.
unsafe fn place<T: Opaque>(place: *mut *mut T) -> Outcome<Out<*mut T>> {
    // SAFETY: the caller makes the same promise.
    let mut place = unsafe { Out::new(place, &format!("the place for the {}", T::NAME)) }?;
    place.set(null_mut());
    Ok(place)
}

/// Hands out results, and then says if they are not whole.
fn hand_out<T: Opaque<Held = Arc<Document<R>>>, R>(
    mut place: Out<*mut T>,
    (document, failure): Answer<R>,
) -> Outcome<()> {
    place.set(give(document)?);
    failure.map_or(Ok(()), Err)
}

/// Reads a specification from a text.
///
/// # Safety
///
/// `text` must be null or a text that ends with a zero byte, `options` null or as the header says, and the
/// others null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_specification_from_text(
    text: *const c_char,
    options: *const OhmicSpecificationOptions,
    specification: *mut *mut OhmicSpecification,
    messages: *mut *mut OhmicMessages,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for these.
        let places = unsafe { Places::new(specification, messages) }?;
        // SAFETY: as promised for `text`.
        let text = unsafe { needed_text(text, "the specification") }?;
        // SAFETY: as promised for `options`.
        let (loading, seed) = unsafe { loading(options) }?;
        fill(places, load(Source::Text(text), loading, seed))
    })
}

/// Reads a specification from a file.
///
/// # Safety
///
/// As for [`ohmic_specification_from_text`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_specification_from_file(
    path: *const c_char,
    options: *const OhmicSpecificationOptions,
    specification: *mut *mut OhmicSpecification,
    messages: *mut *mut OhmicMessages,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for these.
        let places = unsafe { Places::new(specification, messages) }?;
        // SAFETY: as promised for `path`.
        let path = unsafe { needed_text(path, "the path") }?;
        // SAFETY: as promised for `options`.
        let (loading, seed) = unsafe { loading(options) }?;
        if loading.path.is_some() {
            let message = "`path` of the options is for specifications from a text";
            return Err(Failure::argument(message));
        }
        fill(places, load(Source::File(PathBuf::from(path)), loading, seed))
    })
}

/// Frees a specification.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_specification_free(specification: *mut OhmicSpecification) {
    guard_or((), || free(specification));
}

/// What the specification asks for.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_specification_data_of(
    specification: *const OhmicSpecification,
) -> *const OhmicSpecificationData {
    guard_or(null(), || Ok(find(specification)?.tree.root()))
}

/// Runs the specification.
///
/// # Safety
///
/// `options` must be null or as the header says, and `verification` null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_specification_verify(
    specification: *const OhmicSpecification,
    options: *const OhmicVerifyOptions,
    verification: *mut *mut OhmicVerification,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `verification`.
        let place = unsafe { place(verification) }?;
        // SAFETY: as promised for `options`.
        let given = unsafe { options_of(options) }?;
        // SAFETY: as promised for these members, and the answer goes before this returns.
        let watch = unsafe { watch(given.progress, given.user, given.stop) }?;
        let selection = Selection {
            condition: given.condition.checked_sub(1),
            sample: (given.sample != 0).then_some(given.sample),
        };
        hand_out(place, find(specification)?.verify(selection, given.jobs, &watch)?)
    })
}

/// Looks for values that keep the limits.
///
/// # Safety
///
/// `options` must be null or as the header says, and `verification` null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_specification_optimize(
    specification: *const OhmicSpecification,
    options: *const OhmicOptimizeOptions,
    verification: *mut *mut OhmicVerification,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `verification`.
        let place = unsafe { place(verification) }?;
        // SAFETY: as promised for `options`.
        let given = unsafe { options_of(options) }?;
        // SAFETY: as promised for these members, and the answer goes before this returns.
        let watch = unsafe { watch(given.progress, given.user, given.stop) }?;
        let search = Search {
            simulations: (given.simulations != 0).then_some(given.simulations),
            seed: (given.has_seed != 0).then_some(given.seed),
        };
        hand_out(place, find(specification)?.optimize(&search, given.jobs, &watch)?)
    })
}

/// Tells which part matters how much.
///
/// # Safety
///
/// `options` must be null or as the header says, and `ranking` null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_specification_rank(
    specification: *const OhmicSpecification,
    options: *const OhmicRankOptions,
    ranking: *mut *mut OhmicRanking,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `ranking`.
        let place = unsafe { place(ranking) }?;
        // SAFETY: as promised for `options`.
        let given = unsafe { options_of(options) }?;
        // SAFETY: as promised for these members, and the answer goes before this returns.
        let watch = unsafe { watch(given.progress, given.user, given.stop) }?;
        hand_out(place, find(specification)?.rank(given.all != 0, given.jobs, &watch)?)
    })
}

/// Lets one part fail after the other.
///
/// # Safety
///
/// `options` must be null or as the header says, and `report` null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_specification_faults(
    specification: *const OhmicSpecification,
    options: *const OhmicFaultsOptions,
    report: *mut *mut OhmicFaultReport,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `report`.
        let place = unsafe { place(report) }?;
        // SAFETY: as promised for `options`.
        let given = unsafe { options_of(options) }?;
        // SAFETY: as promised for these members, and the answer goes before this returns.
        let watch = unsafe { watch(given.progress, given.user, given.stop) }?;
        hand_out(place, find(specification)?.faults(given.jobs, &watch)?)
    })
}

/// Frees a verification.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_verification_free(verification: *mut OhmicVerification) {
    guard_or((), || free(verification));
}

/// The data of a verification.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_verification_data_of(
    verification: *const OhmicVerification,
) -> *const OhmicVerificationData {
    guard_or(null(), || Ok(find(verification)?.tree.root()))
}

/// The warnings about a verification.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_verification_messages(
    verification: *const OhmicVerification,
) -> *const OhmicMessages {
    guard_or(null(), || {
        let found = find(verification)?;
        found.parts.give(Part::Messages, Arc::clone(&found.messages))
    })
}

/// Frees a ranking.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_ranking_free(ranking: *mut OhmicRanking) {
    guard_or((), || free(ranking));
}

/// The data of a ranking.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_ranking_data_of(ranking: *const OhmicRanking) -> *const OhmicRankingData {
    guard_or(null(), || Ok(find(ranking)?.tree.root()))
}

/// The warnings about a ranking.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_ranking_messages(ranking: *const OhmicRanking) -> *const OhmicMessages {
    guard_or(null(), || {
        let found = find(ranking)?;
        found.parts.give(Part::Messages, Arc::clone(&found.messages))
    })
}

/// Frees a fault report.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_fault_report_free(report: *mut OhmicFaultReport) {
    guard_or((), || free(report));
}

/// The data of a fault report.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_fault_report_data_of(
    report: *const OhmicFaultReport,
) -> *const OhmicFaultReportData {
    guard_or(null(), || Ok(find(report)?.tree.root()))
}

/// The warnings about a fault report.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_fault_report_messages(
    report: *const OhmicFaultReport,
) -> *const OhmicMessages {
    guard_or(null(), || {
        let found = find(report)?;
        found.parts.give(Part::Messages, Arc::clone(&found.messages))
    })
}
