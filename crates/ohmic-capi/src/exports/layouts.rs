//! Layouts: their circuits, and how these differ from schematics.

use std::path::PathBuf;
use std::ptr::null;
use std::sync::Arc;

use ohmic_report::layout::{Input, Process};

use crate::border::{OhmicInput, OhmicLayoutOptions, list, options as options_of, text, texts};
use crate::exports::circuit::{Places, watch};
use crate::failure::{Failure, Outcome, guard, guard_or};
use crate::handles::{OhmicComparison, OhmicExtraction, OhmicMessages, Part, find, free};
use crate::layouts::{Given, Ways, compare, extract};
use crate::records::{OhmicComparisonData, OhmicExtractionData};

/// # Safety
///
/// `given` must be as `ohmic_input` says in the header. `name` is for a path that is missing.
unsafe fn input(given: *const OhmicInput, what: &str, name: &str) -> Outcome<Given> {
    if given.is_null() {
        return Err(Failure::argument(format!("{what} is null")));
    }
    // SAFETY: as promised for the struct.
    let given = unsafe { options_of(given) }?;
    // SAFETY: as promised for this member.
    let path = unsafe { text(given.path, "`path`") }?;
    // SAFETY: as promised for this member.
    let cell = unsafe { text(given.cell, "`cell`") }?;
    if given.data.is_null() && given.data_size > 0 {
        return Err(Failure::argument(format!("`data` of {what} is null")));
    }
    let content = if given.data.is_null() {
        None
    } else {
        // SAFETY: as promised for these two members.
        Some(unsafe { list(given.data.cast::<u8>(), given.data_size, "`data`") }?)
    };
    let path = match (path, &content) {
        (Some(path), _) => PathBuf::from(path),
        (None, Some(_)) => name.into(),
        (None, None) => {
            return Err(Failure::argument(format!("{what} has neither `path` nor `data`")));
        }
    };
    Ok(Given { input: Input { path, content }, cell })
}

/// # Safety
///
/// `given` must be as `ohmic_layout_options` says in the header. The answer must not outlive the call.
unsafe fn ways(given: *const OhmicLayoutOptions) -> Outcome<Ways> {
    // SAFETY: as promised for the struct.
    let given = unsafe { options_of(given) }?;
    // SAFETY: as promised for this member.
    let name = unsafe { text(given.process, "`process`") }?;
    // SAFETY: as promised for these two members.
    let joined = unsafe { texts(given.joined, given.joined_count, "`joined`") }?;
    // SAFETY: as promised for these two members.
    let choices = unsafe { texts(given.choices, given.choice_count, "`choices`") }?;
    // SAFETY: as promised for these two members.
    let rules = unsafe { texts(given.rules, given.rule_count, "`rules`") }?;
    // SAFETY: as promised for this member.
    let rules_text = unsafe { text(given.rules_text, "`rules_text`") }?;
    // SAFETY: as promised for this member.
    let dialect = unsafe { text(given.dialect, "`dialect`") }?;
    // SAFETY: as promised for these members.
    let watch = unsafe { watch(given.progress, given.user, given.stop) }?;
    let options = choices.iter().map(|choice| one_choice(choice)).collect::<Outcome<_>>()?;
    let rules = rules.into_iter().map(PathBuf::from).collect();
    // SAFETY: as promised for these two members.
    let black_boxes = unsafe { texts(given.black_boxes, given.black_box_count, "`black_boxes`") }?;
    let process = Process { name, joined, options, black_boxes };
    // SAFETY: as promised for these two members.
    let libraries = unsafe { texts(given.libraries, given.library_count, "`libraries`") }?;
    let libraries = libraries.into_iter().map(PathBuf::from).collect();
    Ok(Ways { process, rules, libraries, rules_text, dialect, flat: given.flat != 0, watch })
}

/// Reads `mim=1p0`.
fn one_choice(text: &str) -> Outcome<(String, String)> {
    let parts = text.split_once('=').filter(|(name, value)| !name.is_empty() && !value.is_empty());
    let (name, value) = parts.ok_or_else(|| {
        Failure::argument(format!("a choice is written as `name=value`, but this is `{text}`"))
    })?;
    Ok((name.to_owned(), value.to_owned()))
}

/// Compares a layout with its schematic.
///
/// # Safety
///
/// `layout`, `schematic` and `options` must be null or as the header says, and the others null or room for
/// a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_compare(
    layout: *const OhmicInput,
    schematic: *const OhmicInput,
    options: *const OhmicLayoutOptions,
    comparison: *mut *mut OhmicComparison,
    messages: *mut *mut OhmicMessages,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for these.
        let places = unsafe { Places::new(comparison, messages) }?;
        // SAFETY: as promised for `layout`.
        let layout = unsafe { input(layout, "the layout", "<layout>") }?;
        // SAFETY: as promised for `schematic`.
        let schematic = unsafe { input(schematic, "the schematic", "<schematic>") }?;
        // SAFETY: as promised for `options`, and the answer goes before this returns.
        let ways = unsafe { ways(options) }?;
        let (made, messages) = compare(layout, schematic, ways)?;
        places.fill(made, messages)
    })
}

/// Finds the circuit of a layout.
///
/// # Safety
///
/// `layout` and `options` must be null or as the header says, and the others null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_extract(
    layout: *const OhmicInput,
    options: *const OhmicLayoutOptions,
    extraction: *mut *mut OhmicExtraction,
    messages: *mut *mut OhmicMessages,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for these.
        let places = unsafe { Places::new(extraction, messages) }?;
        // SAFETY: as promised for `layout`.
        let layout = unsafe { input(layout, "the layout", "<layout>") }?;
        // SAFETY: as promised for `options`, and the answer goes before this returns.
        let ways = unsafe { ways(options) }?;
        let (made, messages) = extract(&layout, &ways)?;
        places.fill(made, messages)
    })
}

/// Frees a comparison.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_comparison_free(comparison: *mut OhmicComparison) {
    guard_or((), || free(comparison));
}

/// The data of a comparison.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_comparison_data_of(
    comparison: *const OhmicComparison,
) -> *const OhmicComparisonData {
    guard_or(null(), || Ok(find(comparison)?.tree.root()))
}

/// The warnings about a comparison.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_comparison_messages(
    comparison: *const OhmicComparison,
) -> *const OhmicMessages {
    guard_or(null(), || {
        let found = find(comparison)?;
        found.parts.give(Part::Messages, Arc::clone(&found.messages))
    })
}

/// Frees an extraction.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_extraction_free(extraction: *mut OhmicExtraction) {
    guard_or((), || free(extraction));
}

/// The data of an extraction.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_extraction_data_of(
    extraction: *const OhmicExtraction,
) -> *const OhmicExtractionData {
    guard_or(null(), || Ok(find(extraction)?.tree.root()))
}

/// The warnings about an extraction.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_extraction_messages(
    extraction: *const OhmicExtraction,
) -> *const OhmicMessages {
    guard_or(null(), || {
        let found = find(extraction)?;
        found.parts.give(Part::Messages, Arc::clone(&found.messages))
    })
}
