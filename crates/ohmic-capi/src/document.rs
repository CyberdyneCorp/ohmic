//! Results that are one tree of records, with messages beside it.

use std::sync::Arc;

use crate::border::{Arena, Record, Tree};
use crate::handles::Parts;
use crate::messages::{Message, Messages};
use crate::specification::Specified;

pub(crate) struct Document<T> {
    pub(crate) tree: Tree<T>,
    pub(crate) messages: Arc<Messages>,
    pub(crate) parts: Parts,
    /// The records may point to those of this specification.
    _about: Option<Arc<Specified>>,
}

impl<T: Record> Document<T> {
    pub(crate) fn new(
        about: Option<Arc<Specified>>,
        messages: Vec<Message>,
        make: impl FnOnce(&mut Arena) -> T,
    ) -> Arc<Self> {
        Arc::new(Self {
            tree: Tree::new(make),
            messages: Arc::new(Messages::new(messages)),
            parts: Parts::default(),
            _about: about,
        })
    }
}
