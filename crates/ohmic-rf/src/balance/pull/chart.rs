//! The points of the Smith chart, and the order to visit them in.

use num_complex::Complex64;
use ohmic_device::{Chart, PullRequest, PulledPort, Reflection, Spread};

/// Points closer than this are the same.
const SAME: f64 = 1e-9;

/// The value of a reflection coefficient.
pub(super) fn value(reflection: Reflection) -> Complex64 {
    polar(reflection.magnitude, reflection.degrees)
}

fn polar(magnitude: f64, degrees: f64) -> Complex64 {
    Complex64::from_polar(magnitude, degrees.to_radians())
}

/// The part of the chart that a request is about.
pub(super) struct Region {
    chart: Chart,
    first: Spread,
    second: Spread,
    /// Whether a point on the rim counts, where a source has no power to give.
    has_rim: bool,
}

impl Region {
    pub(super) fn new(request: &PullRequest) -> Self {
        Self {
            chart: request.chart,
            first: request.first,
            second: request.second,
            has_rim: request.pulled == PulledPort::Load,
        }
    }

    /// The points of the grid in the order of the results: the second coordinate
    /// varies fastest. A point that comes up again, as the center of a polar grid
    /// and the end of a full turn do, and one beyond the rim are left out.
    pub(super) fn points(&self) -> Vec<Complex64> {
        let mut points: Vec<Complex64> = Vec::new();
        for first in values(self.first) {
            for second in values(self.second) {
                let point = match self.chart {
                    Chart::Polar => polar(first, second),
                    Chart::Rectangular => Complex64::new(first, second),
                };
                let is_new = points.iter().all(|other| (other - point).norm() > SAME);
                if is_new && self.is_passive(point) {
                    points.push(point);
                }
            }
        }
        points
    }

    fn is_passive(&self, point: Complex64) -> bool {
        let size = point.norm();
        if self.has_rim { size <= 1.0 + SAME } else { size < 1.0 - SAME }
    }

    /// Whether the search for an optimum may go there: not beyond the ends of the
    /// grid.
    pub(super) fn contains(&self, point: Complex64) -> bool {
        let within = |value: f64, spread: Spread| {
            let (least, most) = (spread.start.min(spread.stop), spread.start.max(spread.stop));
            (least - SAME..=most + SAME).contains(&value)
        };
        let is_inside = match self.chart {
            Chart::Rectangular => within(point.re, self.first) && within(point.im, self.second),
            Chart::Polar => {
                let turn = point.arg().to_degrees();
                let first = self.second.start.min(self.second.stop);
                let turned = first + (turn - first).rem_euclid(360.0);
                let is_round = span(self.second) + spacing(self.second) >= 360.0 - SAME;
                let is_center = point.norm() <= SAME;
                within(point.norm(), self.first)
                    && (is_round || is_center || within(turned, self.second))
            }
        };
        is_inside && self.is_passive(point)
    }

    /// About half the distance of neighbours in the grid at a point.
    pub(super) fn half_step(&self, point: Complex64) -> f64 {
        let across = match self.chart {
            Chart::Rectangular => spacing(self.second),
            Chart::Polar => spacing(self.second).to_radians() * point.norm(),
        };
        0.5 * spacing(self.first).max(across)
    }
}

fn values(spread: Spread) -> impl Iterator<Item = f64> {
    let last = f64::from(spread.points.max(2) - 1);
    (0..spread.points).map(move |at| {
        let share = f64::from(at) / last;
        spread.start * (1.0 - share) + spread.stop * share
    })
}

fn span(spread: Spread) -> f64 {
    (spread.stop - spread.start).abs()
}

fn spacing(spread: Spread) -> f64 {
    span(spread) / f64::from(spread.points.max(2) - 1)
}

/// Which point each one starts from.
///
/// Every point follows its nearest neighbour among those closer to a match, where
/// the first solution is. The order does not depend on the number of threads, and
/// neither do the results.
pub(super) struct Order {
    /// The point that comes before, if there is one.
    pub(super) parents: Vec<Option<usize>>,
    /// The points that can be solved side by side, one group after another.
    pub(super) groups: Vec<Vec<usize>>,
}

impl Order {
    pub(super) fn new(points: &[Complex64]) -> Self {
        let mut sorted: Vec<usize> = (0..points.len()).collect();
        sorted.sort_by(|&a, &b| points[a].norm().total_cmp(&points[b].norm()));
        let mut parents = vec![None; points.len()];
        let mut depths = vec![0; points.len()];
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (position, &at) in sorted.iter().enumerate() {
            let distance = |other: usize| (points[other] - points[at]).norm();
            let inner = sorted[..position]
                .iter()
                .copied()
                .filter(|&other| points[other].norm() < points[at].norm() - SAME);
            // Of several that are as close, the first in the grid.
            let nearest = inner.reduce(|best, other| {
                let gain = distance(best) - distance(other);
                if gain > SAME || (gain > -SAME && other < best) { other } else { best }
            });
            parents[at] = nearest;
            depths[at] = nearest.map_or(0, |parent| depths[parent] + 1);
            if groups.len() <= depths[at] {
                groups.push(Vec::new());
            }
            groups[depths[at]].push(at);
        }
        groups.iter_mut().for_each(|group| group.sort_unstable());
        Self { parents, groups }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(chart: Chart, first: [f64; 3], second: [f64; 3], has_rim: bool) -> Region {
        let spread =
            |[points, start, stop]: [f64; 3]| Spread { points: points as u32, start, stop };
        Region { chart, first: spread(first), second: spread(second), has_rim }
    }

    #[test]
    fn a_polar_grid_has_its_center_and_the_end_of_a_turn_once() {
        let region = region(Chart::Polar, [3.0, 0.0, 1.0], [5.0, 0.0, 360.0], true);
        let points = region.points();
        assert_eq!(points.len(), 1 + 2 * 4);
        assert!((points[2] - Complex64::new(0.0, 0.5)).norm() < 1e-12);
        assert!(region.contains(Complex64::new(-0.3, -0.7)));
        assert!(!region.contains(Complex64::new(-0.8, -0.7)));
    }

    #[test]
    fn points_beyond_the_rim_are_left_out() {
        let grid = |has_rim| {
            region(Chart::Rectangular, [3.0, -1.0, 1.0], [3.0, -1.0, 1.0], has_rim).points().len()
        };
        assert_eq!((grid(true), grid(false)), (5, 1));
    }

    /// The other half of a chart, and a sector across the angle zero.
    #[test]
    fn a_search_stays_within_the_grid() {
        let sector = region(Chart::Polar, [3.0, 0.2, 0.8], [5.0, -40.0, 40.0], true);
        for (magnitude, degrees, inside) in
            [(0.5, 39.0, true), (0.5, -39.0, true), (0.5, 41.0, false), (0.1, 0.0, false)]
        {
            assert_eq!(sector.contains(polar(magnitude, degrees)), inside, "{degrees}");
        }
    }

    #[test]
    fn every_point_follows_a_neighbour_closer_to_the_center() {
        let points = region(Chart::Polar, [3.0, 0.0, 0.9], [8.0, 0.0, 315.0], true).points();
        let order = Order::new(&points);
        assert_eq!(order.groups.iter().map(Vec::len).collect::<Vec<_>>(), [1, 8, 8]);
        // Those of the outer ring follow the same phase of the inner one.
        assert!(order.parents[9..].iter().copied().eq((1..9).map(Some)));
        assert_eq!(order.parents[..2], [None, Some(0)]);
    }
}
