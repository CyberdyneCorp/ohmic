//! The response of a lossy line to everything that happened before.
//!
//! The waveforms are straight lines between the points of the analysis, and
//! their convolution with the [`Kernel`] is integrated piece by piece. The older
//! a piece is, the less the kernel changes during it, so old pieces are joined:
//! of each only the integrals of the waveform times 1, `x` and `x^2` are kept.
//! They give the convolution with any parabola exactly. So the number of pieces
//! grows with the logarithm of the time, apart from those that have not arrived
//! at the other end and therefore must stay as they are.

use super::kernel::{Kernel, nodes};

/// The length of a joined piece as a share of its age. The error is of the
/// fourth order for smooth waveforms.
const RESOLUTION: f64 = 0.1;

/// The voltages at both ends, then the currents into them in volts across the
/// unit of the kernel.
pub(super) type Signals = [f64; 4];

/// Part of the waveforms.
#[derive(Clone, Copy, Debug)]
struct Piece {
    from: f64,
    to: f64,
    /// Integrals of each signal times 1, `x` and `x^2`, where `x` goes from -1
    /// at the beginning to 1 at the end.
    moments: [Signals; 3],
    /// Whether the waveforms are more than straight lines.
    joined: bool,
}

impl Piece {
    fn line(from: f64, to: f64, first: Signals, last: Signals) -> Self {
        let length = to - from;
        let mean = std::array::from_fn(|k| length * f64::midpoint(first[k], last[k]));
        let slope = std::array::from_fn(|k| length * (last[k] - first[k]) / 6.0);
        Self { from, to, moments: [mean, slope, mean.map(|mean| mean / 3.0)], joined: false }
    }

    /// The value of signal `k` at `time`, for a straight line.
    fn value(&self, k: usize, time: f64) -> f64 {
        let length = self.to - self.from;
        let x = (2.0 * time - self.from - self.to) / length;
        3.0f64.mul_add(self.moments[1][k] * x, self.moments[0][k]) / length
    }

    fn join(&self, next: &Self) -> Self {
        let (from, to) = (self.from, next.to);
        let mut moments = [Signals::default(); 3];
        for part in [self, next] {
            // The `x` of the part is `shift + scale x` in the whole.
            let shift = (part.from - from - (to - part.to)) / (to - from);
            let scale = (part.to - part.from) / (to - from);
            let [m0, m1, m2] = &part.moments;
            for k in 0..4 {
                moments[0][k] += m0[k];
                moments[1][k] += shift * m0[k] + scale * m1[k];
                moments[2][k] +=
                    shift * shift * m0[k] + 2.0 * shift * scale * m1[k] + scale * scale * m2[k];
            }
        }
        Self { from, to, moments, joined: true }
    }

    /// Three times, and the weight that each signal has there.
    fn samples(&self) -> [(f64, Signals); 3] {
        let [m0, m1, m2] = &self.moments;
        let middle = f64::midpoint(self.from, self.to);
        [
            (self.from, std::array::from_fn(|k| (m2[k] - m1[k]) / 2.0)),
            (middle, std::array::from_fn(|k| m0[k] - m2[k])),
            (self.to, std::array::from_fn(|k| (m2[k] + m1[k]) / 2.0)),
        ]
    }
}

/// What arrives at each end, apart from the sharp pulses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Arrivals {
    /// The part that is known, in volts.
    pub(super) known: [f64; 2],
    /// The factor on the new current of the same end.
    pub(super) own: f64,
    /// The factors on the new voltage and current of the other end.
    pub(super) far: [f64; 2],
}

/// The past of a lossy line.
#[derive(Clone, Debug)]
pub(super) struct Tail {
    kernel: Kernel,
    pieces: Vec<Piece>,
    /// The last point.
    time: f64,
    last: Signals,
}

impl Tail {
    /// A line that has been at rest, with all signals zero.
    pub(super) const fn new(kernel: Kernel) -> Self {
        Self { kernel, pieces: Vec::new(), time: 0.0, last: [0.0; 4] }
    }

