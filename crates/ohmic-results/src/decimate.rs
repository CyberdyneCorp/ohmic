//! Thinning a long column to what a screen can show.
//!
//! A pyramid stores the smallest and largest value of every 16 samples, of
//! every 16 such blocks, and so on. Finding the extent of any range then
//! touches a few dozen entries whatever its length, so a view costs time in
//! proportion to its width in buckets.

use std::ops::Range;

use ohmic_base::{SimError, SimResult};

use crate::lookup::is_falling;

/// Entries summarised by one entry of the next level.
const FANOUT: usize = 16;

/// How the horizontal axis is spaced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AxisScale {
    /// Equal distances for equal differences.
    #[default]
    Linear,
    /// Equal distances for equal ratios. Samples at or below zero are not shown.
    Logarithmic,
}

/// The part of the horizontal axis to show, both ends included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The lower end.
    pub low: f64,
    /// The upper end.
    pub high: f64,
    /// How many equal parts to cut the view into, usually one per screen column.
    pub buckets: usize,
    /// How the axis is spaced.
    pub scale: AxisScale,
}

/// What one part of a view contains.
#[derive(Clone, Debug, PartialEq)]
pub struct Bucket {
    /// Position from the left, counting from 0.
    pub index: usize,
    /// The samples in it, never empty. Its first and last points and its
    /// neighbours can be read from the columns with this.
    pub samples: Range<usize>,
    /// The smallest and largest finite value, if there is one.
    pub extent: Option<(f64, f64)>,
    /// Whether a sample is not finite, so the line must be broken here.
    pub gap: bool,
}

/// A thinned column.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    /// The parts of the view that contain samples, from left to right.
    pub buckets: Vec<Bucket>,
    /// All samples inside the view. The samples just before and after it say
    /// where a line enters and leaves; that holds for an empty range too, when
    /// the view lies between two samples.
    pub samples: Range<usize>,
}

/// The extent of some samples.
#[derive(Clone, Copy, Debug)]
struct Extent {
    min: f64,
    max: f64,
    gap: bool,
}

impl Extent {
    const EMPTY: Self = Self { min: f64::INFINITY, max: f64::NEG_INFINITY, gap: false };

    fn of(value: f64) -> Self {
        if value.is_finite() {
            Self { min: value, max: value, gap: false }
        } else {
            Self { gap: true, ..Self::EMPTY }
        }
    }

    fn join(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
            gap: self.gap || other.gap,
        }
    }

    fn of_all(extents: impl Iterator<Item = Self>) -> Self {
        extents.fold(Self::EMPTY, Self::join)
    }
}

/// Finds the extent of any part of one column quickly.
///
/// The columns stay with the caller, who passes the same ones to each call.
/// They may grow at the end between calls to [`update`](Self::update), so a
/// running analysis can be shown without starting over.
#[derive(Clone, Debug, Default)]
pub struct Decimator {
    /// Level `k` summarises whole blocks of `FANOUT^(k + 1)` samples.
    levels: Vec<Vec<Extent>>,
    len: usize,
}

impl Decimator {
    /// Creates a decimator for the columns `x` and `y`. See
    /// [`update`](Self::update) for what they must satisfy.
    pub fn new(x: &[f64], y: &[f64]) -> SimResult<Self> {
        let mut decimator = Self::default();
        decimator.update(x, y)?;
        Ok(decimator)
    }

    /// Takes in the samples added since the last call.
    ///
    /// Fails, and changes nothing, when the lengths differ, samples were
    /// removed, or `x` is not finite or changes direction. Split nested sweeps
    /// with [`monotonic_runs`](crate::monotonic_runs) first.
    pub fn update(&mut self, x: &[f64], y: &[f64]) -> SimResult<()> {
        if x.len() != y.len() || x.len() < self.len {
            return Err(SimError::Request(format!(
                "cannot show columns of {} and {} samples after {} samples",
                x.len(),
                y.len(),
                self.len
            )));
        }
        check_scale(x, self.len)?;
        self.len = x.len();
        self.extend_level(0, y.len(), |i| Extent::of(y[i]));
        let mut level = 0;
        while self.levels[level].len() >= FANOUT {
            let below = std::mem::take(&mut self.levels[level]);
            self.extend_level(level + 1, below.len(), |i| below[i]);
            self.levels[level] = below;
            level += 1;
        }
        Ok(())
    }

    /// Adds the blocks that are complete now to `level`, from the `len`
    /// entries of the level below it.
    fn extend_level(&mut self, level: usize, len: usize, below: impl Fn(usize) -> Extent) {
        if self.levels.len() <= level {
            self.levels.push(Vec::new());
        }
        let blocks = &mut self.levels[level];
        for block in blocks.len()..len / FANOUT {
            let entries = block * FANOUT..(block + 1) * FANOUT;
            blocks.push(Extent::of_all(entries.map(&below)));
        }
    }

