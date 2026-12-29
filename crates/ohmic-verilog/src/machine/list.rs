//! Dynamic arrays, queues and associative arrays, IEEE 1800-2017, 7.5 to 7.12.

use std::cmp::Ordering;
use std::ops::ControlFlow;
use std::sync::Arc;

use ohmic_veriloga::Place;

use super::State;
use super::pool::Map;
use crate::bits::Bits;
use crate::design::{Design, ExprId, Location};
use crate::elaborate::Data;
use crate::limits::TEXT;
use crate::number::INTEGER;
use crate::pooled::{
    ArrayShape, Hop, HopKind, Keys, Match, NUMBER_WIDTH, Order, Pooled, Pop, Search, SearchKind,
    Step, Walk,
};
use crate::sequence::Sequence;

/// The most elements of a list. Two lists that share their parts cost little, but can be very long.
const MOST: i64 = 1 << 22;

/// The branches that change with one element.
fn few(list: &Sequence<Bits>) -> usize {
    2 * (usize::BITS - list.len().leading_zeros()) as usize + 1
}

/// A key as bytes whose order is that of the keys.
fn key_of(bits: &Bits, signed: bool) -> Arc<[u8]> {
    let width = bits.width();
    let mut bytes: Vec<u8> = (0..width.div_ceil(8))
        .rev()
        .map(|at| bits.extract(at * 8, 8.min(width - at * 8)).to_u64().unwrap_or(0) as u8)
        .collect();
    if signed && let Some(first) = bytes.first_mut() {
        *first ^= 1 << ((width - 1) % 8);
    }
    bytes.into()
}

fn bits_of_key(key: &[u8], width: u32, signed: bool) -> Bits {
    let mut bits = Bits::zero(width);
    for (at, byte) in key.iter().rev().enumerate() {
        let (start, mut byte) = (at as u32 * 8, *byte);
        let count = 8.min(width.saturating_sub(start));
        if signed && at + 1 == key.len() {
            byte ^= 1 << ((width - 1) % 8);
        }
        if count > 0 {
            bits.insert(start, &Bits::number(count, u64::from(byte)));
        }
    }
    bits
}

impl State {
    fn number_of(&mut self, design: &Design, id: ExprId) -> u64 {
        self.eval(design, id).to_u64().unwrap_or(0)
    }

    fn signed_number(&mut self, design: &Design, id: ExprId) -> Option<i64> {
        let signed = design.expr(id).signed;
        self.eval(design, id).to_i64(signed)
    }

    /// The key that a value is, unless it has unknown bits.
    fn key(&mut self, design: &Design, bits: &Bits, keys: Keys) -> Option<Arc<[u8]>> {
        match keys {
            Keys::Text => Some(self.pool.text(design, bits.to_u64()?)),
            Keys::Number { signed, .. } => bits.is_known().then(|| key_of(bits, signed)),
        }
    }

    fn bits_of_key(&mut self, design: &Design, key: &[u8], keys: Keys) -> Bits {
        match keys {
            Keys::Text => self.new_text(design, key),
            Keys::Number { width, signed } => bits_of_key(key, width, signed),
        }
    }

    fn new_list(&mut self, list: Sequence<Bits>, weight: usize) -> Bits {
        self.work += weight as u64 / 4;
        if list.len() > MOST as usize {
            self.fail(format!("a list has at most {MOST} elements"), Place::START);
            return Bits::zero(NUMBER_WIDTH);
        }
        let number = self.pool.enter_list(list, weight);
        self.check_room();
        Bits::number(NUMBER_WIDTH, number)
    }

    fn whole_list(&mut self, values: Vec<Bits>) -> Bits {
        let count = values.len();
        self.new_list(values.into_iter().collect(), count)
    }

    fn new_map(&mut self, map: Map, weight: usize) -> Bits {
        self.work += weight as u64 / 4;
        let number = self.pool.enter_map(map, weight);
        self.check_room();
        Bits::number(NUMBER_WIDTH, number)
    }

    fn check_room(&mut self) {
        if self.pool.is_beyond() {
            let message = "the texts, lists and maps of the module take too much memory";
            self.fail(message, Place::START);
        }
    }

