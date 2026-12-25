//! Texts that models print.
//!
//! A model prints whenever it is evaluated, which is many times for each point.
//! So each distinct text is kept once, up to a limit, until the front end asks.

use std::sync::{Mutex, PoisonError};

/// Most texts that are kept. A model that prints voltages never repeats itself.
const LIMIT: usize = 50;

/// A text from a compiled model, or about one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Whether something may be wrong. Plain output of a model is not a warning.
    pub is_warning: bool,
    /// The text, which starts with the name of the element or model.
    pub text: String,
}

static MESSAGES: Mutex<Vec<Message>> = Mutex::new(Vec::new());

/// Keeps a warning, as [`note`] does.
pub(crate) fn warn(text: String) {
    push(Message { is_warning: true, text });
}

/// Keeps a text, unless it is known or there are too many.
pub(crate) fn note(text: String) {
    push(Message { is_warning: false, text });
}

fn push(message: Message) {
    let mut messages = MESSAGES.lock().unwrap_or_else(PoisonError::into_inner);
    if messages.len() > LIMIT || messages.contains(&message) {
        return;
    }
    let is_last = messages.len() == LIMIT;
    let end = || {
        let text = "more texts of compiled models are left out".to_owned();
        Message { is_warning: true, text }
    };
    messages.push(if is_last { end() } else { message });
}

/// Takes the texts that compiled models have printed since the last call, and
/// remarks about features of theirs that have no effect.
#[must_use]
pub fn take_messages() -> Vec<Message> {
    std::mem::take(&mut *MESSAGES.lock().unwrap_or_else(PoisonError::into_inner))
}