    /// Cuts the view into at most `view.buckets` parts and gives the extent of
    /// each. `x` and `y` must be the columns last given to
    /// [`update`](Self::update).
    pub fn view(&self, x: &[f64], y: &[f64], view: &View) -> SimResult<Trace> {
        if x.len() != self.len || y.len() != self.len {
            return Err(SimError::Request("the columns changed since the last update".into()));
        }
        let axis = Axis::new(view)?;
        let falling = is_falling(x);
        let samples = if falling {
            x.partition_point(|&at| at > view.high)..x.partition_point(|&at| at >= view.low)
        } else {
            x.partition_point(|&at| at < view.low)..x.partition_point(|&at| at <= view.high)
        };
        let mut buckets = Vec::new();
        let mut start = samples.start;
        while start < samples.end {
            let index = axis.bucket(x[start]);
            let rest = &x[start..samples.end];
            let count = if falling {
                rest.partition_point(|&at| axis.bucket(at) >= index)
            } else {
                rest.partition_point(|&at| axis.bucket(at) <= index)
            };
            // The first sample is always in its own bucket; the guard keeps the
            // loop moving even if a logarithm rounded out of order.
            let end = start + count.max(1);
            let Extent { min, max, gap } = self.extent(y, start..end);
            let extent = (min <= max).then_some((min, max));
            buckets.push(Bucket { index, samples: start..end, extent, gap });
            start = end;
        }
        if falling {
            buckets.reverse();
        }
        Ok(Trace { buckets, samples })
    }

    /// The extent of `range`: loose samples at both ends, blocks between them.
    fn extent(&self, y: &[f64], range: Range<usize>) -> Extent {
        let mut total = Extent::EMPTY;
        let Range { mut start, mut end } = range;
        for level in 0..=self.levels.len() {
            let entries = |range: Range<usize>| match level.checked_sub(1) {
                None => Extent::of_all(y[range].iter().copied().map(Extent::of)),
                Some(level) => Extent::of_all(self.levels[level][range].iter().copied()),
            };
            let (first_block, last_block) = (start.div_ceil(FANOUT), end / FANOUT);
            if level == self.levels.len() || first_block >= last_block {
                return total.join(entries(start..end));
            }
            total = total
                .join(entries(start..first_block * FANOUT))
                .join(entries(last_block * FANOUT..end));
            (start, end) = (first_block, last_block);
        }
        total
    }
}

/// Checks that the samples of `x` from `from` on are finite and keep the
/// direction of the whole column.
fn check_scale(x: &[f64], from: usize) -> SimResult<()> {
    if let Some(at) = x[from..].iter().position(|value| !value.is_finite()) {
        return Err(SimError::Request(format!("sample {} has no finite scale", from + at)));
    }
    let falling = is_falling(x);
    let start = from.saturating_sub(1);
    let turns = |pair: &[f64]| if falling { pair[1] > pair[0] } else { pair[1] < pair[0] };
    match x[start..].windows(2).position(turns) {
        // Samples seen before must agree with the direction as well, which may
        // only have become known now: compare the ends of that part.
        None if from == 0 || !turns(&[x[0], x[from - 1]]) => Ok(()),
        at => Err(SimError::Request(format!(
            "the scale changes direction at sample {}",
            start + at.unwrap_or(0) + 1
        ))),
    }
}

/// Maps a scale value to a bucket.
struct Axis {
    low: f64,
    span: f64,
    buckets: usize,
    scale: AxisScale,
}

impl Axis {
    fn new(view: &View) -> SimResult<Self> {
        let place = |at: f64| match view.scale {
            AxisScale::Linear => at,
            AxisScale::Logarithmic => at.ln(),
        };
        let span = place(view.high) - place(view.low);
        if !span.is_finite() || span <= 0.0 || view.buckets == 0 {
            return Err(SimError::Request(format!(
                "cannot show {} buckets from {:e} to {:e} on a {} axis",
                view.buckets,
                view.low,
                view.high,
                match view.scale {
                    AxisScale::Linear => "linear",
                    AxisScale::Logarithmic => "logarithmic",
                }
            )));
        }
        Ok(Self { low: place(view.low), span, buckets: view.buckets, scale: view.scale })
    }

    /// The bucket of a value inside the view. The upper end is in the last one.
    fn bucket(&self, at: f64) -> usize {
        let at = if self.scale == AxisScale::Logarithmic { at.ln() } else { at };
        let position = (at - self.low) / self.span * self.buckets as f64;
        (position as usize).min(self.buckets - 1)
    }
}

#[cfg(test)]
#[path = "decimate_tests.rs"]
mod tests;
