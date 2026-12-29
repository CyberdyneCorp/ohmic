//! A list that shares its parts with older versions of itself.
//!
//! Queues and arrays of SystemVerilog are values: a copy does not follow its original, and a step
//! that is taken back brings the old elements again. Here every change makes a new list in a time
//! that grows with the logarithm of its length, and the old one stays as it was. It is a tree whose
//! branches have similar sizes, by S. Adams, "Efficient sets: a balancing act", Journal of
//! Functional Programming 3 (1993), 553-561.

use std::sync::Arc;

/// How many times larger one branch can be than the other.
const MOST: usize = 3;
/// Below this ratio of its two parts, a branch needs one rotation, and otherwise two.
const SINGLE: usize = 2;

type Link<T> = Option<Arc<Branch<T>>>;

#[derive(Debug)]
struct Branch<T> {
    count: usize,
    value: T,
    left: Link<T>,
    right: Link<T>,
}

#[derive(Debug)]
pub(crate) struct Sequence<T>(Link<T>);

impl<T> Clone for Sequence<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for Sequence<T> {
    fn default() -> Self {
        Self(None)
    }
}

fn count<T>(link: &Link<T>) -> usize {
    link.as_ref().map_or(0, |branch| branch.count)
}

fn branch<T>(left: Link<T>, value: T, right: Link<T>) -> Link<T> {
    Some(Arc::new(Branch { count: count(&left) + count(&right) + 1, value, left, right }))
}

/// Joins two branches of which one may have become a little too large.
fn balanced<T: Clone>(left: Link<T>, value: T, right: Link<T>) -> Link<T> {
    let (a, b) = (count(&left), count(&right));
    if a + b <= 1 {
        return branch(left, value, right);
    }
    if b > MOST * a
        && let Some(large) = &right
    {
        if count(&large.left) < SINGLE * count(&large.right) {
            let near = branch(left, value, large.left.clone());
            return branch(near, large.value.clone(), large.right.clone());
        }
        if let Some(middle) = &large.left {
            let near = branch(left, value, middle.left.clone());
            let far = branch(middle.right.clone(), large.value.clone(), large.right.clone());
            return branch(near, middle.value.clone(), far);
        }
    }
    if a > MOST * b
        && let Some(large) = &left
    {
        if count(&large.right) < SINGLE * count(&large.left) {
            let near = branch(large.right.clone(), value, right);
            return branch(large.left.clone(), large.value.clone(), near);
        }
        if let Some(middle) = &large.right {
            let near = branch(middle.right.clone(), value, right);
            let far = branch(large.left.clone(), large.value.clone(), middle.left.clone());
            return branch(far, middle.value.clone(), near);
        }
    }
    branch(left, value, right)
}

/// Joins branches of any size with a value between them.
fn linked<T: Clone>(left: Link<T>, value: T, right: Link<T>) -> Link<T> {
    let (a, b) = (count(&left), count(&right));
    match (&left, &right) {
        (Some(large), _) if a > MOST * b + 1 => {
            let near = linked(large.right.clone(), value, right.clone());
            balanced(large.left.clone(), large.value.clone(), near)
        }
        (_, Some(large)) if b > MOST * a + 1 => {
            let near = linked(left.clone(), value, large.left.clone());
            balanced(near, large.value.clone(), large.right.clone())
        }
        _ => balanced(left, value, right),
    }
}

/// The first `at` values, and the others.
fn divided<T: Clone>(link: &Link<T>, at: usize) -> (Link<T>, Link<T>) {
    let Some(here) = link else { return (None, None) };
    let before = count(&here.left);
    if at <= before {
        let (first, rest) = divided(&here.left, at);
        (first, linked(rest, here.value.clone(), here.right.clone()))
    } else {
        let (first, rest) = divided(&here.right, at - before - 1);
        (linked(here.left.clone(), here.value.clone(), first), rest)
    }
}

fn from_slice<T: Clone>(values: &[T]) -> Link<T> {
    let middle = values.len() / 2;
    let value = values.get(middle)?.clone();
    branch(from_slice(&values[..middle]), value, from_slice(&values[middle + 1..]))
}

fn changed<T: Clone>(link: &Link<T>, at: usize, value: T) -> Link<T> {
    let here = link.as_ref()?;
    let before = count(&here.left);
    let (left, right) = (here.left.clone(), here.right.clone());
    if at < before {
        branch(changed(&left, at, value), here.value.clone(), right)
    } else if at == before {
        branch(left, value, right)
    } else {
        branch(left, here.value.clone(), changed(&right, at - before - 1, value))
    }
}

impl<T: Clone> Sequence<T> {
    pub(crate) fn len(&self) -> usize {
        count(&self.0)
    }

