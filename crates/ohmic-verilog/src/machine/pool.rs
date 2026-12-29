//! Where the machine keeps texts, lists and maps. See [`crate::pooled`].

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

use super::{Event, State};
use crate::bits::Bits;
use crate::design::Design;
use crate::elaborate::Data;
use crate::sequence::Sequence;

/// The first number that no text of a design has.
const FIRST: u64 = 1 << 32;
/// How much may be new, in elements and their branches, before the machine looks what is still used.
const FEW: usize = 1 << 19;
/// How much there may be at one point of time.
const MOST: usize = 1 << 23;

/// A key and its value, in the order of the keys.
pub(super) type Entry = (Arc<[u8]>, Bits);

#[derive(Clone, Debug, Default)]
pub(super) struct Map {
    pub(super) entries: Sequence<Entry>,
    /// The value for all other keys.
    pub(super) other: Option<Bits>,
}

impl Map {
    /// Where a key is, or belongs, and whether it is there.
    pub(super) fn find(&self, key: &[u8]) -> (usize, bool) {
        let at = self.entries.position(|(known, _)| **known < *key);
        (at, self.entries.get(at).is_some_and(|(known, _)| **known == *key))
    }
}

#[derive(Clone, Debug)]
enum Value {
    Text(Arc<[u8]>),
    List(Sequence<Bits>),
    Map(Map),
}

/// The numbers are given one after the other and never again, so they need no mixing.
#[derive(Clone, Copy, Debug, Default)]
struct Plain(u64);