    /// The value of an operation with texts, lists or maps.
    #[inline(never)]
    pub(super) fn pooled(
        &mut self,
        design: &Design,
        op: &Pooled,
        operands: &[ExprId],
        width: u32,
    ) -> Bits {
        let bits = self.pooled_value(design, op, operands);
        if bits.width() == width { bits } else { bits.resized(width, false) }
    }

    fn pooled_value(&mut self, design: &Design, op: &Pooled, operands: &[ExprId]) -> Bits {
        if let Some(found) = self.with_texts(design, op, operands) {
            return found;
        }
        let Some((first, rest)) = operands.split_first() else {
            return match op {
                Pooled::List(_) | Pooled::Map(..) => Bits::zero(NUMBER_WIDTH),
                _ => Bits::zero(1),
            };
        };
        match op {
            Pooled::List(spreads) => self.gathered(design, operands, spreads),
            Pooled::Map(keys, has_other) => self.new_entries(design, operands, *keys, *has_other),
            Pooled::OfArray(ArrayShape { count, width }) => {
                let bits = self.eval(design, *first);
                self.whole_list((0..*count).map(|at| bits.extract(at * width, *width)).collect())
            }
            Pooled::Sized(missing) => self.sized(design, (*first, rest.first()), missing),
            Pooled::Same(data, mode) => {
                let a = self.eval(design, *first);
                let b = rest.first().map_or_else(|| a.clone(), |id| self.eval(design, *id));
                Bits::truth(self.is_same(data, (&a, &b), *mode))
            }
            Pooled::Has(keys) => {
                let key = rest.first().map(|key| self.eval(design, *key));
                let map = self.number_of(design, *first);
                let key = key.and_then(|key| self.key(design, &key, *keys));
                let has = key.is_some_and(|key| self.pool.map(map).find(&key).1);
                Bits::number(INTEGER, u64::from(has))
            }
            Pooled::Forget(keys) => {
                let key = rest.first().map(|key| self.eval(design, *key));
                let number = self.number_of(design, *first);
                let mut map = self.pool.map(number);
                match key.and_then(|key| self.key(design, &key, *keys)).map(|key| map.find(&key)) {
                    Some((at, true)) => {
                        map.entries = map.entries.without(at, at + 1);
                        self.new_map(map, 40)
                    }
                    _ => Bits::number(NUMBER_WIDTH, number),
                }
            }
            Pooled::Size => {
                let number = self.number_of(design, *first);
                Bits::number(INTEGER, self.pool.size(number) as u64)
            }
            Pooled::Search(search) => {
                let number = self.number_of(design, *first);
                self.search(design, number, search)
            }
            _ => self.with_list(design, op, *first, rest),
        }
    }

    /// The operations that make another list from one.
    fn with_list(&mut self, design: &Design, op: &Pooled, id: ExprId, rest: &[ExprId]) -> Bits {
        // An argument can change the list itself, as in `q.push_back(q.pop_front())`.
        let values = [0, 1].map(|at| rest.get(at).map(|id| self.eval(design, *id)));
        let place = |at: usize| {
            let is_signed = rest.get(at).is_some_and(|id| design.expr(*id).signed);
            values[at].as_ref().and_then(|bits| bits.to_i64(is_signed))
        };
        let number = self.number_of(design, id);
        let list = self.pool.list(number);
        let same = Bits::number(NUMBER_WIDTH, number);
        let (length, weight) = (list.len() as i64, few(&list));
        match op {
            Pooled::Limit(most) if list.len() > *most as usize => {
                self.new_list(list.part(0, *most as usize), weight)
            }
            Pooled::Slice => match (place(0), place(1)) {
                (Some(from), Some(to)) => {
                    let (from, to) = (from.max(0), to.min(length - 1));
                    if from > to {
                        return Bits::zero(NUMBER_WIDTH);
                    }
                    self.new_list(list.part(from as usize, to as usize + 1), weight)
                }
                _ => Bits::zero(NUMBER_WIDTH),
            },
            Pooled::ToArray(ArrayShape { count, width }) => {
                if list.len() != *count as usize {
                    let message = format!(
                        "an array of {count} elements gets a list with {} elements",
                        list.len()
                    );
                    self.fail(message, Place::START);
                }
                let mut bits = Bits::zero(count * width);
                let pairs = list.iter().take(*count as usize).enumerate();
                pairs.for_each(|(at, part)| bits.insert(at as u32 * width, part));
                bits
            }
            Pooled::Insert => {
                let Some(value) = values[1].clone() else { return same };
                match place(0) {
                    Some(at) if (0..=length).contains(&at) => {
                        self.new_list(list.inserted(at as usize, value), weight)
                    }
                    _ => same,
                }
            }
            Pooled::Push => {
                let Some(value) = values[0].clone() else { return same };
                self.new_list(list.inserted(list.len(), value), weight)
            }
            Pooled::Remove => match place(0) {
                Some(at) if (0..length).contains(&at) => {
                    self.new_list(list.without(at as usize, at as usize + 1), weight)
                }
                _ => same,
            },
            Pooled::Reverse => {
                let mut values: Vec<Bits> = list.iter().cloned().collect();
                values.reverse();
                self.whole_list(values)
            }
            Pooled::Shuffle => {
                let mut values: Vec<Bits> = list.iter().cloned().collect();
                for last in (1..values.len()).rev() {
                    let other = self.roll(last as u64 + 1) as usize;
                    values.swap(last, other);
                }
                self.whole_list(values)
            }
            _ => same,
        }
    }

