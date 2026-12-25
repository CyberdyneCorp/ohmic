//! The current and charge of a pn junction, shared by every semiconductor model.

use std::f64::consts::E;

use crate::dual::Dual;

/// Exponents above this continue along the tangent, so that no bias overflows.
const LARGEST_EXPONENT: f64 = 150.0;

/// `exp(x)`, continued linearly for very large arguments.
pub(crate) fn exponential<const N: usize>(x: Dual<N>) -> Dual<N> {
    let slope = x.value.min(LARGEST_EXPONENT).exp();
    x.chain(slope * (1.0 + (x.value - LARGEST_EXPONENT).max(0.0)), slope)
}

/// Current of an ideal junction with saturation current `saturation` and
/// `scale` = emission coefficient times thermal voltage.
///
/// More than three `scale` into reverse, SPICE replaces the exponential by a
/// cubic that keeps a small slope for Newton iteration.
pub(crate) fn diffusion<const N: usize>(saturation: f64, scale: f64, v: Dual<N>) -> Dual<N> {
    if saturation == 0.0 {
        return Dual::constant(0.0);
    }
    if v.value < -3.0 * scale {
        return reverse(saturation, scale, v);
    }
    let x = v * (1.0 / scale);
    if x.value > 1.0 {
        return (exponential(x) - 1.0) * saturation;
    }
    x.chain(x.value.exp_m1() * saturation, x.value.exp() * saturation)
}

/// Current of a junction in reverse, `-saturation (1 + (3 scale / (e v))³)`.
fn reverse<const N: usize>(saturation: f64, scale: f64, v: Dual<N>) -> Dual<N> {
    let cube = (3.0 * scale / (E * v.value)).powi(3);
    v.chain(-saturation * (1.0 + cube), 3.0 * saturation * cube / v.value)
}

/// Avalanche breakdown of a junction.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Breakdown {
    /// Voltage, counted positive, where the exponential equals the saturation current.
    pub(crate) knee: f64,
    /// Breakdown emission coefficient times thermal voltage.
    pub(crate) scale: f64,
}

impl Breakdown {
    /// Chooses the knee so that `current` flows at `voltage`.
    ///
    /// A current below the saturation current would put the knee past
    /// `voltage`; as in SPICE, the knee then stays at `voltage`.
    pub(crate) fn new(voltage: f64, current: f64, saturation: f64, scale: f64) -> Self {
        let shift = scale * (current / saturation).ln().max(0.0);
        Self { knee: (voltage - shift).max(0.0), scale }
    }

    /// Current of a junction that breaks down.
    pub(crate) fn diffusion<const N: usize>(
        self,
        saturation: f64,
        scale: f64,
        v: Dual<N>,
    ) -> Dual<N> {
        if v.value >= -self.knee {
            return diffusion(saturation, scale, v);
        }
        let avalanche = exponential((v + self.knee) * (-1.0 / self.scale)) - 1.0;
        reverse(saturation, scale, v) - avalanche * saturation
    }
}

/// Charge of the depletion layer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Depletion {
    /// Zero-bias capacitance in farads.
    pub(crate) capacitance: f64,
    /// Built-in potential in volts.
    pub(crate) potential: f64,
    /// Grading coefficient.
    pub(crate) grading: f64,
    /// Above this fraction of the potential the capacitance continues linearly.
    pub(crate) knee: f64,
}

impl Depletion {
    /// The charge at `v`.
    pub(crate) fn charge<const N: usize>(&self, v: Dual<N>) -> Dual<N> {
        if self.capacitance == 0.0 {
            return Dual::constant(0.0);
        }
        let (charge, capacitance) = self.at(v.value);
        v.chain(charge, capacitance)
    }

    /// Charge and capacitance at `v`.
    fn at(&self, v: f64) -> (f64, f64) {
        let Self { capacitance: zero_bias, potential, grading, knee } = *self;
        let below = |v: f64| {
            // (1 - (1 - v/pb)^(1 - m)) / (1 - m), accurate for small v.
            let log = (-v / potential).ln_1p();
            let area = -((1.0 - grading) * log).exp_m1() / (1.0 - grading);
            (zero_bias * potential * area, zero_bias * (-grading * log).exp())
        };
        let start = knee * potential;
        if v < start {
            return below(v);
        }
        let (charge, capacitance) = below(start);
        let slope = capacitance * grading / (potential * (1.0 - knee));
        let past = v - start;
        (charge + past * (capacitance + 0.5 * slope * past), capacitance + slope * past)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VT: f64 = 0.025_865;

    fn at(v: f64) -> Dual<1> {
        Dual::variables([v])[0]
    }

    #[test]
    fn diode_equation() {
        let i = diffusion(1e-14, VT, at(0.6));
        assert!((i.value - 1e-14 * ((0.6 / VT).exp() - 1.0)).abs() < 1e-12 * i.value);
        assert!((i.slope[0] * VT / i.value - 1.0).abs() < 1e-9);
        assert_eq!(diffusion(1e-14, VT, at(0.0)).value, 0.0);
        assert!((diffusion(1e-14, VT, at(-50.0)).value / -1e-14 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_pieces_join() {
        let breakdown = Breakdown::new(6.0, 1e-3, 1e-14, VT);
        for edge in [-3.0 * VT, VT, LARGEST_EXPONENT * VT, -breakdown.knee] {
            let step = 1e-12 * edge.abs();
            let low = breakdown.diffusion(1e-14, VT, at(edge - step));
            let high = breakdown.diffusion(1e-14, VT, at(edge + step));
            let size = low.value.abs().max(high.value.abs());
            assert!((low.value - high.value).abs() < 1e-8 * size, "{edge}");
        }
    }

    #[test]
    fn breakdown_passes_through_the_specified_point() {
        let breakdown = Breakdown::new(6.0, 1e-3, 1e-14, 1.5 * VT);
        assert!((breakdown.diffusion(1e-14, VT, at(-6.0)).value / -1e-3 - 1.0).abs() < 1e-6);
        assert_eq!(Breakdown::new(6.0, 1e-20, 1e-14, VT).knee, 6.0);
    }

    #[test]
    fn depletion_capacitance_follows_the_grading_law() {
        let layer = Depletion { capacitance: 2e-12, potential: 0.8, grading: 0.4, knee: 0.5 };
        let reverse = layer.charge(at(-5.0));
        assert!((reverse.slope[0] / (2e-12 * (1.0 + 5.0 / 0.8f64).powf(-0.4)) - 1.0).abs() < 1e-12);
        assert_eq!(layer.charge(at(0.0)).value, 0.0);
        let (low, high) = (layer.charge(at(0.4 - 1e-9)), layer.charge(at(0.4 + 1e-9)));
        assert!((low.slope[0] / high.slope[0] - 1.0).abs() < 1e-7);
        assert!((low.value / high.value - 1.0).abs() < 1e-7);
        // SPICE: C = CJ (1 - FC)^-(1+M) (1 - FC (1+M) + M V / VJ)
        let expected = 2e-12 * 0.5f64.powf(-1.4) * (1.0 - 0.5 * 1.4 + 0.4 * 0.7 / 0.8);
        assert!((layer.charge(at(0.7)).slope[0] / expected - 1.0).abs() < 1e-12);
    }
}