impl Hasher for Plain {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|byte| self.write_u64(u64::from(*byte)));
    }

    fn write_u64(&mut self, number: u64) {
        self.0 = (self.0 ^ number).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

#[derive(Clone, Debug)]
struct Kept {
    value: Value,
    /// Whether it is older than the present step, so that taking that back can need it.
    is_old: bool,
    is_used: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Pool {
    values: HashMap<u64, Kept, BuildHasherDefault<Plain>>,
    /// Equal texts have one number.
    texts: HashMap<Arc<[u8]>, u64>,
    /// The numbers since the last commit.
    new: Vec<u64>,
    given: u64,
    /// What has been made since the last look, and how much was used then.
    fresh: usize,
    used: usize,
}

impl Value {
    fn weight(&self) -> usize {
        match self {
            Self::Text(text) => 1 + text.len() / 64,
            Self::List(list) => list.len(),
            Self::Map(map) => 1 + map.entries.len(),
        }
    }
}

impl Pool {
    /// Whether it is time to look what is still used.
    pub(super) const fn is_full(&self) -> bool {
        self.fresh > FEW && self.fresh > self.used
    }

    /// Whether there is more than the machine takes.
    pub(super) const fn is_beyond(&self) -> bool {
        self.fresh + self.used > MOST
    }

    fn add(&mut self, value: Value, weight: usize) -> u64 {
        self.given += 1;
        let number = FIRST + self.given;
        self.fresh += weight + 1;
        self.values.insert(number, Kept { value, is_old: false, is_used: false });
        self.new.push(number);
        number
    }

    pub(super) fn text(&self, design: &Design, number: u64) -> Arc<[u8]> {
        if let Some(text) = design.texts.get(number) {
            return text.clone();
        }
        match self.values.get(&number) {
            Some(Kept { value: Value::Text(text), .. }) => text.clone(),
            _ => Arc::default(),
        }
    }

    pub(super) fn enter_text(&mut self, design: &Design, text: &[u8]) -> u64 {
        if let Some(number) = design.texts.number(text).or_else(|| self.texts.get(text).copied()) {
            return number;
        }
        let shared: Arc<[u8]> = text.into();
        let number = self.add(Value::Text(shared.clone()), text.len() / 64);
        self.texts.insert(shared, number);
        number
    }

    pub(super) fn list(&self, number: u64) -> Sequence<Bits> {
        match self.values.get(&number) {
            Some(Kept { value: Value::List(list), .. }) => list.clone(),
            _ => Sequence::default(),
        }
    }

    /// Enters a list, of which `weight` elements and branches are new.
    pub(super) fn enter_list(&mut self, list: Sequence<Bits>, weight: usize) -> u64 {
        if list.len() == 0 { 0 } else { self.add(Value::List(list), weight) }
    }

    pub(super) fn map(&self, number: u64) -> Map {
        match self.values.get(&number) {
            Some(Kept { value: Value::Map(map), .. }) => map.clone(),
            _ => Map::default(),
        }
    }

    pub(super) fn enter_map(&mut self, map: Map, weight: usize) -> u64 {
        let is_empty = map.entries.len() == 0 && map.other.is_none();
        if is_empty { 0 } else { self.add(Value::Map(map), weight) }
    }

    pub(super) fn size(&self, number: u64) -> usize {
        match self.values.get(&number) {
            Some(Kept { value: Value::List(list), .. }) => list.len(),
            Some(Kept { value: Value::Map(map), .. }) => map.entries.len(),
            _ => 0,
        }
    }

    /// Everything since the last commit is final.
    pub(super) fn commit(&mut self) {
        for number in self.new.drain(..) {
            if let Some(kept) = self.values.get_mut(&number) {
                kept.is_old = true;
            }
        }
    }

    /// Marks all that a value of a type leads to.
    fn mark(&mut self, data: &Data, bits: &Bits) {
        match data {
            Data::Text => {
                if let Some(kept) = self.values.get_mut(&bits.to_u64().unwrap_or(0)) {
                    kept.is_used = true;
                }
            }
            Data::List { element, .. } | Data::Map { element, .. } => {
                let Some(kept) = self.values.get_mut(&bits.to_u64().unwrap_or(0)) else { return };
                if std::mem::replace(&mut kept.is_used, true) || !element.is_pooled() {
                    return;
                }
                // The branches are shared, so this copies only a pointer.
                match kept.value.clone() {
                    Value::List(list) => list.iter().for_each(|bits| self.mark(element, bits)),
                    Value::Map(map) => {
                        map.entries.iter().for_each(|(_, bits)| self.mark(element, bits));
                        map.other.iter().for_each(|bits| self.mark(element, bits));
                    }
                    Value::Text(_) => {}
                }
            }
            Data::Array { element, .. } => {
                let width = element.width() as u32;
                (0..bits.width() / width.max(1))
                    .for_each(|at| self.mark(element, &bits.extract(at * width, width)));
            }
            Data::Record(members) => {
                for field in members.fields.iter().filter(|field| field.data.is_pooled()) {
                    self.mark(&field.data, &bits.extract(field.start, field.data.width() as u32));
                }
            }
            _ => {}
        }
    }

    /// Forgets what is not marked and what no step that is taken back can need.
    fn sweep(&mut self) {
        let mut used = 0;
        self.values.retain(|_, kept| {
            let stays = std::mem::replace(&mut kept.is_used, false) || kept.is_old;
            used += if stays { kept.value.weight() } else { 0 };
            stays
        });
        let values = &self.values;
        self.texts.retain(|_, number| values.contains_key(number));
        self.new.retain(|number| values.contains_key(number));
        (self.used, self.fresh) = (used, 0);
    }
}

impl State {
    /// Forgets what no signal leads to. No expression may be under way.
    #[cold]
    #[inline(never)]
    pub(super) fn tidy(&mut self, design: &Design, is_final: bool) {
        if is_final {
            // Nothing can come back, so old values stay only if something leads to them.
            self.pool.values.values_mut().for_each(|kept| kept.is_old = false);
        }
        let mut pool = std::mem::take(&mut self.pool);
        for (signal, data) in &design.pooled {
            let bits = self.store.whole(design.signal(*signal));
            pool.mark(data, &bits);
        }
        for (signal, bits) in self.lives.kept(design) {
            if let Some((_, data)) = design.pooled.iter().find(|(id, _)| *id == signal) {
                pool.mark(data, bits);
            }
        }
        for (data, bits) in self.letters(design) {
            pool.mark(data, bits);
        }
        // Values on their way to a signal. Only whole ones come here.
        let waiting = self.future.values().flatten().chain(&self.active).chain(&self.inactive);
        let waiting = waiting.chain(&self.reactive).chain(&self.reactive_idle);
        let writes = waiting.filter_map(|event| match event {
            Event::Write(write) => Some(write),
            Event::Late(write) => Some(&**write),
            _ => None,
        });
        let writes = writes.chain(&self.later).chain(&self.reactive_later);
        for write in writes.chain(self.held.iter().map(|held| &held.write)) {
            if let Some((_, data)) = design.pooled.iter().find(|(id, _)| *id == write.signal) {
                let mut bits = Bits::zero(design.signal(write.signal).width);
                bits.insert(write.start, &write.bits);
                pool.mark(data, &bits);
            }
        }
        pool.sweep();
        if is_final {
            pool.new.clear();
            pool.values.values_mut().for_each(|kept| kept.is_old = true);
        }
        self.pool = pool;
    }
}
