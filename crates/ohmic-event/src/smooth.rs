//! Curves with rounded corners, as the analog code models use them.
//!
//! A corner is replaced by a parabola that begins `range` before it and ends as
//! far after it, so that the slope has no jump.

use ohmic_base::SimResult;

use crate::params::Reader;

/// Rounds the corner at which `value` meets the upper limit `limit`. Returns
/// the result and its slopes by `value` and by `range`. The slope by `limit` is
/// one less the first.
pub(crate) fn round_off(value: f64, limit: f64, range: f64) -> (f64, [f64; 2]) {
    let into = value - (limit - range);
    if into <= 0.0 {
        (value, [1.0, 0.0])
    } else if into >= 2.0 * range {
        (limit, [0.0, 0.0])
    } else {
        // The slope falls from 1 to 0 on the way through both halves.
        let share = into / (2.0 * range);
        (value - into * into / (4.0 * range), [1.0 - share, share * (share - 1.0)])
    }
}

/// How far from a limit its corner begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Range {
    /// This far.
    Fixed(f64),
    /// This share of the distance between the limits.
    Share(f64),
}

impl Range {
    /// Reads `limit_range` and `fraction`.
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let range = reader.positive("limit_range", 1e-6)?;
        Ok(if reader.flag("fraction")? { Self::Share(range) } else { Self::Fixed(range) })
    }

    /// The range for limits that are `gap` apart, and its slope. Two corners
    /// never overlap.
    fn within(self, gap: f64) -> (f64, f64) {
        match self {
            Self::Fixed(range) if range <= gap / 2.0 => (range, 0.0),
            Self::Share(share) if share <= 0.5 => (share * gap, share),
            _ => (gap / 2.0, 0.5),
        }
    }
}

/// A value between two limits, with its slopes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limited {
    pub(crate) value: f64,
    /// By the value before it was limited.
    pub(crate) slope: f64,
    pub(crate) by_lower: f64,
    pub(crate) by_upper: f64,
}

/// Keeps `value` between two limits. If these are the wrong way round the
/// result is half way between them.
pub(crate) fn limit(value: f64, lower: f64, upper: f64, range: Range) -> Limited {
    let middle = f64::midpoint(lower, upper);
    let gap = upper - lower;
    if gap <= 0.0 {
        return Limited { value: middle, slope: 0.0, by_lower: 0.5, by_upper: 0.5 };
    }
    let (range, by_gap) = range.within(gap);
    if value > middle {
        let (value, [slope, by_range]) = round_off(value, upper, range);
        let by_range = by_range * by_gap;
        Limited { value, slope, by_lower: -by_range, by_upper: 1.0 - slope + by_range }
    } else {
        let (value, [slope, by_range]) = round_off(-value, -lower, range);
        let by_range = -by_range * by_gap;
        Limited { value: -value, slope, by_lower: 1.0 - slope - by_range, by_upper: by_range }
    }
}

/// Goes from `below` to `above` while `value` goes from `-range` to `range`, on
/// two parabolas that meet in the middle. Returns the result and its slope.
pub(crate) fn blend(value: f64, range: f64, below: f64, above: f64) -> (f64, f64) {
    let share = f64::midpoint(value / range, 1.0).clamp(0.0, 1.0);
    let rest = 1.0 - share;
    let height = above - below;
    let slope = 2.0 * height * share.min(rest) / range;
    if share < 0.5 {
        (below + 2.0 * height * share * share, slope)
    } else {
        (above - 2.0 * height * rest * rest, slope)
    }
}

/// A `value` below zero becomes zero, and one above `range` stays as it is. In
/// between lies a cubic. Returns the result and its slope.
pub(crate) fn positive_part(value: f64, range: f64) -> (f64, f64) {
    if value <= 0.0 {
        (0.0, 0.0)
    } else if value >= range {
        (value, 1.0)
    } else {
        let share = value / range;
        (value * share * (2.0 - share), share * (4.0 - 3.0 * share))
    }
}

