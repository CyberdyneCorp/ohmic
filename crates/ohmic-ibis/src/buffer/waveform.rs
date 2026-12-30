//! A waveform between the points of its table.

/// A voltage over the time that is smooth between its points and has no hills that the table
/// does not have: F. N. Fritsch, R. E. Carlson, "Monotone piecewise cubic interpolation",
/// SIAM J. Numer. Anal. 17 (1980), with the slopes of F. N. Fritsch and J. Butland, SIAM J. Sci.
/// Stat. Comput. 5 (1984).
#[derive(Clone, Debug)]
pub(crate) struct Smooth {
    points: Vec<(f64, f64)>,
    slopes: Vec<f64>,
}

impl Smooth {
    /// From points whose times grow. The first and the last voltage are those at rest, so
    /// nothing moves there.
    pub(crate) fn new(points: Vec<(f64, f64)>) -> Self {
        let steps: Vec<[f64; 2]> = points
            .windows(2)
            .map(|pair| {
                let length = pair[1].0 - pair[0].0;
                [length, (pair[1].1 - pair[0].1) / length]
            })
            .collect();
        let inner = steps.windows(2).map(|pair| {
            let [[before, a], [after, b]] = [pair[0], pair[1]];
            if a * b <= 0.0 {
                return 0.0;
            }
            let share = (before + 2.0 * after) / (3.0 * (before + after));
            a * b / (share * b + (1.0 - share) * a)
        });
        let slopes = std::iter::once(0.0).chain(inner).chain(std::iter::once(0.0)).collect();
        Self { points, slopes }
    }

    pub(crate) fn times(&self) -> impl Iterator<Item = f64> {
        self.points.iter().map(|(time, _)| *time)
    }

    /// The first and the last voltage.
    pub(crate) fn ends(&self) -> [f64; 2] {
        let value = |point: Option<&(f64, f64)>| point.map_or(0.0, |(_, v)| *v);
        [value(self.points.first()), value(self.points.last())]
    }

    /// The voltage and its slope at a time.
    pub(crate) fn at(&self, time: f64) -> [f64; 2] {
        let next = self.points.partition_point(|(t, _)| *t <= time);
        if next == 0 || next == self.points.len() {
            let [first, last] = self.ends();
            return [if next == 0 { first } else { last }, 0.0];
        }
        let [(from, a), (to, b)] = [self.points[next - 1], self.points[next]];
        let [slope_a, slope_b] = [self.slopes[next - 1], self.slopes[next]];
        let length = to - from;
        let s = (time - from) / length;
        let secant = (b - a) / length;
        let square = 3.0 * secant - 2.0 * slope_a - slope_b;
        let cube = slope_a + slope_b - 2.0 * secant;
        let value = a + length * s * (slope_a + s * (square + s * cube));
        [value, slope_a + s * (2.0 * square + 3.0 * s * cube)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waveform_goes_through_its_points_without_new_hills() {
        let points = vec![(0.0, 0.0), (1.0, 0.0), (2.0, 1.0), (4.0, 3.0), (5.0, 3.0)];
        let smooth = Smooth::new(points.clone());
        for (time, value) in points {
            assert!((smooth.at(time)[0] - value).abs() < 1e-12);
        }
        let values: Vec<[f64; 2]> = (0..=500).map(|i| smooth.at(f64::from(i) / 100.0)).collect();
        assert!(values.windows(2).all(|pair| pair[1][0] >= pair[0][0] - 1e-12));
        for pair in values.windows(2) {
            let mean = f64::midpoint(pair[0][1], pair[1][1]);
            assert!((pair[1][0] - pair[0][0] - 0.01 * mean).abs() < 1e-5);
        }
        assert_eq!(smooth.at(9.0), [3.0, 0.0]);
    }
}
