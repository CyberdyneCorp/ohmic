//! Reduces any number of samples to at most a few strokes per screen column.
//!
//! [`trace`] is the only entry point the drawing code uses, so another
//! decimator can replace this one without touching the rest of the crate.

/// How many entries one block of the pyramid summarises.
const FANOUT: usize = 32;

/// The smallest and largest finite value of a block.
type Bounds = (f64, f64);

/// Bounds of a block without any finite value.
const EMPTY: Bounds = (f64::INFINITY, f64::NEG_INFINITY);

fn include(bounds: Bounds, other: Bounds) -> Bounds {
    (bounds.0.min(other.0), bounds.1.max(other.1))
}

const fn leaf(value: f64) -> Bounds {
    if value.is_finite() { (value, value) } else { EMPTY }
}

/// Minimum and maximum of blocks of samples, of blocks of blocks, and so on,
/// so that the bounds of any range cost a logarithmic number of steps.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pyramid {
    levels: Vec<Vec<Bounds>>,
    len: usize,
}

impl Pyramid {
    /// Takes in the samples added to `values` since the last call.
    pub(crate) fn extend(&mut self, values: &[f64]) {
        if values.len() <= self.len {
            return;
        }
        let mut dirty = self.len / FANOUT;
        self.len = values.len();
        summarise(level_mut(&mut self.levels, 0), dirty, values, |value| leaf(*value));
        let mut level = 0;
        while self.levels[level].len() > 1 {
            dirty /= FANOUT;
            level_mut(&mut self.levels, level + 1);
            let (below, above) = self.levels.split_at_mut(level + 1);
            summarise(&mut above[0], dirty, &below[level], |bounds| *bounds);
            level += 1;
        }
    }

    /// The smallest and largest finite value of `values[start..end]`, where
    /// `values` is what this pyramid was built from.
    pub(crate) fn bounds(&self, values: &[f64], start: usize, end: usize) -> Option<Bounds> {
        let (mut low, mut high) = (start, end.min(self.len));
        let mut found = EMPTY;
        let mut level = None;
        while low < high {
            let at = |index: usize| match level {
                None => leaf(values[index]),
                Some(level) => self.level(level)[index],
            };
            while low < high && low % FANOUT != 0 {
                found = include(found, at(low));
                low += 1;
            }
            while low < high && high % FANOUT != 0 {
                high -= 1;
                found = include(found, at(high));
            }
            low /= FANOUT;
            high /= FANOUT;
            level = Some(level.map_or(0, |level| level + 1));
        }
        (found.0 <= found.1).then_some(found)
    }

    fn level(&self, level: usize) -> &[Bounds] {
        &self.levels[level]
    }
}

fn level_mut(levels: &mut Vec<Vec<Bounds>>, level: usize) -> &mut Vec<Bounds> {
    if levels.len() == level {
        levels.push(Vec::new());
    }
    &mut levels[level]
}

/// Recomputes `blocks` from block `dirty` on, from the entries below them.
fn summarise<T>(
    blocks: &mut Vec<Bounds>,
    dirty: usize,
    entries: &[T],
    bounds: impl Fn(&T) -> Bounds,
) {
    blocks.truncate(dirty);
    for block in entries[dirty * FANOUT..].chunks(FANOUT) {
        blocks.push(block.iter().map(&bounds).fold(EMPTY, include));
    }
}

/// A stretch of samples whose x values never turn back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    /// First sample.
    pub(crate) start: usize,
    /// One past the last sample.
    pub(crate) end: usize,
    /// Whether x grows. It is true when every x is the same.
    pub(crate) rising: bool,
    /// Whether two different x values were seen, which settles `rising`.
    settled: bool,
}

/// Splits samples into runs. Nested sweeps start a new run for every curve.
#[derive(Clone, Debug, Default)]
pub(crate) struct Runs {
    runs: Vec<Run>,
    seen: usize,
}

impl Runs {
    /// Takes in the samples added to `x` since the last call.
    pub(crate) fn extend(&mut self, x: &[f64]) {
        for index in self.seen..x.len() {
            if x[index].is_finite() {
                self.push(x, index);
            }
        }
        self.seen = self.seen.max(x.len());
    }

    /// The runs in sample order.
    pub(crate) fn as_slice(&self) -> &[Run] {
        &self.runs
    }

