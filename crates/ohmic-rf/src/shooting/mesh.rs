//! The time steps of a period.

/// Fewest steps between two corners. The error estimate needs three.
const FEWEST_STEPS: usize = 4;
/// Corners closer than this share of the period are one.
const SPACING: f64 = 1e-10;
/// The shortest step as a share of the period.
const SHORTEST: f64 = 1e-13;
/// Most pieces that one refinement makes of a step.
const MOST_PIECES: f64 = 16.0;
/// Refinement aims below the tolerance by this factor in the step.
const MARGIN: f64 = 1.5;

/// One step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Step {
    /// Its length as a share of the period. Steps of the same stretch have
    /// exactly the same length, so that linear circuits keep their factors.
    pub(crate) width: f64,
    /// Whether it begins at a corner, across which nothing is smooth.
    pub(super) at_corner: bool,
}

/// The steps of a period, as shares of it, so that they stretch with the
/// unknown period of an oscillator.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mesh {
    steps: Vec<Step>,
}

impl Mesh {
    /// Lays out `points` steps or more. The corners, in ascending order, each
    /// lie at the end of a step.
    pub(super) fn new(corners: &[f64], points: usize) -> Self {
        let mut mesh = Self { steps: Vec::with_capacity(points) };
        let mut from = 0.0;
        for &to in corners.iter().chain(&[1.0]) {
            let is_apart = to - from > SPACING && (1.0 - to > SPACING || to >= 1.0);
            if !is_apart {
                continue;
            }
            let length = to - from;
            // The small part keeps rounding errors from adding a step.
            let count = ((length * points as f64 - 1e-6).ceil() as usize).max(FEWEST_STEPS);
            let width = length / count as f64;
            mesh.steps.extend((0..count).map(|k| Step { width, at_corner: k == 0 }));
            from = to;
        }
        mesh
    }

    pub(crate) fn len(&self) -> usize {
        self.steps.len()
    }

    pub(crate) fn step(&self, index: usize) -> Step {
        self.steps[index]
    }

