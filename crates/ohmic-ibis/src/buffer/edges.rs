//! Finds how the halves of an output switch from the waveforms at known loads.
//!
//! At each time a waveform gives one equation for the shares K of the two halves: the currents
//! of the halves, the clamps, the capacitance and the load add up to zero. Two waveforms with
//! different loads give two equations (A. Muranyi, IBIS Summit, 9 February 2006; B. Ross,
//! "General K-table Extraction Proposal Using SPICE", DesignCon IBIS Summit, 30 January 2015).
//! With one waveform the shares add up to 1. More than two are solved with least squares.

use super::behaviour::Behaviour;
use super::shapes::Shapes;
use super::waveform::Smooth;
use crate::file::{Model, Sides};

/// The shapes have at least so many points.
const POINTS: usize = 200;
/// And at most about so many.
const MOST_POINTS: f64 = 4000.0;
/// The weight of a guess beside the equations, relative to the largest current.
const GUESS: f64 = 1e-3;
/// A share further from the usual range is a mistake in the data.
const FARTHEST: [f64; 2] = [-1.0, 2.0];
/// A waveform may miss the voltage that the currents of the tables give by this part of the
/// swing.
const MISS: f64 = 0.05;

/// A waveform with its load: a resistor to a voltage, and a capacitor.
#[derive(Clone, Debug)]
pub(super) struct Fixture {
    pub(super) resistance: f64,
    pub(super) voltage: f64,
    pub(super) capacitance: f64,
    pub(super) waveform: Smooth,
}

impl Fixture {
    /// The voltage at rest, where the currents of the tables and the load add up to zero.
    fn at_rest(&self, buffer: &Behaviour, shares: [f64; 2]) -> f64 {
        let total = |v: f64| {
            shares[0] * buffer.half(Model::PULLUP, v)
                + shares[1] * buffer.half(Model::PULLDOWN, v)
                + buffer.clamps(v).value
                + (v - self.voltage) / self.resistance
        };
        let around = buffer.rails.iter().copied().chain([self.voltage]);
        let (low, high) =
            around.fold((self.voltage, self.voltage), |(a, b), v| (a.min(v), b.max(v)));
        // The current grows with the voltage, so halving finds the only zero.
        let (mut low, mut high) = (low - 2.0, high + 2.0);
        for _ in 0..60 {
            let middle = f64::midpoint(low, high);
            *(if total(middle) > 0.0 { &mut high } else { &mut low }) = middle;
        }
        f64::midpoint(low, high)
    }

    /// The equation `a K_up + b K_down = c` of the currents at a time.
    fn equation(&self, buffer: &Behaviour, time: f64) -> [f64; 3] {
        let [v, slope] = self.waveform.at(time);
        let load = (v - self.voltage) / self.resistance;
        let charge = (buffer.capacitance(v) + self.capacitance) * slope;
        let rest = buffer.clamps(v).value + load + charge;
        [buffer.half(Model::PULLUP, v), buffer.half(Model::PULLDOWN, v), -rest]
    }
}

/// The edge that `[Ramp]` describes: `speed` in volts per second between 20 % and 80 % at a
/// resistor to the rail that the output leaves.
pub(super) fn ramp(buffer: &Behaviour, rises: bool, speed: f64, load: f64) -> Fixture {
    let to_supply = match buffer.kind.sides {
        Sides::Both => !rises,
        Sides::Down => true,
        Sides::Up => false,
    };
    let voltage = buffer.rails[if to_supply { Model::PULLUP } else { Model::PULLDOWN }];
    let fixture = |points| Fixture {
        resistance: load,
        voltage,
        capacitance: 0.0,
        waveform: Smooth::new(points),
    };
    let resting = fixture(Vec::new());
    let [from, to] = [!rises, rises].map(|high| resting.at_rest(buffer, Behaviour::at_rest(high)));
    // The curve s²(3 - 2s) needs 0.4257 of its time from 20 % to 80 %.
    let swing = (to - from).abs().max(1e-3);
    let duration = 0.6 * swing / speed / 0.4257;
    let points = (0..=64).map(|step| {
        let s = f64::from(step) / 64.0;
        (duration * s, from + (to - from) * s * s * (3.0 - 2.0 * s))
    });
    fixture(points.collect())
}

