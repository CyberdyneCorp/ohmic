//! Areas, perimeters and resistances of source and drain.
//!
//! Derived from `b4geo.c` and `b4temp.c` of BSIM4 4.8.3 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::device_error;

use super::card::Card;
use super::instance::Instance;
use super::size::Size;
use crate::common::Notes;
use crate::version::Bsim4;

/// Conductance in S of a series resistance of zero.
pub(super) const NO_RESISTANCE: f64 = 1e3;

/// The diffusion of source or drain for all fingers.
#[derive(Clone, Copy, Debug)]
pub(super) struct Diffusion {
    /// Area in m², and perimeter in metres without the edge at the gate.
    pub(super) area: f64,
    pub(super) perimeter: f64,
    /// Series resistance in ohm.
    pub(super) resistance: f64,
}

/// How a diffusion at the end of a row of fingers looks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    /// Next to the isolation.
    Isolated,
    /// Shared with another transistor.
    Shared,
    /// Merged with that of another transistor, without a contact.
    Merged,
}

/// The number of diffusions between fingers and at the ends, counted by the
/// fingers that they serve.
#[derive(Clone, Copy, Debug)]
struct Count {
    inner: f64,
    ends: f64,
}

/// Distances of the layout for one width, in metres.
#[derive(Clone, Copy, Debug)]
struct Layout {
    width: f64,
    dmcg: f64,
    dmci: f64,
    dmdg: f64,
    /// Sheet resistance in ohm.
    sheet: f64,
}

/// Which end of the transistor.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Source,
    Drain,
}

impl Diffusion {
    /// Source and drain of an element.
    pub(super) fn both(
        name: &str,
        card: &Card,
        size: &Size,
        instance: &Instance,
        notes: &mut Notes,
    ) -> SimResult<[Self; 2]> {
        let contacts = &card.contacts;
        let layout = Layout {
            width: size.weff_cj,
            dmcg: contacts.dmcg - contacts.dmcgt,
            dmci: contacts.dmci,
            dmdg: contacts.dmdg - contacts.dmcgt,
            sheet: contacts.rsh,
        };
        let geometry = instance.switches.geometry.unwrap_or(card.choices.geometry);
        let rows = match instance.switches.contacts {
            0 => card.choices.contacts,
            given => given,
        };
        let given = &instance.junctions;
        let gate_edge =
            if card.choices.perimeter_with_gate { size.weff_cj * size.fingers } else { 0.0 };
        // Older versions also take a negative extent, as from a perimeter below
        // the width.
        let old = card.release == Bsim4::V4_5;
        let least = |new: Bsim4| if card.release < new { f64::NEG_INFINITY } else { 0.0 };
        let mut one = |side,
                       area: Option<f64>,
                       perimeter: Option<f64>,
                       squares: Option<f64>|
         -> SimResult<Self> {
            let [own_area, own_perimeter] = layout.extent(side, geometry, size.fingers, instance);
            let perimeter = match perimeter {
                Some(0.0) if !old => 0.0,
                Some(perimeter) => perimeter - gate_edge,
                None => own_perimeter,
            };
            let resistance = match squares {
                Some(squares) => layout.sheet * squares,
                None if rows == 0 || layout.sheet <= 0.0 => 0.0,
                None => layout
                    .resistance(side, geometry, rows, size.fingers, instance, notes)
                    .map_err(|message| device_error(name, message))?,
            };
            let [name_of_area, name_of_perimeter] = match side {
                Side::Source => ["as", "ps"],
                Side::Drain => ["ad", "pd"],
            };
            let least_perimeter = least(Bsim4::V4_6);
            if perimeter < least_perimeter {
                let message = format!(
                    "`{name_of_perimeter}` is less than the edge at the gate, so the rest of the \
                     perimeter is set to 0"
                );
                notes.add(name_of_perimeter, message);
            }
            let area = area.unwrap_or(own_area);
            Ok(Self {
                area: notes.at_least(name_of_area, area, least(Bsim4::V4_7)),
                perimeter: perimeter.max(least_perimeter),
                resistance: resistance.max(0.0),
            })
        };
        Ok([
            one(Side::Source, given.source_area, given.source_perimeter, given.source_squares)?,
            one(Side::Drain, given.drain_area, given.drain_perimeter, given.drain_squares)?,
        ])
    }

    /// Conductance of the series resistance in S.
    pub(super) fn conductance(&self) -> f64 {
        if self.resistance > 0.0 { 1.0 / self.resistance } else { NO_RESISTANCE }
    }
}

