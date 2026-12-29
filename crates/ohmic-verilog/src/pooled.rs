//! What a design does with texts, lists and maps: values of SystemVerilog whose size changes while
//! the simulation runs, IEEE 1800-2017, 6.16 and 7.5 to 7.12.
//!
//! A signal has a number of 64 bits for such a value, which lies in the pool of the machine. What is
//! there never changes. An operation makes a new value with a new number, so that copies, steps that
//! are taken back, and whatever waits for a change of the signal need nothing of their own. The
//! number 0 is the empty text and the empty list.

use std::collections::HashMap;
use std::sync::Arc;

use crate::bits::Bits;
use crate::design::{ExprId, Location, Message, SignalId, Target};
use crate::elaborate::Data;
use crate::tree::Binary;

/// The bits of a number in the pool.
pub(crate) const NUMBER_WIDTH: u32 = 64;

/// The texts that a design has itself. Their numbers follow from 1 on.
#[derive(Clone, Debug, Default)]
pub(crate) struct Texts {
    list: Vec<Arc<[u8]>>,
    numbers: HashMap<Arc<[u8]>, u64>,
}

impl Texts {
    pub(crate) fn number(&self, text: &[u8]) -> Option<u64> {
        if text.is_empty() { Some(0) } else { self.numbers.get(text).copied() }
    }

    pub(crate) fn get(&self, number: u64) -> Option<&Arc<[u8]>> {
        self.list.get(usize::try_from(number.checked_sub(1)?).ok()?)
    }

    /// The number of a text, which is entered if it is new.
    pub(crate) fn enter(&mut self, text: &[u8]) -> u64 {
        if let Some(known) = self.number(text) {
            return known;
        }
        let text: Arc<[u8]> = text.into();
        self.list.push(text.clone());
        let number = self.list.len() as u64;
        self.numbers.insert(text, number);
        number
    }
}

/// An operation. Its operands are values of nodes, in the order that the comments give.
#[derive(Clone, Debug)]
pub(crate) enum Pooled {
    /// The characters of a vector without those that are zero.
    Characters,
    /// Several texts after each other.
    Join,
    /// A text, and how often it comes.
    Repeat,
    /// Whether the first of two texts comes before the other one, as -1, 0 or 1. The flag says
    /// that large and small letters are the same.
    Order(bool),
    Length,
    /// A text, and the numbers of the first and the last character.
    Between,
    Upper,
    Lower,
    /// The whole number of a base at the start of a text.
    Whole(u32),
    /// The real number at the start of a text.
    Real,
    Format(Arc<Message>),
    /// The number of elements.
    Size,
    /// Whether a map has a key.
    Has(Keys),
    /// A list of elements; where the flag is set, all elements of another list.
    List(Box<[bool]>),
    /// The value for keys without one, if the flag is set, and then keys and their values.
    Map(Keys, bool),
    /// A number of elements and the list with the first ones. The others get the value here.
    Sized(Bits),
    /// Cuts a list after so many elements.
    Limit(u32),
    /// A list, and the numbers of the first and the last element of a part.
    Slice,
    /// A list from the elements of an array, or an array from a list with as many.
    OfArray(ArrayShape),
    ToArray(ArrayShape),
    /// Whether two values of a type are the same, with everything in their lists.
    Same(Arc<Data>, Match),
    /// A list, a place and a new element.
    Insert,
    /// A list and a new last element.
    Push,
    /// A list and the number of an element, which goes.
    Remove,
    /// A map and a key, which goes.
    Forget(Keys),
    Reverse,
    /// The same elements in a random order.
    Shuffle,
    Search(Arc<Search>),
}

/// How a comparison takes unknown bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Match {
    /// `==` is unknown if they matter.
    Known,
    /// `===` takes them as values.
    Exact,
}

/// The elements of an array in the order of their indices.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ArrayShape {
    pub(crate) count: u32,
    pub(crate) width: u32,
}

/// The type of the keys of a map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keys {
    Text,
    Number { width: u32, signed: bool },
}

/// Goes through the elements of a list or a map.
#[derive(Clone, Debug)]
pub(crate) struct Search {
    pub(crate) kind: SearchKind,
    /// Where the present element and its index are.
    pub(crate) item: SignalId,
    pub(crate) index: SignalId,
    /// What counts, instead of the element itself.
    pub(crate) with: Option<ExprId>,
    pub(crate) order: Order,
    /// For a map.
    pub(crate) keys: Option<Keys>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchKind {
    /// The elements for which the value is true: all, the first or the last one.
    All,
    First,
    Last,
    /// The indices of these.
    AllIndices,
    FirstIndex,
    LastIndex,
    Least,
    Greatest,
    /// One element for each value.
    Unique,
    UniqueIndices,
    Sort {
        falls: bool,
    },
    /// Joins all values to one.
    Fold(Binary),
}

/// How values are compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    Number(bool),
    Real,
    Text,
}

/// A step from a number in the pool to something inside of what it stands for.
#[derive(Clone, Debug)]
pub(crate) struct Hop {
    pub(crate) kind: HopKind,
    pub(crate) index: ExprId,
    /// The part of the element. Its signal has no meaning.
    pub(crate) inside: Location,
    /// What the element is if there is none.
    pub(crate) missing: Bits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HopKind {
    Character,
    /// An element of an array with a fixed size while nobody makes a new one.
    Element,
    /// An element of a queue, which can get one more, up to a number of them.
    Queue(Option<u32>),
    Map(Keys),
}

/// Takes an element out of a queue.
#[derive(Clone, Debug)]
pub(crate) struct Pop {
    pub(crate) queue: ExprId,
    pub(crate) target: Target,
    pub(crate) is_front: bool,
    pub(crate) missing: Bits,
}

/// Goes from one key of a map to another one.
#[derive(Clone, Debug)]
pub(crate) struct Walk {
    pub(crate) map: ExprId,
    pub(crate) keys: Keys,
    /// The variable with the key, which `next` and `prev` begin with.
    pub(crate) from: ExprId,
    pub(crate) target: Target,
    pub(crate) step: Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    First,
    Last,
    Next,
    Previous,
}