/// Compares the ends of the waveforms with the voltages that the tables of currents give.
pub(super) fn compare(
    buffer: &Behaviour,
    rises: bool,
    fixtures: &[Fixture],
    remarks: &mut Vec<String>,
) {
    let kind = if rises { "Rising" } else { "Falling" };
    for fixture in fixtures {
        let given = fixture.waveform.ends();
        let found = [!rises, rises].map(|high| fixture.at_rest(buffer, Behaviour::at_rest(high)));
        let swing = (found[1] - found[0]).abs().max((given[1] - given[0]).abs());
        let misses = |end: usize| (given[end] - found[end]).abs() > MISS * swing;
        let Some(end) = [0, 1].into_iter().find(|end| misses(*end)) else { continue };
        remarks.push(format!(
            "the `[{kind} Waveform]` of `{}` at {} Ohm to {} V {} at {:.3} V, but the tables of \
             currents give {:.3} V there; the currents are used",
            buffer.name,
            fixture.resistance,
            fixture.voltage,
            ["begins", "ends"][end],
            given[end],
            found[end],
        ));
    }
}

/// The times at which the shares are calculated: those of the tables, and some between them.
fn times(fixtures: &[Fixture]) -> Vec<f64> {
    let mut all: Vec<f64> = fixtures.iter().flat_map(|one| one.waveform.times()).collect();
    // An edge begins when the input switches, even if the first table starts later.
    all.push(0.0);
    all.sort_by(f64::total_cmp);
    let length = all.last().copied().unwrap_or(0.0);
    let mut kept: Vec<f64> = Vec::new();
    for time in all {
        if kept.last().is_none_or(|last| time - last > length / MOST_POINTS) {
            kept.push(time);
        }
    }
    let parts = POINTS.div_ceil(kept.len());
    let mut out: Vec<f64> = kept
        .windows(2)
        .flat_map(|pair| {
            let step = (pair[1] - pair[0]) / parts as f64;
            (0..parts).map(move |part| (part as f64).mul_add(step, pair[0]))
        })
        .collect();
    out.extend(kept.last());
    out
}

/// Calculates the shares of the two halves over the time. The equations can give a share a little
/// below zero, which stands for the charge that the gates of a chip push into the pin. If the
/// rails can move, no share may be below zero (`is_passive`): such a half would be a source of
/// energy, and the voltage at the inductance of a supply would grow without end.
pub(super) fn shapes(
    buffer: &Behaviour,
    rises: bool,
    fixtures: &[Fixture],
    is_passive: bool,
) -> Shapes {
    let times = times(fixtures);
    let mut shares: Vec<[f64; 2]> = Vec::with_capacity(times.len());
    for time in &times {
        let equations: Vec<[f64; 3]> =
            fixtures.iter().map(|one| one.equation(buffer, *time)).collect();
        // Before anything is known an output is at rest.
        let before = shares.last().copied().unwrap_or(Behaviour::at_rest(!rises));
        let solved = match buffer.kind.sides {
            Sides::Both if is_passive => above_zero(&equations, before),
            Sides::Both => both(&equations, before),
            Sides::Down => [0.0, one(&equations, 1, before[1])],
            Sides::Up => [one(&equations, 0, before[0]), 0.0],
        };
        shares.push(solved.map(|share| share.clamp(FARTHEST[0], FARTHEST[1])));
    }
    join_ends(&mut shares, rises, buffer.kind.sides);
    if is_passive {
        shares.iter_mut().flatten().for_each(|share| *share = share.max(0.0));
    }
    Shapes::new(times, shares)
}

/// Solves for one half.
fn one(equations: &[[f64; 3]], half: usize, before: f64) -> f64 {
    let largest = equations.iter().fold(0.0, |most: f64, row| most.max(row[half].abs()));
    let weight = (GUESS * largest).powi(2);
    let top: f64 = equations.iter().map(|row| row[half] * row[2]).sum();
    let bottom: f64 = equations.iter().map(|row| row[half] * row[half]).sum();
    if bottom == 0.0 { before } else { (top + weight * before) / (bottom + weight) }
}

/// Solves for both halves. If one would be below zero, the other one does what it can alone.
fn above_zero(equations: &[[f64; 3]], before: [f64; 2]) -> [f64; 2] {
    match both(equations, before) {
        [up, _] if up < 0.0 => [0.0, one(equations, 1, before[1])],
        [_, down] if down < 0.0 => [one(equations, 0, before[0]), 0.0],
        shares => shares,
    }
}

