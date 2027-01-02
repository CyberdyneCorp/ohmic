//! Lists of errors and warnings.

use std::ffi::c_char;
use std::ptr::null;

use ohmic_base::Severity;

use crate::border::Out;
use crate::failure::{Failure, Outcome, guard, guard_or};
use crate::handles::{OhmicMessages, find, free};
use crate::messages::Message;

/// A text of a message, which the list keeps.
fn text(
    messages: *const OhmicMessages,
    index: usize,
    part: impl FnOnce(&Message) -> String,
) -> *const c_char {
    guard_or(null(), || {
        let messages = find(messages)?;
        let text = part(messages.at(index)?);
        Ok(messages.texts.give(&text))
    })
}

/// A number of a message, or 0 if there is no such message.
fn number<T: Default>(
    messages: *const OhmicMessages,
    index: usize,
    part: impl FnOnce(&Message) -> T,
) -> T {
    let read = || -> Outcome<T> { Ok(part(find(messages)?.at(index)?)) };
    guard_or(T::default(), read)
}

/// Frees a list that is not a part of results.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_free(messages: *mut OhmicMessages) {
    guard_or((), || free(messages));
}

/// How many messages there are.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_count(messages: *const OhmicMessages) -> usize {
    guard_or(0, || Ok(find(messages)?.list.len()))
}

/// Whether a message is an error or a warning.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_severity(messages: *const OhmicMessages, index: usize) -> i32 {
    number(messages, index, |message| match message.severity {
        Severity::Warning => 1,
        Severity::Error => 2,
    })
}

/// What a message is about.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_about(messages: *const OhmicMessages, index: usize) -> i32 {
    number(messages, index, |message| message.about as i32)
}

/// A code that stays the same between versions.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_code(
    messages: *const OhmicMessages,
    index: usize,
) -> *const c_char {
    text(messages, index, |message| message.code.to_owned())
}

/// The sentence itself.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_text(
    messages: *const OhmicMessages,
    index: usize,
) -> *const c_char {
    text(messages, index, |message| message.text.clone())
}

/// The file.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_path(
    messages: *const OhmicMessages,
    index: usize,
) -> *const c_char {
    text(messages, index, |message| message.path.clone())
}

/// The line, from 1.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_line(messages: *const OhmicMessages, index: usize) -> usize {
    number(messages, index, |message| message.line)
}

/// The column, from 1.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_column(messages: *const OhmicMessages, index: usize) -> usize {
    number(messages, index, |message| message.column)
}

/// How to correct it.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_help(
    messages: *const OhmicMessages,
    index: usize,
) -> *const c_char {
    text(messages, index, |message| message.help.clone().unwrap_or_default())
}

/// The place in a layout, in micrometres.
///
/// # Safety
///
/// `x` and `y` must be null or room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_messages_position(
    messages: *const OhmicMessages,
    index: usize,
    x: *mut f64,
    y: *mut f64,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `x`.
        let mut x = unsafe { Out::new(x, "the place for x") }?;
        // SAFETY: as promised for `y`.
        let mut y = unsafe { Out::new(y, "the place for y") }?;
        let position = find(messages)?.at(index)?.position;
        let position = position.ok_or_else(|| {
            Failure::not_found(format!("message {index} names no place in a layout"))
        })?;
        x.set(position[0]);
        y.set(position[1]);
        Ok(())
    })
}

/// The whole message with its place, as compilers write it.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_messages_full(
    messages: *const OhmicMessages,
    index: usize,
) -> *const c_char {
    text(messages, index, ToString::to_string)
}