    fn push(&mut self, x: &[f64], index: usize) {
        let fresh = |start| Run { start, end: index + 1, rising: true, settled: false };
        let Some(run) = self.runs.last_mut().filter(|run| run.end == index) else {
            self.runs.push(fresh(index));
            return;
        };
        let (value, previous) = (x[index], x[index - 1]);
        let rising = value > previous;
        if value == previous || !run.settled || run.rising == rising {
            run.end = index + 1;
            if value != previous {
                run.rising = rising;
                run.settled = true;
            }
            return;
        }
        // Jumping back to where the run began starts the next curve of a
        // nested sweep. Turning round, as in a hysteresis sweep, continues
        // the curve, so the turning point belongs to both runs.
        let flyback = (value - x[run.start]).abs() < (value - previous).abs();
        self.runs.push(if flyback {
            fresh(index)
        } else {
            Run { start: index - 1, end: index + 1, rising, settled: true }
        });
    }
}

/// One thing to draw for a trace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stroke {
    /// Every sample in this column lies between the two values.
    Span {
        /// The screen column.
        column: i64,
        /// Smallest value.
        min: f64,
        /// Largest value.
        max: f64,
    },
    /// The two neighbouring samples, given by index, are joined.
    Join(usize, usize),
}

/// The samples of one curve.
#[derive(Clone, Copy)]
pub(crate) struct Curve<'a> {
    /// The scale.
    pub(crate) x: &'a [f64],
    /// The values. Those that are not finite leave a gap.
    pub(crate) y: &'a [f64],
    /// Bounds of `y`.
    pub(crate) pyramid: &'a Pyramid,
    /// The part of the samples to draw.
    pub(crate) run: Run,
}

/// Emits the strokes that cover every sample of `curve` in the columns
/// `0..columns`, plus the joins to the samples just outside. `column` maps an
/// x value to a column and must be monotonic.
///
/// Drawing the strokes lights the same dots as joining all samples: the span
/// of a column holds its extremes, and columns are joined by their real end
/// samples.
pub(crate) fn trace(
    curve: Curve<'_>,
    columns: i64,
    column: impl Fn(f64) -> i64,
    mut emit: impl FnMut(Stroke),
) {
    let Curve { x, y, pyramid, run } = curve;
    // Mirroring the columns of a falling run lets one loop serve both.
    let place = |index: usize| {
        let at = column(x[index]);
        if run.rising { at } else { (columns - 1).saturating_sub(at) }
    };
    let join = |from: usize, to: usize, emit: &mut dyn FnMut(Stroke)| {
        if y[from].is_finite() && y[to].is_finite() {
            emit(Stroke::Join(from, to));
        }
    };
    let mut start = first_from(run.start, run.end, |index| place(index) >= 0);
    if start > run.start && start < run.end {
        join(start - 1, start, &mut emit);
    }
    while start < run.end {
        let here = place(start);
        if here >= columns {
            break;
        }
        let end = first_from(start + 1, run.end, |index| place(index) != here);
        if let Some((min, max)) = pyramid.bounds(y, start, end) {
            emit(Stroke::Span { column: column(x[start]), min, max });
        }
        if end < run.end {
            join(end - 1, end, &mut emit);
        }
        start = end;
    }
}