    /// Where each step begins.
    pub(crate) fn starts(&self) -> Vec<f64> {
        let mut at = 0.0;
        let mut starts = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            starts.push(at);
            at += step.width;
        }
        starts
    }

    /// The length of the shortest step.
    pub(super) fn shortest(&self) -> f64 {
        self.steps.iter().map(|step| step.width).fold(1.0, f64::min)
    }

    /// Divides every step in two, the first of which takes the share `first`.
    pub(crate) fn divided(&self, first: f64) -> Self {
        let divide = |&Step { width, at_corner }: &Step| {
            let ahead = first * width;
            [Step { width: ahead, at_corner }, Step { width: width - ahead, at_corner: false }]
        };
        Self { steps: self.steps.iter().flat_map(divide).collect() }
    }

    /// Halves a step. Returns false if it is too short for that.
    pub(super) fn halve(&mut self, index: usize) -> bool {
        let Step { width, at_corner } = self.steps[index];
        if width < 2.0 * SHORTEST {
            return false;
        }
        let half = Step { width: 0.5 * width, at_corner };
        self.steps[index] = Step { at_corner: false, ..half };
        self.steps.insert(index, half);
        true
    }

    /// Divides the steps so that an error `excess` times too large comes down
    /// to the tolerance. `local` has the error that each step adds. This falls
    /// with the third power of the step, and the sum with the second. Each step
    /// becomes `fewest` pieces or more.
    pub(crate) fn refined(&self, local: &[f64], excess: f64, fewest: f64) -> Self {
        let largest = local.iter().copied().fold(f64::MIN_POSITIVE, f64::max);
        let pieces = |error: f64| {
            let wanted = MARGIN * excess.sqrt() * (error / largest).cbrt();
            wanted.ceil().clamp(fewest, MOST_PIECES)
        };
        let mut steps = Vec::with_capacity(2 * self.steps.len());
        for (step, &error) in self.steps.iter().zip(local) {
            let count = pieces(error);
            let width = step.width / count;
            let first = steps.len();
            steps.extend((0..count as usize).map(|_| Step { width, at_corner: false }));
            steps[first].at_corner = step.at_corner;
        }
        Self { steps }
    }

    /// Three nodes near a step on the same side of all corners, with weights
    /// for the integral over the step, which is exact for parabolas. Node `k`
    /// is the start of step `k`. A node at a corner only serves the steps before
    /// it: a current may jump there.
    pub(super) fn quadrature(&self, index: usize) -> ([usize; 3], [f64; 3]) {
        let first = if self.steps[index].at_corner {
            index + 1
        } else if self.steps[index - 1].at_corner {
            index
        } else {
            index - 1
        };
        let nodes = [first, first + 1, first + 2];
        // Places from the start of the step, in units of its length.
        let scale = self.steps[index].width.recip();
        let place = |node: usize| {
            let between = |from: usize, to: usize| -> f64 {
                self.steps[from..to].iter().map(|step| scale * step.width).sum()
            };
            if node < index { -between(node, index) } else { between(index, node) }
        };
        let places = nodes.map(place);
        let weight = |at: usize| {
            let (a, b) = (places[(at + 1) % 3], places[(at + 2) % 3]);
            let value = 1.0 / 3.0 - 0.5 * (a + b) + a * b;
            value / ((places[at] - a) * (places[at] - b))
        };
        (nodes, [weight(0), weight(1), weight(2)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(mesh: &Mesh) -> Vec<f64> {
        mesh.starts().iter().zip(&mesh.steps).map(|(start, step)| start + step.width).collect()
    }

    #[test]
    fn steps_end_at_corners() {
        let mesh = Mesh::new(&[0.25, 0.250_000_000_001, 0.3], 100);
        assert_eq!(mesh.len(), 100);
        for corner in [0.25, 0.3, 1.0] {
            assert!(ends(&mesh).iter().any(|end| (end - corner).abs() < 1e-14), "{corner}");
        }
        let corners = mesh.steps.iter().filter(|step| step.at_corner).count();
        assert_eq!(corners, 3);
        assert_eq!(Mesh::new(&[], 7).len(), 7);
        assert_eq!(Mesh::new(&[1e-12, 1e-6, 1.0 - 1e-12], 5).len(), 9);
    }

    #[test]
    fn halving_stops_at_the_shortest_step() {
        let mut mesh = Mesh::new(&[], 4);
        let mut count = 0;
        while mesh.halve(1) {
            count += 1;
        }
        assert!((30..60).contains(&count), "{count}");
        assert_eq!(mesh.steps.iter().filter(|step| step.at_corner).count(), 1);
        assert!((ends(&mesh).last().unwrap() - 1.0).abs() < 1e-14);
    }

    #[test]
    fn refinement_spreads_the_error_evenly() {
        let mesh = Mesh::new(&[0.5], 8);
        let local = [8.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let fine = mesh.refined(&local, 9.0, 1.0);
        // 1.5 x 3 pieces for the largest error, half as many for an eighth.
        assert_eq!(fine.len(), 5 + 3 + 1 + 5 * 3);
        assert!(fine.step(0).at_corner && fine.step(12).at_corner && !fine.step(1).at_corner);
        assert_eq!(mesh.refined(&local, 9.0, 2.0).len(), 5 + 3 + 2 + 5 * 3);
    }

    #[test]
    fn quadrature_is_exact_for_parabolas() {
        let local = [1.0, 0.1, 1.0, 0.0, 0.5, 1.0, 1.0, 0.0, 1.0, 0.3];
        let mesh = Mesh::new(&[0.4], 10).refined(&local, 9.0, 1.0);
        let starts: Vec<f64> = mesh.starts().into_iter().chain([1.0]).collect();
        for (index, step) in mesh.steps.iter().enumerate() {
            let (nodes, weights) = mesh.quadrature(index);
            let value = |t: f64| 2.0 - 3.0 * t + 5.0 * t * t;
            let integral = |t: f64| 2.0 * t - 1.5 * t * t + 5.0 / 3.0 * t * t * t;
            let sum: f64 = nodes.iter().zip(weights).map(|(&k, w)| w * value(starts[k])).sum();
            let exact = integral(starts[index + 1]) - integral(starts[index]);
            assert!((step.width * sum - exact).abs() < 1e-13, "{index}");
        }
    }
}
