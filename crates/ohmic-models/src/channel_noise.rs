//! Thermal noise of a field-effect channel, shared by `J` and `M`.

/// Channel thermal noise: the formula for saturation, or one for every region.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChannelNoise {
    /// Whether the noise follows the channel charge (`nlev=3`).
    pub(crate) by_region: bool,
    /// Coefficient of the formula for every region.
    pub(crate) coefficient: f64,
}

impl ChannelNoise {
    /// Equivalent noise conductance: the density divided by `4kT`.
    ///
    /// `beta` includes the channel-length modulation, `drive` is the gate
    /// voltage above threshold and `pinched` the part of the saturation voltage
    /// that `vds` reaches.
    pub(crate) fn conductance(self, gm: f64, beta: f64, drive: f64, pinched: f64) -> f64 {
        if !self.by_region {
            return 2.0 / 3.0 * gm.abs();
        }
        if drive <= 0.0 {
            return 0.0;
        }
        // Share of the channel that is not yet saturated: 1 at vds = 0, 0 in saturation.
        let alpha = (1.0 - pinched).max(0.0);
        let shape = (1.0 + alpha + alpha * alpha) / (1.0 + alpha);
        2.0 / 3.0 * beta * drive * shape * self.coefficient
    }
}
