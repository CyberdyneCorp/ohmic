//! The response of a lossy line to everything that happened before.
//!
//! The waveforms are straight lines between the points of the analysis, or
//! parabolas where the wave may arrive almost as sharp as it was sent, and their
//! convolution with the [`Kernel`] is integrated piece by piece. The older
//! a piece is, the less the kernel changes during it, so old pieces are joined:
//! of each only the integrals of the waveform times 1, `x` and `x^2` are kept.
//! They give the convolution with any parabola exactly. So the number of pieces
//! grows with the logarithm of the time, apart from those that have not arrived
//! at the other end and therefore must stay as they are.
//!
//! The equal sections of a line share one past: the kernel, whose values cost the
//! most time, is the same for all of them.

use super::kernel::{Kernel, nodes};
use super::track::Arch;

/// The length of a joined piece as a share of its age. The error is of the
/// fourth order for smooth waveforms.
const RESOLUTION: f64 = 0.1;

/// The voltages at both ends, then the currents into them in volts across the
/// unit of the kernel.
pub(super) type Signals = [f64; 4];

/// Integrals of each signal times 1, `x` and `x^2`, where `x` goes from -1 at the
/// beginning to 1 at the end.
type Moments = [Signals; 3];

/// Part of the waveforms.
#[derive(Clone, Debug)]
struct Piece {
    from: f64,
    to: f64,
    /// For each section.
    moments: Vec<Moments>,
    /// Whether the piece is more than one step.
    joined: bool,
}

/// What `known` gets from `signals` with these factors for `own`, `wave` and `drop`.
fn add_known(known: &mut [f64; 2], [own, wave, drop]: [f64; 3], signals: &Signals) {
    for (end, known) in known.iter_mut().enumerate() {
        *known += own * signals[2 + end] + wave * signals[1 - end] + drop * signals[3 - end];
    }
}

impl Piece {
    fn line(from: f64, to: f64, first: &[Signals], last: &[Signals]) -> Self {
        let length = to - from;
        let moments = first.iter().zip(last).map(|(first, last)| {
            let mean = std::array::from_fn(|k| length * f64::midpoint(first[k], last[k]));
            let slope = std::array::from_fn(|k| length * (last[k] - first[k]) / 6.0);
            [mean, slope, mean.map(|mean: f64| mean / 3.0)]
        });
        Self { from, to, moments: moments.collect(), joined: false }
    }

    /// Bends the lines to parabolas, which are higher by this much in the middle.
    fn arch(&mut self, arches: &[Signals]) {
        // Integrals of `1 - x^2` times 1 and `x^2`.
        let [mean, square] = [2.0 / 3.0, 2.0 / 15.0].map(|share| share * (self.to - self.from));
        for (moments, arches) in self.moments.iter_mut().zip(arches) {
            for (k, arch) in arches.iter().enumerate() {
                moments[0][k] += mean * arch;
                moments[2][k] += square * arch;
            }
        }
    }

    /// Makes `next`, which follows, a part of this piece.
    fn join(&mut self, next: &Self) {
        let (from, to) = (self.from, next.to);
        // The `x` of a part is `shift + scale x` in the whole.
        let [first, second] = [&*self, next].map(|part| {
            let shift = (part.from - from - (to - part.to)) / (to - from);
            (shift, (part.to - part.from) / (to - from))
        });
        for (own, next) in self.moments.iter_mut().zip(&next.moments) {
            let mut moments = [Signals::default(); 3];
            for ((shift, scale), [m0, m1, m2]) in [(first, &*own), (second, next)] {
                for k in 0..4 {
                    moments[0][k] += m0[k];
                    moments[1][k] += shift * m0[k] + scale * m1[k];
                    moments[2][k] +=
                        shift * shift * m0[k] + 2.0 * shift * scale * m1[k] + scale * scale * m2[k];
                }
            }
            *own = moments;
        }
        (self.to, self.joined) = (to, true);
    }

    /// Three times, and for each the factors of the moments in the weight that a
    /// signal has there.
    fn samples(&self) -> [(f64, [f64; 3]); 3] {
        let middle = f64::midpoint(self.from, self.to);
        [(self.from, [0.0, -0.5, 0.5]), (middle, [1.0, 0.0, -1.0]), (self.to, [0.0, 0.5, 0.5])]
    }
}

/// What arrives at each end, apart from the sharp pulses.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Arrivals {
    /// The part that is known, in volts, for each section.
    pub(super) known: Vec<[f64; 2]>,
    /// The factor on the new current of the same end.
    pub(super) own: f64,
    /// The factors on the new voltage and current of the other end.
    pub(super) far: [f64; 2],
    /// The factors on the arches of both, which arrive in the step that sends
    /// them if it is longer than the delay. They are zero for kernels without
    /// parabolas.
    pub(super) arch: [f64; 2],
}

