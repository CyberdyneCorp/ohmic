//! The telegraph equations for one frequency.
//!
//! A line with the impedance `Z(s) = R + s L` in series and the admittance
//! `Y(s) = G + s C` across, both for its whole length, sends waves that change
//! by `P = exp(-theta)` from end to end, with `theta = sqrt(Z Y)`. With both
//! currents flowing into the line, its two ends obey
//!
//! - `(1 + P) (v1 - v2) = Z (1 - P) / theta (i1 - i2)`
//! - `(1 + P) (i1 + i2) = Y (1 - P) / theta (v1 + v2)`
//!
//! These have no pole at any frequency, are independent of each other also at
//! rest and without losses, and stay finite however strong the losses are. Losses
//! that [grow](super::growth) with the frequency are more terms of `Z` and `Y`.

use num_complex::Complex64;

use super::growth::{self, Growth};

/// Below this `(1 - exp(-theta)) / theta` is found by its series.
const SMALL: f64 = 0.1;

/// A line by its totals from end to end.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Telegraph {
    /// Ohms.
    pub(super) resistance: f64,
    /// Henries.
    pub(super) inductance: f64,
    /// Siemens.
    pub(super) conductance: f64,
    /// Farads. With losses of the dielectric, those at the highest frequencies.
    pub(super) capacitance: f64,
    /// Losses that grow with the frequency.
    pub(super) growth: Growth,
}

/// The two equations at one frequency. For `v1`, `v2`, `i1` and `i2` with these
/// factors each gives zero.
pub(super) type Rows<T> = [[T; 4]; 2];

impl Telegraph {
    pub(super) fn lossless(impedance: f64, delay: f64) -> Self {
        let (inductance, capacitance) = (impedance * delay, delay / impedance);
        Self { resistance: 0.0, inductance, conductance: 0.0, capacitance, growth: Growth::NONE }
    }

    /// One of `sections` equal pieces.
    pub(super) fn shortened(&self, sections: f64) -> Self {
        Self {
            resistance: self.resistance / sections,
            inductance: self.inductance / sections,
            conductance: self.conductance / sections,
            capacitance: self.capacitance / sections,
            growth: self.growth.scaled(1.0 / sections),
        }
    }

    /// Between the capacitance at the highest frequencies, which this type has,
    /// and the nominal one, which users give.
    pub(super) fn with_nominal_capacitance(&self) -> Self {
        Self { capacitance: self.capacitance + self.growth.storage(), ..self.clone() }
    }

    /// The way back.
    pub(super) fn from_nominal(nominal: &Self) -> Self {
        Self { capacitance: nominal.capacitance - nominal.growth.storage(), ..nominal.clone() }
    }

    /// Whether the line changes with time.
    pub(super) const fn is_reactive(&self) -> bool {
        self.capacitance > 0.0
    }

    /// Whether the response over time is known for this mixture.
    pub(super) const fn is_supported(&self) -> bool {
        if !self.growth.is_none() {
            self.capacitance > 0.0 && self.inductance > 0.0
        } else if self.capacitance > 0.0 {
            self.inductance > 0.0 || self.resistance > 0.0
        } else {
            self.inductance == 0.0 && self.resistance > 0.0 && self.conductance > 0.0
        }
    }

    /// Whether the currents at rest must cancel, with an impedance that has no
    /// limit at rest.
    pub(super) const fn blocks_even_current(&self) -> bool {
        self.conductance == 0.0 && (self.resistance > 0.0 || !self.growth.is_none())
    }

    /// What the two equations hold while the line comes to rest: the flux by the
    /// difference of its currents, and the charge by the sum of its voltages.
    pub(super) fn storage(&self) -> [f64; 2] {
        let theta = (self.resistance * self.conductance).sqrt();
        [self.inductance, self.capacitance].map(|total| total * decline(theta.into()).re)
    }