/// Straight lines between points, with rounded corners.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Curve {
    /// Position, value, and half the width of the rounded corner.
    points: Vec<[f64; 3]>,
    /// Slope before each point, and after the last one.
    slopes: Vec<f64>,
}

/// The width of rounded corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Corners {
    Sharp,
    /// Each side is this long, or half as long as a line that is shorter.
    Fixed(f64),
    /// Each side is this share of the shorter line.
    Share(f64),
}

impl Corners {
    /// Reads `input_domain` and `fraction`.
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let domain = reader.positive("input_domain", 0.01)?;
        Ok(if reader.flag_or("fraction", true)? {
            Self::Share(domain.min(0.5))
        } else {
            Self::Fixed(domain)
        })
    }

    /// The length of each side at a line of this length.
    pub(crate) fn width(self, line: f64) -> f64 {
        match self {
            Self::Sharp => 0.0,
            Self::Fixed(width) => width.min(line / 2.0),
            Self::Share(share) => share * line,
        }
    }
}

impl Curve {
    /// A curve through at least two points whose positions rise. Beyond the
    /// ends it goes on in the same direction, or stays constant if `flat`.
    pub(crate) fn new(x: &[f64], y: &[f64], corners: Corners, flat: bool) -> Self {
        let lines: Vec<(f64, f64)> = x
            .windows(2)
            .zip(y.windows(2))
            .map(|(x, y)| (x[1] - x[0], (y[1] - y[0]) / (x[1] - x[0])))
            .collect();
        let end =
            |line: Option<&(f64, f64)>| line.map_or(0.0, |line| if flat { 0.0 } else { line.1 });
        let mut slopes = vec![end(lines.first())];
        slopes.extend(lines.iter().map(|line| line.1));
        slopes.push(end(lines.last()));
        let length = |index: usize| lines.get(index).map_or(f64::INFINITY, |line| line.0);
        let points = x.iter().zip(y).enumerate().map(|(index, (&x, &y))| {
            let before = index.checked_sub(1).map_or(f64::INFINITY, length);
            [x, y, corners.width(before.min(length(index)))]
        });
        Self { points: points.collect(), slopes }
    }

