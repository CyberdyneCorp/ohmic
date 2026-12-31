//! Texts that an object hands out to C.

use std::collections::HashSet;
use std::ffi::{CStr, c_char};
use std::sync::{Arc, Mutex, PoisonError};

use crate::failure::c_text;

/// Texts that were asked for, each once. They stay at their place for as long as this lives.
///
/// Results have many names, most of which nobody reads, so they are made on request.
#[derive(Default)]
pub(crate) struct Texts(Mutex<HashSet<Arc<CStr>>>);

impl Texts {
    pub(crate) fn give(&self, text: &str) -> *const c_char {
        let text = c_text(text);
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(text) = known.get(text.as_c_str()) {
            return text.as_ptr();
        }
        let text: Arc<CStr> = text.into();
        let place = text.as_ptr();
        known.insert(text);
        place
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_stays_where_it_is() {
        let texts = Texts::default();
        let first = texts.give("v(out)");
        for number in 0..1000 {
            texts.give(&number.to_string());
        }
        assert_eq!(texts.give("v(out)"), first);
    }
}