    /// The voltage at each end that a steady state with these voltages and
    /// currents sends there, `P v2 + Z0 (i1 + P i2)` at the first end.
    pub(super) fn steady(&self, voltages: [f64; 2], currents: [f64; 2]) -> [f64; 2] {
        let theta = (self.resistance * self.conductance).sqrt();
        let share = (-theta).exp();
        let [first, second] = currents;
        // Odd currents meet a finite resistance, whatever the losses are.
        let odd = self.resistance * decline(theta.into()).re * (first - second) / 2.0;
        let even = if self.blocks_even_current() {
            0.0
        } else if self.conductance > 0.0 {
            let impedance = (self.resistance / self.conductance).sqrt();
            impedance * (1.0 + share) * (first + second) / 2.0
        } else {
            (self.inductance / self.capacitance).sqrt() * (first + second)
        };
        [share * voltages[1] + odd + even, share * voltages[0] - odd + even]
    }

    /// The equations at the angular frequency `omega`.
    pub(super) fn rows(&self, omega: f64) -> Rows<Complex64> {
        let Modes { both, series, shunt } = self.modes(omega);
        [[both, -both, -series, series], [shunt, shunt, -both, -both]]
    }

    /// The densities of the noise in both equations at the angular frequency
    /// `omega`, for `thermal = 4 k T`.
    ///
    /// Two ends at opposite voltages see a line of half the length that is
    /// shorted, and two at the same voltage one that is open. Each of these has
    /// the noise of a resistance equal to the real part of its impedance, and
    /// they do not depend on each other.
    pub(super) fn noise(&self, omega: f64, thermal: f64) -> [f64; 2] {
        if self.resistance == 0.0 && self.conductance == 0.0 && self.growth.is_none() {
            // Rounding would leave something of nothing.
            return [0.0; 2];
        }
        let Modes { both, series, shunt } = self.modes(omega);
        [series, shunt].map(|part| (2.0 * thermal * both.norm_sqr() * (part / both).re).max(0.0))
    }

    fn modes(&self, omega: f64) -> Modes {
        let mut series = Complex64::new(self.resistance, omega * self.inductance);
        let mut shunt = Complex64::new(self.conductance, omega * self.capacitance);
        if !self.growth.is_none() && omega != 0.0 {
            let s = Complex64::new(0.0, omega);
            series += self.growth.skin * growth::skin(s);
            shunt += self.growth.leak * growth::polarization(s, self.growth.cutoff);
            let [more_series, more_shunt] = &self.growth.relaxations;
            series += growth::relaxed(more_series, s);
            shunt += growth::relaxed(more_shunt, s);
        }
        let theta = series.sqrt() * shunt.sqrt();
        let part = decline(theta);
        Modes { both: 1.0 + (-theta).exp(), series: series * part, shunt: shunt * part }
    }
}

/// `1 + P`, `Z (1 - P) / theta` and `Y (1 - P) / theta`.
struct Modes {
    both: Complex64,
    series: Complex64,
    shunt: Complex64,
}