impl Arrivals {
    /// What arrives at each end of a section, and the factors on the new voltage
    /// and current of the other end, if the present step has this arch.
    pub(super) fn of_section(&self, index: usize, arch: &Arch) -> ([f64; 2], [f64; 2]) {
        let mut known = self.known.get(index).copied().unwrap_or_default();
        if self.arch == [0.0; 2] {
            return (known, self.far);
        }
        let [wave, drop] = self.arch;
        add_known(&mut known, [0.0, wave, drop], &arch.known);
        (known, [0, 1].map(|k| arch.share.mul_add(self.arch[k], self.far[k])))
    }
}

/// The past of a lossy line, or of all sections of one.
#[derive(Clone, Debug)]
pub(super) struct Tail {
    kernel: Kernel,
    pieces: Vec<Piece>,
    /// The last point.
    time: f64,
    last: Vec<Signals>,
}

impl Tail {
    /// Sections that have been at rest, with all signals zero.
    pub(super) fn new(kernel: Kernel, sections: usize) -> Self {
        Self { kernel, pieces: Vec::new(), time: 0.0, last: vec![[0.0; 4]; sections] }
    }

    /// What arrives at `time`, which is after the last point.
    pub(super) fn arrivals(&self, time: f64) -> Arrivals {
        let mut known = vec![[0.0; 2]; self.last.len()];
        for piece in &self.pieces {
            let factors = self.factors(time, piece);
            for (known, moments) in known.iter_mut().zip(&piece.moments) {
                for (factors, moment) in factors.iter().zip(moments) {
                    add_known(known, *factors, moment);
                }
            }
        }
        let (mut own, mut far, mut arch) = (0.0, [0.0; 2], [0.0; 2]);
        let height = if self.kernel.takes_parabolas() { 4.0 } else { 0.0 };
        self.add_line(time, self.time, time, |share, factors| {
            let before = factors.map(|factor| (1.0 - share) * factor);
            for (known, last) in known.iter_mut().zip(&self.last) {
                add_known(known, before, last);
            }
            own += share * factors[0];
            far[0] += share * factors[1];
            far[1] += share * factors[2];
            let height = height * share * (1.0 - share);
            arch[0] += height * factors[1];
            arch[1] += height * factors[2];
        });
        Arrivals { known, own, far, arch }
    }

    /// For each moment of a piece the factors of `own`, `wave` and `drop` in what
    /// arrives at `time`.
    fn factors(&self, time: f64, piece: &Piece) -> [[f64; 3]; 3] {
        let mut sums = [[0.0; 3]; 3];
        let mut add = |kernels: [f64; 3], weights: [f64; 3]| {
            for (sums, weight) in sums.iter_mut().zip(weights) {
                sums.iter_mut().zip(kernels).for_each(|(sum, kernel)| *sum += weight * kernel);
            }
        };
        if piece.joined {
            for (place, weights) in piece.samples() {
                let [wave, drop] = self.kernel.far(time - place - self.kernel.delay);
                add([self.kernel.own(time - place), wave, drop], weights);
            }
        } else {
            // A straight line follows from its mean and its slope, and a parabola
            // from its three polynomials of Legendre.
            let share_of_mean = 1.0 / (piece.to - piece.from);
            let has_arches = self.kernel.takes_parabolas();
            self.add_line(time, piece.from, piece.to, |share, kernels| {
                let x = 2.0 * share - 1.0;
                if has_arches {
                    let second = 1.5f64.mul_add(x * x, -0.5);
                    let weights = [2.5f64.mul_add(-second, 1.0), 3.0 * x, 7.5 * second];
                    add(kernels, weights.map(|weight| weight * share_of_mean));
                } else {
                    add(kernels, [share_of_mean, 3.0 * x * share_of_mean, 0.0]);
                }
            });
        }
        sums
    }

    /// Integrates over a straight line between two times. `add` gets places by
    /// their share of the way, and the factors for `own`, `wave` and `drop` there.
    fn add_line(&self, now: f64, from: f64, to: f64, mut add: impl FnMut(f64, [f64; 3])) {
        let delay = self.kernel.delay;
        let length = to - from;
        nodes(
            now - to,
            now - from,
            |age| self.kernel.own_end(age),
            |age, weight| {
                let place = now - age;
                add((place - from) / length, [weight * self.kernel.own(age), 0.0, 0.0]);
            },
        );
        let ages = [now - to - delay, now - from - delay].map(|age| age.max(0.0));
        nodes(
            ages[0],
            ages[1],
            |after| self.kernel.far_end(after),
            |after, weight| {
                let place = now - delay - after;
                let [wave, drop] = self.kernel.far(after);
                add((place - from) / length, [0.0, weight * wave, weight * drop]);
            },
        );
    }