    /// What arrives at `time`, which is after the last point.
    pub(super) fn arrivals(&self, time: f64) -> Arrivals {
        let mut sum = Arrivals::default();
        for piece in &self.pieces {
            if piece.joined {
                for (place, weights) in piece.samples() {
                    let own = self.kernel.own(time - place);
                    let [wave, drop] = self.kernel.far(time - place - self.kernel.delay);
                    for (end, known) in sum.known.iter_mut().enumerate() {
                        *known += own * weights[2 + end]
                            + wave * weights[1 - end]
                            + drop * weights[3 - end];
                    }
                }
            } else {
                self.add_line(time, piece.from, piece.to, |_, place, factors| {
                    let [own, wave, drop] = factors;
                    for (end, known) in sum.known.iter_mut().enumerate() {
                        *known += own * piece.value(2 + end, place)
                            + wave * piece.value(1 - end, place)
                            + drop * piece.value(3 - end, place);
                    }
                });
            }
        }
        self.add_line(time, self.time, time, |share, _, [own, wave, drop]| {
            for (end, known) in sum.known.iter_mut().enumerate() {
                let rest = own * self.last[2 + end]
                    + wave * self.last[1 - end]
                    + drop * self.last[3 - end];
                *known += (1.0 - share) * rest;
            }
            sum.own += share * own;
            sum.far[0] += share * wave;
            sum.far[1] += share * drop;
        });
        sum
    }

    /// Integrates over a straight line between two times. `add` gets places by
    /// their share of the way and their time, and the factors for `own`, `wave`
    /// and `drop` there.
    fn add_line(&self, now: f64, from: f64, to: f64, mut add: impl FnMut(f64, f64, [f64; 3])) {
        let Kernel { delay, own_scale, far_scale, .. } = self.kernel;
        let length = to - from;
        nodes(now - to, now - from, own_scale, |age, weight| {
            let place = now - age;
            add((place - from) / length, place, [weight * self.kernel.own(age), 0.0, 0.0]);
        });
        let ages = [now - to - delay, now - from - delay].map(|age| age.max(0.0));
        nodes(ages[0], ages[1], far_scale, |after, weight| {
            let place = now - delay - after;
            let [wave, drop] = self.kernel.far(after);
            add((place - from) / length, place, [0.0, weight * wave, weight * drop]);
        });
    }

    pub(super) fn accept(&mut self, time: f64, signals: Signals) {
        self.pieces.push(Piece::line(self.time, time, self.last, signals));
        (self.time, self.last) = (time, signals);
        self.join_old_ones();
    }

    fn join_old_ones(&mut self) {
        let arriving = self.time - self.kernel.delay;
        let old = self.pieces.partition_point(|piece| piece.to <= arriving);
        let mut kept = 0;
        for index in 1..old {
            let (before, next) = (self.pieces[kept], self.pieces[index]);
            let longest = RESOLUTION * self.kernel.age(arriving - next.to);
            if next.to - before.from <= longest {
                self.pieces[kept] = before.join(&next);
            } else {
                kept += 1;
                self.pieces[kept] = next;
            }
        }
        self.pieces.drain((kept + 1).min(old)..old);
    }
}

#[cfg(test)]
mod tests {
    use super::super::law::Telegraph;
    use super::*;

    const LINES: [Telegraph; 3] = [
        Telegraph { resistance: 0.5, inductance: 2.0, conductance: 0.0, capacitance: 0.5 },
        Telegraph { resistance: 30.0, inductance: 2.0, conductance: 0.1, capacitance: 0.5 },
        Telegraph { resistance: 3.0, inductance: 0.0, conductance: 0.0, capacitance: 0.5 },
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
            let mut tail = Tail::new(kernel);
            let mut plain = Vec::new();
            for step in 0..4000 {
                let (from, to) = (f64::from(step) * 0.02, f64::from(step + 1) * 0.02);
                tail.accept(to, signals(to));
                plain.push(Piece::line(from, to, signals(from), signals(to)));
            }
            assert!(tail.pieces.len() < 400, "{}", tail.pieces.len());
            let exact = Tail { pieces: plain, ..tail.clone() };
            let (found, expected) = (tail.arrivals(80.03), exact.arrivals(80.03));
            assert_eq!((found.own, found.far), (expected.own, expected.far));
            for (found, expected) in found.known.iter().zip(expected.known) {
                assert!((found - expected).abs() < 1e-5, "{found} {expected} for {line:?}");
            }
        }
    }

    /// The new values count as the end of a straight line.
    #[test]
    fn a_step_gives_what_it_stands_for() {
        for line in LINES {
            let mut tail = Tail::new(Kernel::new(&line));
            tail.accept(0.8, signals(0.8));
            tail.accept(1.0, signals(1.0));
            let (time, new) = (2.6, [0.3, -0.4, 2.0, 1.0]);
            let Arrivals { known, own, far } = tail.arrivals(time);
            tail.accept(time, new);
            // An end of the last piece just before `time` changes nothing.
            let later = tail.arrivals(time + 1e-12).known;
            let expected = [0, 1].map(|end| {
                known[end] + own * new[2 + end] + far[0] * new[1 - end] + far[1] * new[3 - end]
            });
            for (later, expected) in later.iter().zip(expected) {
                assert!((later - expected).abs() < 1e-5, "{later} {expected}");
            }
        }
    }
}