/// The ends of `geomod` 0 to 8.
fn end(side: Side, geometry: i32) -> End {
    use End::{Isolated, Merged, Shared};
    let [source, drain] = match geometry {
        0 => [Isolated, Isolated],
        1 => [Isolated, Shared],
        2 => [Shared, Isolated],
        3 => [Shared, Shared],
        4 => [Isolated, Merged],
        5 => [Shared, Merged],
        6 => [Merged, Isolated],
        7 => [Merged, Shared],
        _ => [Merged, Merged],
    };
    if side == Side::Source { source } else { drain }
}

/// Diffusions of one side for `geomod` 0 to 8.
fn count(side: Side, fingers: f64, fewest_sources: bool) -> Count {
    let whole = fingers.trunc();
    if whole % 2.0 != 0.0 {
        return Count { inner: (fingers - 1.0).max(0.0), ends: 1.0 };
    }
    if (side == Side::Drain) == fewest_sources {
        Count { inner: (fingers - 2.0).max(0.0), ends: 2.0 }
    } else {
        Count { inner: fingers, ends: 0.0 }
    }
}

impl Layout {
    /// Area and perimeter of one diffusion for one finger.
    fn one(&self, end: End) -> [f64; 2] {
        match end {
            End::Isolated => {
                let length = self.dmcg + self.dmci;
                [length * self.width, 2.0 * length + self.width]
            }
            End::Shared => [self.dmcg * self.width, 2.0 * self.dmcg],
            End::Merged => [self.dmdg * self.width, 2.0 * self.dmdg],
        }
    }

    /// Area and perimeter of all diffusions of one side.
    fn extent(&self, side: Side, geometry: i32, fingers: f64, instance: &Instance) -> [f64; 2] {
        let (count, end) = match (geometry, side) {
            (9, Side::Source) | (10, Side::Drain) => {
                (Count { inner: fingers - 1.0, ends: 1.0 }, End::Isolated)
            }
            (9 | 10, _) => (Count { inner: fingers, ends: 0.0 }, End::Shared),
            _ => (count(side, fingers, instance.fewest == 1), end(side, geometry)),
        };
        let (at_end, inside) = (self.one(end), self.one(End::Shared));
        [0, 1].map(|index| count.ends * at_end[index] + count.inner * inside[index])
    }

    /// Resistance in ohm of all diffusions of one side with contacts `rows`
    /// (`rgeomod`).
    fn resistance(
        &self,
        side: Side,
        geometry: i32,
        rows: i32,
        fingers: f64,
        instance: &Instance,
        notes: &mut Notes,
    ) -> Result<f64, String> {
        let squares = self.sheet / self.width;
        let shared = |count: f64| if count > 0.0 { squares * self.dmcg / count } else { 0.0 };
        let (inside, at_end) = match (geometry, side) {
            (9, Side::Source) | (10, Side::Drain) => {
                (shared(fingers - 2.0), 0.5 * squares * self.dmcg)
            }
            (9 | 10, _) => (shared(fingers), 0.0),
            _ => {
                let count = count(side, fingers, instance.fewest == 1);
                let end = end(side, geometry);
                (shared(count.inner), self.at_end(side, geometry, end, rows, count.ends, notes)?)
            }
        };
        Ok(if inside <= 0.0 {
            at_end
        } else if at_end <= 0.0 {
            inside
        } else {
            inside * at_end / (inside + at_end)
        })
    }

    /// Resistance in ohm of the diffusions at the ends.
    fn at_end(
        &self,
        side: Side,
        geometry: i32,
        end: End,
        rows: i32,
        ends: f64,
        notes: &mut Notes,
    ) -> Result<f64, String> {
        if ends == 0.0 && (end != End::Merged || matches!(geometry, 5 | 7)) {
            return Ok(0.0);
        }
        if end == End::Merged {
            // Only these two layouts count the ends.
            let ends = if matches!(geometry, 5 | 7) { ends } else { 1.0 };
            return Ok(self.sheet * self.dmdg / (self.width * ends));
        }
        // A wide contact along the gate, or one point in the middle.
        let (wide, point): (&[i32], &[i32]) = match side {
            Side::Source => (&[1, 2, 5], &[3, 4, 6]),
            Side::Drain => (&[1, 3, 7], &[2, 4, 8]),
        };
        if wide.contains(&rows) {
            return Ok(self.sheet * self.dmcg / (self.width * ends));
        }
        if !point.contains(&rows) {
            let message = format!("`rgeomod={rows}` has no resistance for this layout");
            notes.add("rgeomod", message);
            return Ok(0.0);
        }
        let length = match end {
            End::Isolated => 3.0 * (self.dmcg + self.dmci),
            _ => 6.0 * self.dmcg,
        };
        if length <= 0.0 {
            return Err(format!("`rgeomod={rows}` needs `dmcg` above zero"));
        }
        Ok(self.sheet * self.width / (ends * length))
    }
}
