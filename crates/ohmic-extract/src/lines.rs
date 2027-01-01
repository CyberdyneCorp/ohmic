//! Measures devices whose sizes are not those of their place: coils, and gates of many fingers.
//!
//! Both are drawn with a regular pattern. So lines through the layout show their sizes, and also
//! whether the pattern is as regular as the sizes of a netlist say.

use crate::flat::{Flat, Pen};
use crate::links::{Box2, side};
use crate::rules::Expr;

/// A part of a line, from its start to its end.
type Span = [i64; 2];

const fn length([start, end]: Span) -> i64 {
    end - start
}

/// Finds the parts of a line on which a place lies. The line goes along an axis, from one side of
/// `tile` to the other, and `at` is its other coordinate.
fn along(flat: &Flat, place: &Expr, axis: usize, at: i64, tile: Box2) -> Vec<Span> {
    let other = 1 - axis;
    // Corners are at even places, so the line goes through none.
    let at = at | 1;
    let mut thin = tile;
    (thin.low[other], thin.high[other]) = (at - 1, at + 1);
    let mut edges: Vec<(i64, u64, i32)> = Vec::new();
    flat.draw_all(thin, &mut Pen::default(), &mut |outline| {
        let count = outline.points.len();
        for from in 0..count {
            let [from, to] =
                [from, (from + 1) % count].map(|point| outline.points[point].map(i64::from));
            if (from[other] < at) == (to[other] < at) {
                continue;
            }
            // Edges are straight or slanted by 45 degrees.
            let slope = (to[axis] - from[axis]).signum() * (to[other] - from[other]).signum();
            let way = if from[other] < at { 1 } else { -1 };
            edges.push((from[axis] + slope * (at - from[other]), outline.layers, way));
        }
    });
    edges.sort_unstable_by_key(|(at, ..)| *at);
    let mut depths = [0; 64];
    let mut spans: Vec<Span> = Vec::new();
    let mut drawn = 0;
    for (number, &(start, layers, way)) in edges.iter().enumerate() {
        for layer in crate::parts::bits(layers.into()) {
            let depth = &mut depths[usize::from(layer)];
            *depth += way;
            let bit = 1 << layer;
            drawn = if *depth == 0 { drawn & !bit } else { drawn | bit };
        }
        let end = edges.get(number + 1).map_or(start, |(next, ..)| *next);
        let span = [start.max(tile.low[axis]), end.min(tile.high[axis])];
        if length(span) <= 0 || !place.holds(drawn) {
            continue;
        }
        match spans.last_mut() {
            Some(last) if last[1] == span[0] => last[1] = span[1],
            _ => spans.push(span),
        }
    }
    spans
}

/// The length that all of them have, or none. Slanted edges can be off by one unit.
fn common(mut lengths: impl Iterator<Item = i64>) -> Option<i64> {
    let first = lengths.next()?;
    lengths.all(|length| (length - first).abs() <= 2).then_some(first)
}

const fn middle([start, end]: Span) -> i64 {
    i64::midpoint(start, end)
}

/// The sizes of a coil in units of the layout.
pub(crate) struct Coil {
    pub(crate) width: i64,
    /// Between its turns, or between its ends if there is only one turn.
    pub(crate) space: i64,
    /// Of the hole in the middle.
    pub(crate) diameter: i64,
    pub(crate) turns: usize,
}

/// Measures a coil whose ends are all on one side of `around`, which they make longer there.
pub(crate) fn coil(flat: &Flat, winding: &Expr, around: Box2, ends: u8) -> Option<Coil> {
    let [low, high] = [around.low, around.high];
    let radius = |axis: usize| (high[axis] - low[axis]) / 2;
    // Where a line goes through the centre, and where one goes through the ends.
    let (axis, at, across_ends) = match ends {
        side::BELOW => (0, high[1] - radius(0), low[1]),
        side::ABOVE => (0, low[1] + radius(0), high[1] - 2),
        side::LEFT => (1, high[0] - radius(1), low[0]),
        side::RIGHT => (1, low[0] + radius(1), high[0] - 2),
        _ => return None,
    };
    let turns = along(flat, winding, axis, at, around);
    let count = turns.len() / 2;
    if count == 0 || !turns.len().is_multiple_of(2) {
        return None;
    }
    let width = common(turns.iter().copied().map(length))?;
    let gaps: Vec<i64> = turns.windows(2).map(|pair| pair[1][0] - pair[0][1]).collect();
    let diameter = gaps[count - 1];
    let between = gaps.iter().enumerate().filter(|(at, _)| *at != count - 1).map(|(_, gap)| *gap);
    let space = if count > 1 {
        common(between)?
    } else {
        let [one, other] = along(flat, winding, axis, across_ends, around)[..] else {
            return None;
        };
        other[0] - one[1]
    };
    Some(Coil { width: width / 2, space: space / 2, diameter: diameter / 2, turns: count })
}

/// The sizes of two gates whose fingers reach between each other.
pub(crate) struct Fingers {
    /// Of a finger, without the part that joins them.
    pub(crate) width: i64,
    pub(crate) length: i64,
    /// Pairs of fingers.
    pub(crate) pairs: usize,
}

pub(crate) fn fingers(flat: &Flat, gate: &Expr, around: Box2) -> Option<Fingers> {
    [0, 1].into_iter().find_map(|axis| fingers_across(flat, gate, around, axis))
}

/// Looks for fingers beside each other along an axis.
fn fingers_across(flat: &Flat, gate: &Expr, around: Box2, axis: usize) -> Option<Fingers> {
    let other = 1 - axis;
    let centre = middle([around.low[other], around.high[other]]);
    let fingers = along(flat, gate, axis, centre, around);
    if fingers.is_empty() || !fingers.len().is_multiple_of(2) {
        return None;
    }
    let thickness = common(fingers.iter().copied().map(length))?;
    let across = |at: i64| along(flat, gate, other, at, around);
    let mut widths = Vec::new();
    for (at, &finger) in fingers.iter().enumerate() {
        // Between two fingers, a line crosses only what joins those of each gate.
        let [one, next] = if at + 1 < fingers.len() {
            [finger, fingers[at + 1]]
        } else {
            [fingers[at - 1], finger]
        };
        let [first, last] = across(middle([one[1], next[0]]))[..] else { return None };
        let [own] = across(middle(finger))
            .into_iter()
            .filter(|span| span[0] < centre && centre < span[1])
            .collect::<Vec<_>>()[..]
        else {
            return None;
        };
        widths.push(match [own[0] == first[0], own[1] == last[1]] {
            [true, false] => own[1] - first[1],
            [false, true] => last[0] - own[0],
            _ => return None,
        });
    }
    let width = common(widths.into_iter())?;
    Some(Fingers { width: width / 2, length: thickness / 2, pairs: fingers.len() / 2 })
}
