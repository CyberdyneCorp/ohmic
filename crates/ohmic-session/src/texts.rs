//! Netlists that are compiled again and again with changes of a script.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ohmic_circuit::{Changes, Parsed};

/// How many texts are kept. Each takes memory for all libraries of models that it includes.
const MOST_TEXTS: usize = 6;

/// What the text of one netlist says, for [`Session::parse_again`](crate::Session::parse_again).
/// Copies share it.
///
/// Statements that a script adds are part of it, so there is a text for every analysis of a loop.
#[derive(Clone, Default)]
pub struct Texts(Arc<Mutex<Vec<Known>>>);

struct Known {
    /// What counts for a text, see [`Parsed::read`].
    alteration: usize,
    replace_analyses: bool,
    sections: Vec<(String, String)>,
    statements: Vec<String>,
    /// Absent until the text is needed for the second time, as many are needed only once.
    parsed: Option<Arc<OnceLock<Parsed>>>,
}

impl Known {
    fn new(changes: &Changes) -> Self {
        Self {
            alteration: changes.alteration,
            replace_analyses: changes.replace_analyses,
            sections: changes.sections.clone(),
            statements: changes.statements.clone(),
            parsed: None,
        }
    }

    fn is_for(&self, changes: &Changes) -> bool {
        self.alteration == changes.alteration
            && self.replace_analyses == changes.replace_analyses
            && self.sections == changes.sections
            && self.statements == changes.statements
    }
}

impl Texts {
    /// The place for the text with these changes, if it was asked for before.
    pub(crate) fn with(&self, changes: &Changes) -> Option<Arc<OnceLock<Parsed>>> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = all.iter().position(|known| known.is_for(changes));
        let Some(at) = at else {
            if all.len() == MOST_TEXTS {
                all.remove(0);
            }
            all.push(Known::new(changes));
            return None;
        };
        // The one that was not used for the longest time goes first.
        all[at..].rotate_left(1);
        all.last_mut().map(|known| Arc::clone(known.parsed.get_or_insert_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_use_gets_a_place_and_old_ones_go() {
        let texts = Texts::default();
        let with = |name: &str| {
            texts.with(&Changes { statements: vec![name.to_owned()], ..Changes::default() })
        };
        assert!(with(".op").is_none());
        let place = with(".op").unwrap();
        assert!(Arc::ptr_eq(&place, &with(".op").unwrap()));
        for index in 1..MOST_TEXTS {
            assert!(with(&format!(".tran 1n {index}u")).is_none());
        }
        assert!(Arc::ptr_eq(&place, &with(".op").unwrap()));
        assert!(with(".ac dec 1 1 10").is_none());
        assert!(with(".tran 1n 1u").is_none() && with(".op").is_some());
    }
}