/// `(1 - exp(-theta)) / theta`.
fn decline(theta: Complex64) -> Complex64 {
    if theta.norm() > SMALL {
        return (1.0 - (-theta).exp()) / theta;
    }
    // sum (-theta)^k / (k + 1)!
    (2..12).rev().fold(Complex64::ONE, |rest, k| 1.0 - theta / f64::from(k) * rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROWTH: Growth = Growth::new(0.4, 0.3, 2.0);

    const LINES: [Telegraph; 8] = [
        Telegraph {
            resistance: 0.0,
            inductance: 2.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 3.0,
            inductance: 2.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 3.0,
            inductance: 2.0,
            conductance: 0.7,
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
        Telegraph {
            resistance: 3.0,
            inductance: 0.0,
            conductance: 0.7,
            capacitance: 0.0,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 1e-6,
            inductance: 2.0,
            conductance: 1e-6,
            capacitance: 0.5,
            growth: Growth::NONE,
        },
        Telegraph {
            resistance: 0.0,
            inductance: 2.0,
            conductance: 0.0,
            capacitance: 0.5,
            growth: GROWTH,
        },
        Telegraph {
            resistance: 3.0,
            inductance: 2.0,
            conductance: 0.7,
            capacitance: 0.5,
            growth: GROWTH,
        },
    ];

    /// The equations agree with the usual form `v1 = A v2 - B i2`,
    /// `i1 = C v2 - D i2`.
    #[test]
    fn rows_are_those_of_the_chain_matrix() {
        for line in LINES {
            for omega in [1e-3, 0.1, 1.0, 7.0] {
                let s = Complex64::new(0.0, omega);
                let Growth { skin, leak, cutoff, .. } = line.growth;
                let f = omega / std::f64::consts::TAU;
                let z = line.resistance
                    + s * line.inductance
                    + skin * f.sqrt() * Complex64::new(1.0, 1.0);
                let y = line.conductance
                    + s * line.capacitance
                    + leak * growth::polarization(s, cutoff);
                let theta = (z * y).sqrt();
                let (a, sine) = (theta.cosh(), theta.sinh() / theta);
                for (v2, i2) in [(1.0, 0.0), (0.0, 1.0), (0.3, -2.0)] {
                    let ends = [
                        a * v2 - z * sine * i2,
                        Complex64::from(v2),
                        y * sine * v2 - a * i2,
                        Complex64::from(i2),
                    ];
                    for row in line.rows(omega) {
                        let sum: Complex64 = row.iter().zip(ends).map(|(k, x)| k * x).sum();
                        assert!(sum.norm() < 1e-11, "{line:?} at {omega}: {sum}");
                    }
                }
            }
        }
    }

    #[test]
    fn strong_losses_leave_two_separate_ends() {
        let line = Telegraph {
            resistance: 1e9,
            inductance: 0.0,
            conductance: 0.0,
            capacitance: 1e9,
            growth: Growth::NONE,
        };
        let [odd, even] = line.rows(1.0);
        let impedance = Complex64::new(0.0, 1.0).sqrt().inv();
        assert!((odd[0] - 1.0).norm() < 1e-12 && (odd[2] + impedance).norm() < 1e-12);
        assert!((even[0] * impedance - 1.0).norm() < 1e-12, "{even:?}");
    }

    #[test]
    fn a_steady_state_sends_itself() {
        // Both ends of each line obey the equations at rest.
        for line in LINES {
            let [odd, even] = line.rows(0.0).map(|row| row.map(|value| value.re));
            let (first, second) = (0.4, 1.7);
            // The voltages follow from the currents or the other way round.
            let voltages = if line.conductance > 0.0 {
                let sum = -(even[2] * first + even[3] * second) / even[0];
                let difference = -(odd[2] * first + odd[3] * second) / odd[0];
                [(sum + difference) / 2.0, (sum - difference) / 2.0]
            } else {
                [5.0 + line.resistance * first, 5.0]
            };
            let currents = if line.conductance > 0.0 { [first, second] } else { [first, -first] };
            let sent = line.steady(voltages, currents);
            for (sent, voltage) in sent.iter().zip(voltages) {
                assert!((sent - voltage).abs() < 1e-9 * voltage.abs(), "{line:?}: {sent}");
            }
        }
    }

    #[test]
    fn noise_at_rest_is_that_of_the_resistance() {
        // (1 + P)(v1 - v2) with 1 + P = 2 has four times the noise of R.
        let line = &LINES[1];
        let [odd, even] = line.noise(0.0, 1.0);
        assert!((odd / 4.0 - line.resistance).abs() < 1e-12 && even == 0.0, "{odd} {even}");
    }

    #[test]
    fn a_line_without_losses_has_no_noise() {
        let frequencies = [0.0, 0.3, 1.0, 3.0, 7.7, 1e3];
        assert!(frequencies.iter().all(|&omega| LINES[0].noise(omega, 1.0) == [0.0; 2]));
    }
}