    /// `arches` are those of [`Track`](super::track::Track), which only count for
    /// some kernels.
    pub(super) fn accept(&mut self, time: f64, signals: Vec<Signals>, arches: &[Signals]) {
        let mut piece = Piece::line(self.time, time, &self.last, &signals);
        if self.kernel.takes_parabolas() {
            piece.arch(arches);
        }
        self.pieces.push(piece);
        (self.time, self.last) = (time, signals);
        self.join_old_ones();
    }

    fn join_old_ones(&mut self) {
        let arriving = self.time - self.kernel.delay;
        let old = self.pieces.partition_point(|piece| piece.to <= arriving);
        let mut kept = 0;
        for index in 1..old {
            let (before, rest) = self.pieces.split_at_mut(index);
            let (last, next) = (&mut before[kept], &mut rest[0]);
            let longest = RESOLUTION * self.kernel.age(arriving - next.to);
            if next.to - last.from <= longest {
                last.join(next);
            } else {
                kept += 1;
                self.pieces.swap(kept, index);
            }
        }
        self.pieces.drain((kept + 1).min(old)..old);
    }
}

#[cfg(test)]
mod tests {
    use super::super::growth::Growth;
    use super::super::law::Telegraph;
    use super::*;

    const SKIN: Growth = Growth { skin: 0.3, ..Growth::NONE };
    const BOTH: Growth = Growth { skin: 0.02, leak: 0.03, cutoff: 1e6 };

    const LINES: [Telegraph; 5] = [
        Telegraph {
            resistance: 0.0,
            inductance: 2.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: SKIN,
        },
        Telegraph {
            resistance: 0.5,
            inductance: 2.0,
            conductance: 0.1,
            capacitance: 0.5,
            growth: BOTH,
        },
        Telegraph {
            resistance: 0.5,
            inductance: 2.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 30.0,
            inductance: 2.0,
            conductance: 0.1,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 3.0,
            inductance: 0.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
    ];

    fn signals(time: f64) -> Signals {
        let wave = |rate: f64| 1.0 - (rate * time).cos();
        [wave(1.0), wave(0.3), 0.5 * wave(0.7), wave(2.0)]
    }

    /// With and without joined pieces the sums are the same, and few pieces
    /// remain.
    #[test]
    fn joined_pieces_change_little() {
        for line in LINES {
            let kernel = Kernel::new(&line);
            let mut tail = Tail::new(kernel.clone(), 1);
            let mut plain = Vec::new();
            for step in 0..4000 {
                let (from, to) = (f64::from(step) * 0.02, f64::from(step + 1) * 0.02);
                tail.accept(to, vec![signals(to)], &[]);
                plain.push(Piece::line(from, to, &[signals(from)], &[signals(to)]));
            }
            assert!(tail.pieces.len() < 400, "{}", tail.pieces.len());
            let exact = Tail { pieces: plain, ..tail.clone() };
            let (found, expected) = (tail.arrivals(80.03), exact.arrivals(80.03));
            assert_eq!((found.own, found.far), (expected.own, expected.far));
            for (found, expected) in found.known[0].iter().zip(expected.known[0]) {
                assert!((found - expected).abs() < 1e-5, "{found} {expected} for {line:?}");
            }
        }
    }

    /// The new values count as the end of a straight line.
    #[test]
    fn a_step_gives_what_it_stands_for() {
        for line in LINES {
            let mut tail = Tail::new(Kernel::new(&line), 1);
            tail.accept(0.8, vec![signals(0.8)], &[]);
            tail.accept(1.0, vec![signals(1.0)], &[]);
            let (time, new) = (2.6, [0.3, -0.4, 2.0, 1.0]);
            let Arrivals { known, own, far, .. } = tail.arrivals(time);
            tail.accept(time, vec![new], &[]);
            // An end of the last piece just before `time` changes nothing.
            let later = tail.arrivals(time + 1e-12).known[0];
            let expected = [0, 1].map(|end| {
                known[0][end] + own * new[2 + end] + far[0] * new[1 - end] + far[1] * new[3 - end]
            });
            for (later, expected) in later.iter().zip(expected) {
                assert!((later - expected).abs() < 1e-5, "{later} {expected}");
            }
        }
    }
}