    pub(crate) fn get(&self, mut at: usize) -> Option<&T> {
        let mut link = &self.0;
        while let Some(here) = link {
            let before = count(&here.left);
            link = match at.cmp(&before) {
                std::cmp::Ordering::Less => &here.left,
                std::cmp::Ordering::Equal => return Some(&here.value),
                std::cmp::Ordering::Greater => {
                    at -= before + 1;
                    &here.right
                }
            };
        }
        None
    }

    /// The same with another value at a place that exists.
    pub(crate) fn with(&self, at: usize, value: T) -> Self {
        if at < self.len() { Self(changed(&self.0, at, value)) } else { self.clone() }
    }

    /// The same with one more value in front of number `at`, or at the end.
    pub(crate) fn inserted(&self, at: usize, value: T) -> Self {
        let (first, rest) = divided(&self.0, at);
        Self(linked(first, value, rest))
    }

    /// The same without the values from `start` on, up to `end`.
    pub(crate) fn without(&self, start: usize, end: usize) -> Self {
        let (first, rest) = divided(&self.0, start);
        let (_, rest) = divided(&rest, end.saturating_sub(start));
        Self(first).followed_by(&Self(rest))
    }

    pub(crate) fn part(&self, start: usize, end: usize) -> Self {
        let (_, rest) = divided(&self.0, start);
        Self(divided(&rest, end.saturating_sub(start)).0)
    }

    pub(crate) fn followed_by(&self, other: &Self) -> Self {
        let Some(first) = other.get(0) else { return self.clone() };
        let (_, rest) = divided(&other.0, 1);
        Self(linked(self.0.clone(), first.clone(), rest))
    }

    pub(crate) fn iter(&self) -> Iter<'_, T> {
        let mut iter = Iter(Vec::new());
        iter.descend(&self.0);
        iter
    }

    /// The number of the first value for which `is_before` is false. It is true for all before that.
    pub(crate) fn position(&self, is_before: impl Fn(&T) -> bool) -> usize {
        let (mut link, mut passed) = (&self.0, 0);
        while let Some(here) = link {
            if is_before(&here.value) {
                passed += count(&here.left) + 1;
                link = &here.right;
            } else {
                link = &here.left;
            }
        }
        passed
    }
}

impl<T: Clone> FromIterator<T> for Sequence<T> {
    fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
        let values: Vec<T> = values.into_iter().collect();
        Self(from_slice(&values))
    }
}

/// Goes through the values in their order.
pub(crate) struct Iter<'a, T>(Vec<&'a Branch<T>>);

impl<'a, T> Iter<'a, T> {
    fn descend(&mut self, mut link: &'a Link<T>) {
        while let Some(here) = link {
            self.0.push(here);
            link = &here.left;
        }
    }
}

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<&'a T> {
        let here = self.0.pop()?;
        self.descend(&here.right);
        Some(&here.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_balanced<T>(link: &Link<T>) -> bool {
        let Some(here) = link else { return true };
        let (a, b) = (count(&here.left), count(&here.right));
        let fits = a + b <= 1 || a <= MOST * b && b <= MOST * a;
        fits && here.count == a + b + 1 && is_balanced(&here.left) && is_balanced(&here.right)
    }

    #[test]
    fn random_changes_are_those_of_a_vector_and_leave_the_old_list_alone() {
        let (mut list, mut model) = (Sequence::default(), Vec::new());
        let mut seed = 7_u64;
        let mut draw = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % below.max(1)
        };
        for step in 0..4000 {
            let (old, before) = (list.clone(), model.clone());
            let at = draw(model.len() + 1);
            match draw(8) {
                0..=3 => {
                    list = list.inserted(at, step);
                    model.insert(at, step);
                }
                4 if at < model.len() => {
                    list = list.with(at, step);
                    model[at] = step;
                }
                5 if step % 5 == 0 => {
                    let end = at + draw(model.len() - at + 1);
                    list = list.without(at, end);
                    model.drain(at..end);
                }
                6 if model.len() < 500 => {
                    let part = list.part(at, at + 9);
                    list = list.followed_by(&part);
                    let part: Vec<_> = model.iter().skip(at).take(9).copied().collect();
                    model.extend(part);
                }
                _ => {}
            }
            assert!(is_balanced(&list.0), "step {step}");
            assert!(list.iter().eq(&model) && list.len() == model.len());
            assert_eq!(list.get(at), model.get(at));
            assert!(old.iter().eq(&before));
        }
        let sorted: Sequence<usize> = (0..100).map(|at| at * 2).collect();
        assert_eq!(sorted.position(|value| *value < 31), 16);
        assert_eq!(sorted.position(|_| true), 100);
    }
}