/// The first index in `start..end` for which `holds`, or `end`. Once `holds`
/// is true it must stay true. Doubling steps keep short distances cheap.
pub(crate) fn first_from(start: usize, end: usize, holds: impl Fn(usize) -> bool) -> usize {
    let mut low = start;
    let mut step = 1;
    while low + step <= end && !holds(low + step - 1) {
        low += step;
        step *= 2;
    }
    let mut high = (low + step - 1).min(end);
    while low < high {
        let middle = low + (high - low) / 2;
        if holds(middle) { high = middle } else { low = middle + 1 }
    }
    low
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cheap repeatable source of numbers in 0..1.
    fn noise(seed: &mut u64) -> f64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed >> 11) as f64 / (1u64 << 53) as f64
    }

    fn naive(values: &[f64]) -> Option<Bounds> {
        let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
        let min = finite.iter().copied().reduce(f64::min)?;
        Some((min, finite.iter().copied().reduce(f64::max)?))
    }

    #[test]
    fn pyramid_matches_a_full_scan_however_it_grew() {
        let mut seed = 7;
        let mut values = Vec::new();
        let mut pyramid = Pyramid::default();
        while values.len() < 40_000 {
            for _ in 0..(noise(&mut seed) * 3000.0) as usize {
                let value = noise(&mut seed);
                values.push(if value < 0.01 { f64::NAN } else { value - 0.5 });
            }
            pyramid.extend(&values);
            for _ in 0..20 {
                let a = (noise(&mut seed) * values.len() as f64) as usize;
                let b = (noise(&mut seed) * values.len() as f64) as usize;
                let (a, b) = (a.min(b), a.max(b));
                assert_eq!(pyramid.bounds(&values, a, b), naive(&values[a..b]), "{a}..{b}");
            }
            assert_eq!(pyramid.bounds(&values, 0, values.len()), naive(&values));
        }
    }

    #[test]
    fn a_block_of_nan_has_no_bounds() {
        let values = [f64::NAN; 100];
        let mut pyramid = Pyramid::default();
        pyramid.extend(&values);
        assert_eq!(pyramid.bounds(&values, 0, 100), None);
        assert_eq!(pyramid.bounds(&values, 5, 5), None);
    }

    fn runs(x: &[f64]) -> Vec<(usize, usize, bool)> {
        let mut runs = Runs::default();
        for end in 0..=x.len() {
            runs.extend(&x[..end]);
        }
        runs.as_slice().iter().map(|run| (run.start, run.end, run.rising)).collect()
    }

    #[test]
    fn nested_sweeps_split_and_hysteresis_sweeps_share_the_turning_point() {
        assert_eq!(runs(&[0.0, 1.0, 2.0, 0.0, 1.0, 2.0]), [(0, 3, true), (3, 6, true)]);
        assert_eq!(runs(&[2.0, 1.0, 0.0, 2.0, 1.0, 0.0]), [(0, 3, false), (3, 6, false)]);
        assert_eq!(runs(&[0.0, 1.0, 2.0, 1.0, 0.0]), [(0, 3, true), (2, 5, false)]);
        assert_eq!(runs(&[0.0, 1.0, 1.0, 2.0]), [(0, 4, true)]);
        assert_eq!(runs(&[0.0, 1.0, f64::NAN, 2.0]), [(0, 2, true), (3, 4, true)]);
        assert_eq!(runs(&[]), []);
    }

    #[test]
    fn first_from_finds_every_position() {
        for end in 0..40 {
            for answer in 0..=end {
                assert_eq!(first_from(0, end, |index| index >= answer), answer);
            }
        }
    }

    fn strokes(x: &[f64], y: &[f64], columns: i64, column: impl Fn(f64) -> i64) -> Vec<Stroke> {
        let (mut runs, mut pyramid) = (Runs::default(), Pyramid::default());
        runs.extend(x);
        pyramid.extend(y);
        let mut strokes = Vec::new();
        for run in runs.as_slice() {
            let curve = Curve { x, y, pyramid: &pyramid, run: *run };
            trace(curve, columns, &column, |stroke| strokes.push(stroke));
        }
        strokes
    }

    #[test]
    fn a_one_sample_spike_survives_a_million_samples() {
        let x: Vec<f64> = (0..1_000_000).map(f64::from).collect();
        let mut y = vec![0.0; x.len()];
        y[654_321] = 9.0;
        let strokes = strokes(&x, &y, 200, |x| (x / 5000.0) as i64);
        assert!(strokes.len() <= 400, "{}", strokes.len());
        assert!(strokes.contains(&Stroke::Span { column: 130, min: 0.0, max: 9.0 }));
    }

    #[test]
    fn a_view_between_two_samples_still_gets_the_line_through_it() {
        let found = strokes(&[0.0, 100.0], &[1.0, 2.0], 10, |x| x as i64 - 50);
        assert_eq!(found, [Stroke::Join(0, 1)]);
        let falling = strokes(&[100.0, 0.0], &[1.0, 2.0], 10, |x| x as i64 - 50);
        assert_eq!(falling, [Stroke::Join(0, 1)]);
    }

    #[test]
    fn falling_runs_keep_their_columns() {
        let found = strokes(&[3.0, 2.0, 1.0, 0.0], &[0.0, 1.0, 2.0, 3.0], 3, |x| x as i64);
        assert_eq!(
            found,
            [
                Stroke::Join(0, 1),
                Stroke::Span { column: 2, min: 1.0, max: 1.0 },
                Stroke::Join(1, 2),
                Stroke::Span { column: 1, min: 2.0, max: 2.0 },
                Stroke::Join(2, 3),
                Stroke::Span { column: 0, min: 3.0, max: 3.0 },
            ]
        );
    }

    #[test]
    fn nan_leaves_a_gap() {
        let found = strokes(&[0.0, 1.0, 2.0], &[1.0, f64::NAN, 3.0], 3, |x| x as i64);
        assert_eq!(
            found,
            [
                Stroke::Span { column: 0, min: 1.0, max: 1.0 },
                Stroke::Span { column: 2, min: 3.0, max: 3.0 },
            ]
        );
    }
}
