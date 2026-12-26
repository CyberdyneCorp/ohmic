//! The time steps of a period.

/// Fewest steps between two corners. The error estimate needs three.
const FEWEST_STEPS: usize = 4;
/// Corners closer than this share of the period are one.
const SPACING: f64 = 1e-10;
/// How far an unknown may move in a step of a mesh that follows the waveforms,
/// as a share of its swing.
const LARGEST_MOVE: f64 = 0.02;
/// How much longer steps of such a mesh get with the distance from a short one,
/// as a share of this distance. An edge that moves a little then stays among short steps.
const GROWTH: f64 = 0.1;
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

    /// The mesh for a period without corners whose waveforms move by the shares
    /// `moves` of their swing in the steps of this one. It has `points` steps
    /// or more, which are even but for edges.
    pub(super) fn following(&self, moves: &[f64], points: usize) -> Self {
        let wanted = |(step, moved): (&Step, &f64)| {
            let edge = step.width * LARGEST_MOVE / moved.max(f64::MIN_POSITIVE);
            edge.clamp(2.0 * SHORTEST, (points as f64).recip())
        };
        let mut widths: Vec<f64> = self.steps.iter().zip(moves).map(wanted).collect();
        // Twice around, as the period goes on from its end to its start.
        let count = widths.len();
        let mut limit = |at: usize, beside: usize| {
            let most = widths[beside] + GROWTH * self.steps[beside].width;
            widths[at] = widths[at].min(most);
        };
        (0..2 * count).for_each(|k| limit((k + 1) % count, k % count));
        (0..2 * count).rev().for_each(|k| limit(k % count, (k + 1) % count));

        let shares = || self.steps.iter().zip(&widths).map(|(step, width)| step.width / width);
        let total: f64 = shares().sum();
        // The small part keeps rounding errors from adding a step.
        let pieces = (total - 1e-6).ceil();
        let mut ends = Vec::with_capacity(pieces as usize);
        let (mut start, mut done) = (0.0, 0.0);
        for (step, share) in self.steps.iter().zip(shares()) {
            loop {
                let next = (ends.len() + 1) as f64 / pieces * total;
                if next > done + share || ends.len() + 1 >= pieces as usize {
                    break;
                }
                ends.push(start + step.width * (next - done) / share);
            }
            start += step.width;
            done += share;
        }
        ends.push(1.0);
        let starts = std::iter::once(0.0).chain(ends.iter().copied());
        let widths = ends.iter().zip(starts).map(|(end, start)| end - start);
        Self {
            steps: widths.enumerate().map(|(k, width)| Step { width, at_corner: k == 0 }).collect(),
        }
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
        let pieces: Vec<usize> = local.iter().map(|&error| pieces(error) as usize).collect();
        self.split(&pieces)
    }

    /// Divides each step into equal `pieces`, of which there is at least one.
    pub(super) fn split(&self, pieces: &[usize]) -> Self {
        let mut steps = Vec::with_capacity(pieces.iter().sum());
        for (step, &count) in self.steps.iter().zip(pieces) {
            let width = step.width / count as f64;
            let first = steps.len();
            steps.extend((0..count).map(|_| Step { width, at_corner: false }));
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
    fn splitting_keeps_the_corners() {
        let mesh = Mesh::new(&[0.5], 8);
        let fine = mesh.split(&[1, 1, 1, 1, 3, 1, 1, 1]);
        assert_eq!(fine.len(), 10);
        assert_eq!(fine.starts()[..5], mesh.starts()[..5]);
        let corners = |mesh: &Mesh| mesh.steps.iter().filter(|step| step.at_corner).count();
        assert_eq!(corners(&fine), corners(&mesh));
        assert!(fine.step(4).at_corner && !fine.step(5).at_corner);
        assert!((ends(&fine).last().unwrap() - 1.0).abs() < 1e-14);
    }

    #[test]
    fn steps_follow_an_edge() {
        // Half of the swing in the third step.
        let even = Mesh::new(&[], 100);
        assert_eq!(even.following(&[0.01; 100], 100).len(), 100);
        let mut moves = [0.0; 100];
        moves[2] = 0.5;
        let mesh = even.following(&moves, 100);
        let starts = mesh.starts();
        let within = starts.iter().filter(|start| (0.02..0.03).contains(*start)).count();
        assert!((25..=26).contains(&within), "{within}");
        let widths: Vec<f64> = mesh.steps.iter().map(|step| step.width).collect();
        let pairs = widths.iter().zip(widths.iter().cycle().skip(1));
        assert!(widths.iter().all(|&width| width > 0.0 && width < 0.010_1));
        // Those beside the edge are short, too, also across the end.
        let growth = pairs.map(|(a, b)| f64::max(a / b, b / a)).fold(0.0, f64::max);
        assert!(growth < 4.0 && widths[0] < 0.004, "{growth} {widths:?}");
        assert!((ends(&mesh).last().unwrap() - 1.0).abs() < 1e-14);
        assert_eq!(mesh.steps.iter().filter(|step| step.at_corner).count(), 1);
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