    fn gathered(&mut self, design: &Design, parts: &[ExprId], spreads: &[bool]) -> Bits {
        // `{list, a}` is the usual way to grow a list, and shares what is there.
        let mut list = Sequence::default();
        let mut weight = 0;
        for (id, spreads) in parts.iter().zip(spreads) {
            let bits = self.eval(design, *id);
            if *spreads {
                let other = self.pool.list(bits.to_u64().unwrap_or(0));
                list = if list.len() == 0 { other } else { list.followed_by(&other) };
            } else {
                list = list.inserted(list.len(), bits);
            }
            weight += few(&list);
        }
        self.new_list(list, weight)
    }

    fn new_entries(
        &mut self,
        design: &Design,
        mut operands: &[ExprId],
        keys: Keys,
        has_other: bool,
    ) -> Bits {
        let mut map = Map::default();
        if has_other && let [other, rest @ ..] = operands {
            map.other = Some(self.eval(design, *other));
            operands = rest;
        }
        for [key, value] in operands.as_chunks().0 {
            let (key, value) = (self.eval(design, *key), self.eval(design, *value));
            if let Some(key) = self.key(design, &key, keys) {
                map = Self::with_entry(map, key, value);
            }
        }
        let weight = operands.len() * 8 + 1;
        self.new_map(map, weight)
    }

    fn with_entry(mut map: Map, key: Arc<[u8]>, value: Bits) -> Map {
        let (at, is_there) = map.find(&key);
        map.entries = if is_there {
            map.entries.with(at, (key, value))
        } else {
            map.entries.inserted(at, (key, value))
        };
        map
    }

    /// `new[count](first)`
    fn sized(
        &mut self,
        design: &Design,
        (count, first): (ExprId, Option<&ExprId>),
        missing: &Bits,
    ) -> Bits {
        let count = self.signed_number(design, count);
        let Some(count) = count.filter(|count| (0..=MOST).contains(count)) else {
            let message = format!("a list has 0 to {MOST} elements");
            self.fail(message, Place::START);
            return Bits::zero(NUMBER_WIDTH);
        };
        let old = first.map_or(0, |first| self.number_of(design, *first));
        let old = self.pool.list(old);
        self.work += count as u64;
        let values = (0..count as usize).map(|at| old.get(at).unwrap_or(missing).clone());
        self.whole_list(values.collect())
    }