/// Solves for both halves with least squares. Where the equations leave something open, the
/// shares add up to 1, and after that they stay near those `before`.
fn both(equations: &[[f64; 3]], before: [f64; 2]) -> [f64; 2] {
    let largest =
        equations.iter().fold(0.0, |most: f64, row| most.max(row[0].abs()).max(row[1].abs()));
    if largest == 0.0 {
        return before;
    }
    let (sum, near) = (GUESS * largest, GUESS * GUESS * largest);
    let guesses = [[sum, sum, sum], [near, 0.0, near * before[0]], [0.0, near, near * before[1]]];
    // One rotation after the other brings the rows to a triangle, which keeps the digits that
    // the normal equations would lose.
    let mut triangle = [[0.0_f64; 3]; 2];
    for row in equations.iter().chain(&guesses) {
        let mut row = *row;
        for column in 0..2 {
            let pivot = &mut triangle[column];
            let length = pivot[column].hypot(row[column]);
            if length == 0.0 {
                continue;
            }
            let (cosine, sine) = (pivot[column] / length, row[column] / length);
            for at in column..3 {
                let (a, b) = (pivot[at], row[at]);
                pivot[at] = cosine * a + sine * b;
                row[at] = cosine * b - sine * a;
            }
        }
    }
    let down = triangle[1][2] / triangle[1][1];
    [(triangle[0][2] - triangle[0][1] * down) / triangle[0][0], down]
}

/// Moves the shares a little so that an edge begins and ends where an output rests. Nothing
/// moves before the edge: the correction of the beginning goes away with the half that moves
/// first, and that of the end comes with the one that moves last.
fn join_ends(shares: &mut [[f64; 2]], rises: bool, sides: Sides) {
    let (Some(&first), Some(&last)) = (shares.first(), shares.last()) else { return };
    let mut wanted = [Behaviour::at_rest(!rises), Behaviour::at_rest(rises)];
    match sides {
        Sides::Both => {}
        Sides::Down => wanted.iter_mut().for_each(|share| share[0] = 0.0),
        Sides::Up => wanted.iter_mut().for_each(|share| share[1] = 0.0),
    }
    let ways: [f64; 2] = std::array::from_fn(|half| last[half] - first[half]);
    let count = shares.len().saturating_sub(1).max(1) as f64;
    for (index, share) in shares.iter_mut().enumerate() {
        let moving = (0..2).filter(|half| ways[*half].abs() > 0.1);
        let done = moving.map(|half| ((share[half] - first[half]) / ways[half]).clamp(0.0, 1.0));
        let ends = done.fold(None, |ends: Option<[f64; 2]>, part| {
            Some(ends.map_or([part; 2], |[most, least]| [most.max(part), least.min(part)]))
        });
        // Without any movement in the data it goes evenly.
        let [most, least] = ends.unwrap_or([index as f64 / count; 2]);
        for half in 0..2 {
            let miss = [wanted[0][half] - first[half], wanted[1][half] - last[half]];
            share[half] += miss[0] * (1.0 - most) + miss[1] * least;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_equations_give_both_shares() {
        // Currents of -50 mA and 40 mA at one load, -20 mA and 60 mA at the other.
        let wanted = [0.7, 0.2];
        let row = |a: f64, b: f64| [a, b, a * wanted[0] + b * wanted[1]];
        let found = both(&[row(-0.05, 0.04), row(-0.02, 0.06)], [0.0, 1.0]);
        assert!((found[0] - 0.7).abs() < 1e-4 && (found[1] - 0.2).abs() < 1e-4, "{found:?}");
        // A third one that agrees changes nothing.
        let rows = [row(-0.05, 0.04), row(-0.02, 0.06), row(-0.01, 0.01)];
        let found = both(&rows, [0.0, 1.0]);
        assert!((found[0] - 0.7).abs() < 1e-4 && (found[1] - 0.2).abs() < 1e-4, "{found:?}");
    }

    #[test]
    fn with_one_equation_the_shares_add_up_to_one() {
        let found = both(&[[-0.05, 0.03, -0.01]], [0.5, 0.5]);
        assert!((found[0] + found[1] - 1.0).abs() < 1e-4, "{found:?}");
        assert!((-0.05 * found[0] + 0.03 * found[1] + 0.01).abs() < 1e-6);
    }

    #[test]
    fn without_a_current_a_share_stays() {
        assert_eq!(both(&[[0.0, 0.0, 0.0]], [0.3, 0.6]), [0.3, 0.6]);
        assert_eq!(one(&[[0.0, 0.0, 0.1]], 1, 0.4), 0.4);
        assert!((one(&[[0.0, 0.02, 0.01]], 1, 0.4) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn an_edge_begins_and_ends_at_rest() {
        let mut shares = vec![[0.02, 0.98], [0.02, 0.98], [0.5, 0.4], [0.97, 0.01]];
        join_ends(&mut shares, true, Sides::Both);
        let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-12;
        assert!(near(shares[0], [0.0, 1.0]) && near(shares[1], [0.0, 1.0]));
        assert!(near(shares[3], [1.0, 0.0]) && !near(shares[2], [0.5, 0.4]));
    }
}