    /// Reads the points from two parameters, or takes `default` when neither is
    /// given.
    pub(crate) fn read(
        reader: &mut Reader<'_>,
        [x_name, y_name]: [&'static str; 2],
        default: Option<[[f64; 2]; 2]>,
        corners: Corners,
        flat: bool,
    ) -> SimResult<Self> {
        let (mut x, mut y) = (reader.list(x_name)?, reader.list(y_name)?);
        if let Some([positions, values]) = default {
            if x.is_empty() {
                x = positions.to_vec();
            }
            if y.is_empty() {
                y = values.to_vec();
            }
        }
        if x.len() != y.len() || x.len() < 2 {
            return reader.error(format!(
                "`{x_name}` and `{y_name}` need the same number of values, at least two; they have \
                 {} and {}",
                x.len(),
                y.len()
            ));
        }
        if x.windows(2).any(|pair| pair[1] <= pair[0]) {
            return reader.error(format!("the values of `{x_name}` must increase"));
        }
        Ok(Self::new(&x, &y, corners, flat))
    }

    /// Gives the last value to the first point and so on. For sharp corners.
    pub(crate) fn reversed_values(&self, flat: bool) -> Self {
        let x: Vec<f64> = self.points.iter().map(|point| point[0]).collect();
        let y: Vec<f64> = self.points.iter().rev().map(|point| point[1]).collect();
        Self::new(&x, &y, Corners::Sharp, flat)
    }

    /// The position of the first point.
    pub(crate) fn start(&self) -> f64 {
        self.points[0][0]
    }

    /// The first place after `x` where the slope changes or begins to.
    pub(crate) fn next_corner(&self, x: f64) -> Option<f64> {
        let index = self.points.partition_point(|[at, _, width]| at + width <= x);
        let [at, _, width] = self.points.get(index)?;
        [at - width, at + width].into_iter().find(|&corner| corner > x)
    }

    /// The value at `x` and the slope there.
    pub(crate) fn at(&self, x: f64) -> (f64, f64) {
        // The first point whose corner, or the line before it, contains `x`.
        let index = self.points.partition_point(|[at, _, width]| at + width < x);
        let Some(&[at, y, width]) = self.points.get(index) else {
            let slope = self.slopes[index];
            let [at, y, _] = self.points[index - 1];
            return (y + slope * (x - at), slope);
        };
        let (before, after) = (self.slopes[index], self.slopes[index + 1]);
        let into = x - (at - width);
        if into <= 0.0 || width == 0.0 {
            return (y + before * (x - at), before);
        }
        let share = into / (2.0 * width);
        let bend = after - before;
        (y + before * (x - at) + bend * share * into / 2.0, before + bend * share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slope(f: impl Fn(f64) -> f64, x: f64) -> f64 {
        (f(x + 1e-6) - f(x - 1e-6)) / 2e-6
    }

    fn assert_close(found: f64, expected: f64) {
        assert!((found - expected).abs() < 1e-6, "{found} instead of {expected}");
    }

    #[test]
    fn limits_have_slopes_by_everything() {
        for range in [Range::Fixed(0.3), Range::Share(0.1), Range::Fixed(5.0)] {
            for value in [-3.0, -1.1, -0.8, 0.2, 1.7, 1.9, 2.1, 4.0] {
                let (lower, upper) = (-1.0, 2.0);
                let found = limit(value, lower, upper, range);
                assert_close(slope(|v| limit(v, lower, upper, range).value, value), found.slope);
                assert_close(slope(|v| limit(value, v, upper, range).value, lower), found.by_lower);
                assert_close(slope(|v| limit(value, lower, v, range).value, upper), found.by_upper);
            }
        }
        assert_eq!(limit(5.0, 2.0, 1.0, Range::Fixed(0.1)).value, 1.5);
    }

    #[test]
    fn blends_are_smooth() {
        assert_eq!(blend(-2.0, 1.0, 3.0, 5.0), (3.0, 0.0));
        assert_eq!(blend(2.0, 1.0, 3.0, 5.0), (5.0, 0.0));
        assert_eq!(blend(0.0, 1.0, 3.0, 5.0), (4.0, 2.0));
        assert_eq!(positive_part(-1.0, 1.0), (0.0, 0.0));
        assert_eq!(positive_part(1.0, 1.0), (1.0, 1.0));
        for value in [-0.7, -0.2, 0.3, 0.8] {
            assert_close(
                slope(|v| blend(v, 1.0, 3.0, 5.0).0, value),
                blend(value, 1.0, 3.0, 5.0).1,
            );
            assert_close(slope(|v| positive_part(v, 1.0).0, value), positive_part(value, 1.0).1);
        }
    }

    #[test]
    fn curves_pass_their_points() {
        let (x, y) = ([0.0, 1.0, 3.0], [0.0, 1.0, 5.0]);
        let sharp = Curve::new(&x, &y, Corners::Sharp, false);
        assert_eq!(
            [-1.0, 0.0, 0.5, 1.0, 2.0, 4.0].map(|x| sharp.at(x).0),
            [-1.0, 0.0, 0.5, 1.0, 3.0, 7.0]
        );
        let flat = Curve::new(&x, &y, Corners::Share(0.2), true);
        assert_close(flat.at(-1.0).0, 0.0);
        assert_close(flat.at(0.0).0, 0.05);
        assert_close(flat.at(1.0).0, 1.05);
        assert_close(flat.at(3.0).0, 4.8);
        assert_close(flat.at(9.0).0, 5.0);
        assert_eq!([-1.0, 0.0, 1.0, 3.0].map(|x| sharp.next_corner(x)), {
            [Some(0.0), Some(1.0), Some(3.0), None]
        });
        assert_eq!([0.0, 0.5, 1.0].map(|x| flat.next_corner(x)), [Some(0.2), Some(0.8), Some(1.2)]);
        for x in [-0.3, -0.1, 0.1, 0.5, 0.9, 1.1, 2.0, 2.7, 3.3, 3.5] {
            assert_close(slope(|x| flat.at(x).0, x), flat.at(x).1);
        }
    }
}