    /// Whether two values of a type are the same, if the known bits tell.
    fn is_same(&self, data: &Data, (a, b): (&Bits, &Bits), mode: Match) -> Option<bool> {
        // A number stands for one value, and a text has one number.
        if mode == Match::Exact && a == b {
            return Some(true);
        }
        let number = |bits: &Bits| bits.to_u64().unwrap_or(0);
        match data {
            Data::Text => Some(a == b),
            Data::Real => Some(a.to_real() == b.to_real()),
            Data::List { element, .. } => {
                let (a, b) = (self.pool.list(number(a)), self.pool.list(number(b)));
                let has_size = a.len() == b.len();
                let pairs = a.iter().zip(b.iter());
                every(has_size, pairs.map(|pair| self.is_same(element, pair, mode)))
            }
            Data::Map { element, .. } => {
                let (a, b) = (self.pool.map(number(a)).entries, self.pool.map(number(b)).entries);
                let has_keys =
                    a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| a.0 == b.0);
                let pairs = a.iter().zip(b.iter());
                every(has_keys, pairs.map(|(a, b)| self.is_same(element, (&a.1, &b.1), mode)))
            }
            Data::Array { element, .. } if element.is_pooled() => {
                let width = element.width() as u32;
                let part = |bits: &Bits, at: u32| bits.extract(at * width, width);
                let places = 0..a.width() / width.max(1);
                let pairs = places.map(|at| (part(a, at), part(b, at)));
                every(true, pairs.map(|(a, b)| self.is_same(element, (&a, &b), mode)))
            }
            Data::Record(members) if data.is_pooled() => {
                let fields = members.fields.iter().map(|field| {
                    let part = |bits: &Bits| bits.extract(field.start, field.data.width() as u32);
                    self.is_same(&field.data, (&part(a), &part(b)), mode)
                });
                every(true, fields)
            }
            _ if mode == Match::Exact => Some(false),
            _ => a.equals(b),
        }
    }

    /// The elements of a list or map with their indices.
    fn items(&mut self, design: &Design, number: u64, keys: Option<Keys>) -> Vec<(Bits, Bits)> {
        let Some(keys) = keys else {
            let list = self.pool.list(number);
            let index = |at: usize| Bits::number(INTEGER, at as u64);
            return list.iter().enumerate().map(|(at, bits)| (index(at), bits.clone())).collect();
        };
        let map = self.pool.map(number);
        let pairs = map.entries.iter();
        pairs.map(|(key, bits)| (self.bits_of_key(design, key, keys), bits.clone())).collect()
    }

    fn search(&mut self, design: &Design, number: u64, search: &Search) -> Bits {
        let items = self.items(design, number, search.keys);
        let (item, index) = (design.signal(search.item), design.signal(search.index));
        let outer = (self.store.whole(item), self.store.whole(index));
        let mut found: Vec<(Bits, Bits, Bits)> = Vec::with_capacity(items.len());
        for (key, element) in items {
            let value = match search.with {
                Some(with) => {
                    self.store.write(item, 0, &element);
                    self.store.write(index, 0, &key);
                    self.eval(design, with)
                }
                None => element.clone(),
            };
            self.count(design, 1, Place::START);
            if self.fault.is_some() {
                break;
            }
            found.push((key, element, value));
        }
        self.store.write(item, 0, &outer.0);
        self.store.write(index, 0, &outer.1);
        self.chosen(design, found, search)
    }

    /// What a search makes of the indices, elements and values that it has found.
    fn chosen(
        &mut self,
        design: &Design,
        mut found: Vec<(Bits, Bits, Bits)>,
        search: &Search,
    ) -> Bits {
        let is_true = |found: &(Bits, Bits, Bits)| found.2.is_true() == Some(true);
        match search.kind {
            SearchKind::Fold(operator) => return self.fold(found, operator, search.order),
            SearchKind::All | SearchKind::AllIndices => found.retain(is_true),
            SearchKind::First | SearchKind::FirstIndex => {
                found = found.into_iter().find(is_true).into_iter().collect();
            }
            SearchKind::Last | SearchKind::LastIndex => {
                found = found.into_iter().rev().find(is_true).into_iter().collect();
            }
            SearchKind::Least | SearchKind::Greatest | SearchKind::Sort { .. } => {
                let texts: Vec<Arc<[u8]>> = match search.order {
                    Order::Text => {
                        let number = |bits: &Bits| bits.to_u64().unwrap_or(0);
                        found.iter().map(|(.., v)| self.pool.text(design, number(v))).collect()
                    }
                    _ => Vec::new(),
                };
                let mut places: Vec<usize> = (0..found.len()).collect();
                let compare = |a: &usize, b: &usize| match search.order {
                    Order::Text => texts[*a].cmp(&texts[*b]),
                    Order::Real => found[*a].2.to_real().total_cmp(&found[*b].2.to_real()),
                    Order::Number(signed) => ordered(&found[*a].2, &found[*b].2, signed),
                };
                self.work += places.len() as u64 * 8;
                places.sort_by(compare);
                match search.kind {
                    SearchKind::Least => places.truncate(1),
                    SearchKind::Greatest => {
                        // Of equal ones the first counts.
                        let last = places.last().copied();
                        let first = last.and_then(|last| {
                            places.iter().find(|at| compare(at, &last) == Ordering::Equal).copied()
                        });
                        places = first.into_iter().collect();
                    }
                    SearchKind::Sort { falls: true } => {
                        places.sort_by(|a, b| compare(b, a));
                    }
                    _ => {}
                }
                found = places.into_iter().map(|at| found[at].clone()).collect();
            }
            SearchKind::Unique | SearchKind::UniqueIndices => {
                let mut known = std::collections::HashSet::new();
                self.work += found.len() as u64;
                found.retain(|(.., value)| {
                    let limbs: Vec<_> = value.iter().map(|l| (l.value, l.unknown)).collect();
                    known.insert(limbs)
                });
            }
        }
        let wants_index = matches!(
            search.kind,
            SearchKind::AllIndices
                | SearchKind::FirstIndex
                | SearchKind::LastIndex
                | SearchKind::UniqueIndices
        );
        let values = found.into_iter().map(|(key, item, _)| if wants_index { key } else { item });
        self.whole_list(values.collect())
    }

    /// Joins values with an operator. Without any the result is 0.
    fn fold(
        &mut self,
        found: Vec<(Bits, Bits, Bits)>,
        operator: crate::tree::Binary,
        order: Order,
    ) -> Bits {
        use crate::tree::Binary;
        let mut values = found.into_iter().map(|(.., value)| value);
        let Some(first) = values.next() else { return Bits::zero(1) };
        if order == Order::Real {
            let value = values.fold(first.to_real(), |all, value| match operator {
                Binary::Multiply => all * value.to_real(),
                _ => all + value.to_real(),
            });
            return Bits::real(value);
        }
        values.fold(first, |all, value| crate::operate::binary(operator, all, &value, false, false))
    }

    /// The element that a hop with this index leads to.
    fn element(&mut self, design: &Design, number: u64, hop: &Hop, index: &Bits) -> Option<Bits> {
        if let HopKind::Map(keys) = hop.kind {
            let key = self.key(design, index, keys)?;
            let map = self.pool.map(number);
            return match map.find(&key) {
                (at, true) => map.entries.get(at).map(|(_, bits)| bits.clone()),
                _ => map.other,
            };
        }
        let at = usize::try_from(index.to_i64(design.expr(hop.index).signed)?).ok()?;
        if hop.kind == HopKind::Character {
            let code = self.pool.text(design, number).get(at).copied();
            return code.map(|code| Bits::number(8, u64::from(code)));
        }
        self.pool.list(number).get(at).cloned()
    }

    /// Reads something behind a number in the pool.
    #[inline(never)]
    pub(super) fn read_beyond(&mut self, design: &Design, location: &Location) -> Bits {
        // An index can change the list, as in `q[q.pop_front()]`, and comes first.
        let mut index = self.first_index(design, &location.hops);
        let mut number = match self.place(design, location) {
            Some((start, _)) => {
                let bits = self.store.read(design.signal(location.signal), start, NUMBER_WIDTH);
                bits.to_u64().unwrap_or(0)
            }
            None => 0,
        };
        let mut found = Bits::unknown(location.width);
        for (at, hop) in location.hops.iter().enumerate() {
            let element = self.element(design, number, hop, &index);
            let element = element.unwrap_or_else(|| hop.missing.clone());
            found = Bits::unknown(hop.inside.width);
            let place = self.place(design, &hop.inside);
            if let Some((start, before, width)) =
                place.and_then(|place| Self::visible(&hop.inside, place))
            {
                found.insert(before, &element.extract(start, width));
            }
            number = found.to_u64().unwrap_or(0);
            index = self.first_index(design, &location.hops[at + 1..]);
        }
        found
    }

    fn first_index(&mut self, design: &Design, hops: &[Hop]) -> Bits {
        hops.first().map_or_else(|| Bits::zero(1), |hop| self.eval(design, hop.index))
    }

    /// The number of what comes from a value by a change behind some hops, if anything changes.
    fn changed(
        &mut self,
        design: &Design,
        (number, index): (u64, &Bits),
        hops: &[Hop],
        value: &Bits,
    ) -> Option<Bits> {
        let (hop, rest) = hops.split_first()?;
        let place = self.place(design, &hop.inside);
        let (start, before, width) = place.and_then(|place| Self::visible(&hop.inside, place))?;
        let edit = |state: &mut Self, mut element: Bits| {
            let part = if rest.is_empty() {
                value.extract(before, width)
            } else {
                let inner = element.extract(start, width).to_u64().unwrap_or(0);
                let index = state.first_index(design, rest);
                state.changed(design, (inner, &index), rest, value)?
            };
            element.insert(start, &part);
            Some(element)
        };
        if let HopKind::Map(keys) = hop.kind {
            let key = self.key(design, index, keys)?;
            let map = self.pool.map(number);
            let old = match map.find(&key) {
                (at, true) => map.entries.get(at).map(|(_, bits)| bits.clone()),
                _ => map.other.clone(),
            };
            let element = edit(self, old.unwrap_or_else(|| hop.missing.clone()))?;
            let weight = 2 * (usize::BITS - map.entries.len().leading_zeros()) as usize + 2;
            return Some(self.new_map(Self::with_entry(map, key, element), weight));
        }
        let at = usize::try_from(index.to_i64(design.expr(hop.index).signed)?).ok()?;
        if hop.kind == HopKind::Character {
            let mut text = self.pool.text(design, number).to_vec();
            let code = edit(self, Bits::number(8, u64::from(*text.get(at)?)))?.to_u64()? as u8;
            if code == 0 {
                return None;
            }
            text[at] = code;
            return Some(self.new_text(design, &text));
        }
        let list = self.pool.list(number);
        let weight = few(&list);
        let grows =
            matches!(hop.kind, HopKind::Queue(most) if most.is_none_or(|most| at < most as usize));
        let list = match list.get(at).cloned() {
            Some(old) => list.with(at, edit(self, old)?),
            None if grows && at == list.len() => {
                list.inserted(at, edit(self, hop.missing.clone())?)
            }
            None => return None,
        };
        Some(self.new_list(list, weight))
    }

    /// Writes to something behind a number in the pool.
    #[inline(never)]
    pub(super) fn write_beyond(&mut self, design: &Design, location: &Location, value: &Bits) {
        let index = self.first_index(design, &location.hops);
        let Some((start, _)) = self.place(design, location) else { return };
        let bits = self.store.read(design.signal(location.signal), start, NUMBER_WIDTH);
        let number = bits.to_u64().unwrap_or(0);
        if let Some(bits) = self.changed(design, (number, &index), &location.hops, value) {
            self.write(design, location.signal, start, &bits);
        }
    }

    pub(super) fn pop(&mut self, design: &Design, pop: &Pop) -> Bits {
        let number = self.number_of(design, pop.queue);
        let list = self.pool.list(number);
        let Some(last) = list.len().checked_sub(1) else { return pop.missing.clone() };
        let at = if pop.is_front { 0 } else { last };
        let weight = few(&list);
        let rest = self.new_list(list.without(at, at + 1), weight);
        self.assign(design, &pop.target, &rest);
        list.get(at).cloned().unwrap_or_else(|| pop.missing.clone())
    }

    pub(super) fn walk(&mut self, design: &Design, walk: &Walk) -> bool {
        let number = self.number_of(design, walk.map);
        let from = self.eval(design, walk.from);
        let entries = self.pool.map(number);
        let at = match walk.step {
            Step::First => Some(0),
            Step::Last => entries.entries.len().checked_sub(1),
            step => match self.key(design, &from, walk.keys).map(|key| entries.find(&key)) {
                Some((at, is_there)) if step == Step::Next => Some(at + usize::from(is_there)),
                Some((at, _)) => at.checked_sub(1),
                None => None,
            },
        };
        let Some((key, _)) = at.and_then(|at| entries.entries.get(at)) else { return false };
        let bits = self.bits_of_key(design, key, walk.keys);
        self.assign(design, &walk.target, &bits);
        true
    }

    /// A value as `%p` shows it: a pattern that gives this value.
    pub(super) fn as_pattern(&mut self, design: &Design, data: &Data, bits: &Bits) -> String {
        let number = bits.to_u64().unwrap_or(0);
        let mut parts = Vec::new();
        match data {
            Data::Text => {
                return format!("\"{}\"", Self::readable(&self.pool.text(design, number)));
            }
            Data::List { element, .. } => {
                for bits in self.pool.list(number).iter() {
                    parts.push(self.as_pattern(design, element, bits));
                    if !self.shows(parts.last()) {
                        break;
                    }
                }
            }
            Data::Map { key: kind, element } => {
                let map = self.pool.map(number);
                for (key, bits) in map.entries.iter() {
                    let key = self.bits_of_key(design, key, kind.keys());
                    let key = self.as_pattern(design, kind, &key);
                    parts.push(format!("{key}:{}", self.as_pattern(design, element, bits)));
                    if !self.shows(parts.last()) {
                        break;
                    }
                }
            }
            Data::Array { extent, element } => {
                let width = element.width() as u32;
                for at in 0..extent.count() as u32 {
                    let part = bits.extract(at * width, width);
                    parts.push(self.as_pattern(design, element, &part));
                    if !self.shows(parts.last()) {
                        break;
                    }
                }
            }
            Data::Record(members) if !members.is_union => {
                for field in &members.fields {
                    let part = bits.extract(field.start, field.data.width() as u32);
                    let part = self.as_pattern(design, &field.data, &part);
                    parts.push(format!("{}:{part}", field.name));
                }
            }
            Data::Enum(names) => {
                let name = names.members.iter().find(|(_, value)| value == bits);
                if let Some((name, _)) = name {
                    return name.to_string();
                }
                return super::format::plain(bits, names.base.signed());
            }
            Data::Real => return super::format::plain_real(bits.to_real()),
            _ => return super::format::plain(bits, data.signed()),
        }
        format!("'{{{}}}", parts.join(", "))
    }

    /// Counts a part of a long text.
    fn shows(&mut self, part: Option<&String>) -> bool {
        self.work += 1;
        self.written += part.map_or(0, String::len);
        self.written <= TEXT
    }
}

