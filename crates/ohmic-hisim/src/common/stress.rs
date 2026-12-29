//! The stress of the isolation around a transistor.
//!
//! Derived from `hsm2temp.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

/// Mean lengths of the diffusions in metres.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stress {
    /// Of the element, if it gives them.
    own: Option<f64>,
    /// That for which the parameters hold.
    reference: f64,
}

impl Stress {
    /// For the distances from a gate of `length` to the isolation: those of the
    /// card in `reference`, and `sa`, `sb` and the distance `sd` between
    /// `fingers` of the element.
    pub(crate) fn new(
        [first, second]: [f64; 2],
        length: f64,
        fingers: f64,
        [a, b, distance]: [f64; 3],
    ) -> Self {
        let half = 0.5 * length;
        let reference = 2.0 / (1.0 / (first + half) + 1.0 / (second + half));
        let applies = a > 0.0 && b > 0.0 && (fingers == 1.0 || (fingers > 1.0 && distance > 0.0));
        if !applies {
            return Self { own: None, reference };
        }
        let mut sum = 0.0;
        let mut offset = 0.0;
        let mut finger = 0.0;
        while finger < fingers {
            sum += 1.0 / (a + half + offset) + 1.0 / (b + half + offset);
            offset += distance + length;
            finger += 1.0;
        }
        Self { own: Some(2.0 * fingers / sum), reference }
    }

    /// The factor on a parameter, from the three parameters for it.
    pub(crate) fn factor(&self, [length, share, power]: [f64; 3]) -> f64 {
        let Some(own) = self.own else { return 1.0 };
        let share = 1.0 / (1.0 + share);
        let at = |distance: f64| 1.0 + share * (length / distance).powf(power);
        at(own) / at(self.reference)
    }
}