/// Whether all parts are the same: one that differs decides, also beside unknown ones.
fn every(has_shape: bool, mut parts: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let both = |all: Option<bool>, part| match part {
        Some(false) => ControlFlow::Break(()),
        Some(true) => ControlFlow::Continue(all),
        None => ControlFlow::Continue(None),
    };
    if !has_shape {
        return Some(false);
    }
    match parts.try_fold(Some(true), both) {
        ControlFlow::Continue(all) => all,
        ControlFlow::Break(()) => Some(false),
    }
}

/// The order of two values. Unknown ones come last.
fn ordered(a: &Bits, b: &Bits, signed: bool) -> Ordering {
    match (a.is_known(), b.is_known()) {
        (true, true) => a.compare(b, signed),
        (a, b) => b.cmp(&a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_order_of_their_values() {
        for width in [5_u32, 8, 13, 32] {
            let all = [-9_i64, -1, 0, 3, 12];
            let bits = all.map(|value| Bits::number(64, value as u64).resized(width, true));
            let keys = bits.clone().map(|bits| key_of(&bits, true));
            assert!(keys.windows(2).all(|pair| pair[0] < pair[1]), "{width}");
            for (key, bits) in keys.iter().zip(&bits) {
                assert_eq!(bits_of_key(key, width, true), *bits);
            }
        }
        assert_eq!(
            bits_of_key(&key_of(&Bits::number(9, 300), false), 9, false).to_u64(),
            Some(300)
        );
    }
}
