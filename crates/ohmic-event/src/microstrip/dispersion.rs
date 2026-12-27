//! How the impedance and the effective permittivity of one strip change with the
//! frequency.

use std::f64::consts::{PI, TAU};

use super::{LIGHT_SPEED, PERMEABILITY, Static, VACUUM_IMPEDANCE};

/// Whose formulas count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dispersion {
    /// M. Kirschning and R. H. Jansen, "Accurate model for effective dielectric
    /// constant of microstrip with validity up to millimetre-wave frequencies"
    /// (Electronics Letters 18, 1982), and with R. K. Hoffmann for the impedance
    /// (Electronics Letters 19, 1983).
    Kirschning,
    /// M. Kobayashi, "A dispersion formula satisfying recent requirements in
    /// microstrip CAD" (IEEE Trans. MTT 36, 1988).
    Kobayashi,
    /// E. Yamashita, K. Atsuki and T. Ueda, "An approximate dispersion formula of
    /// microstrip lines for computer-aided design" (IEEE Trans. MTT 27, 1979).
    Yamashita,
    /// The same paper of Hammerstad and Jensen as for the line at rest.
    Hammerstad,
    /// W. J. Getsinger, "Microstrip dispersion model" (IEEE Trans. MTT 21, 1973)
    /// and "Measurement and modeling of the apparent characteristic impedance of
    /// microstrip" (IEEE Trans. MTT 31, 1983).
    Getsinger,
    /// M. V. Schneider, "Microstrip dispersion" (Proceedings of the IEEE 60, 1972).
    Schneider,
    /// P. Pramanick and P. Bhartia, "An accurate description of dispersion in
    /// microstrip" (Microwave Journal, 1983).
    Pramanick,
}

impl Dispersion {
    /// In the order of the numbers that a netlist uses.
    pub(super) const ALL: [Self; 7] = [
        Self::Kirschning,
        Self::Kobayashi,
        Self::Yamashita,
        Self::Hammerstad,
        Self::Getsinger,
        Self::Schneider,
        Self::Pramanick,
    ];
}

/// A strip that these formulas change.
#[derive(Clone, Copy, Debug)]
pub(super) struct Strip {
    /// The width over the height.
    pub(super) u: f64,
    /// In metres.
    pub(super) height: f64,
    /// That of the substrate.
    pub(super) permittivity: f64,
    /// The strip at rest.
    pub(super) rest: Static,
}

impl Strip {
    /// The strip at `frequency`.
    pub(super) fn at(&self, law: Dispersion, frequency: f64) -> Static {
        // Without a substrate the wave is the same at every frequency.
        if self.permittivity - self.rest.effective <= 0.0 || self.rest.effective <= 1.0 {
            return self.rest;
        }
        match law {
            Dispersion::Kirschning => self.kirschning(frequency),
            Dispersion::Kobayashi => self.kobayashi(frequency),
            Dispersion::Yamashita => self.yamashita(frequency),
            Dispersion::Hammerstad => self.hammerstad(frequency),
            Dispersion::Getsinger => getsinger(self, self.rest.impedance, frequency),
            Dispersion::Schneider => self.schneider(frequency),
            Dispersion::Pramanick => self.pramanick(frequency),
        }
    }

    /// The effective permittivity on its way to that of the substrate.
    fn approaching(&self, progress: f64) -> f64 {
        approach(self.permittivity, self.rest.effective, progress)
    }

    /// The impedance of the same currents and voltages at another permittivity.
    fn slowed(&self, effective: f64) -> Static {
        let Static { impedance, effective: rest } = self.rest;
        Static { impedance: impedance * (rest / effective).sqrt(), effective }
    }

    fn kirschning(&self, frequency: f64) -> Static {
        let f = frequency * self.height * 1e-6;
        let [shape, slope] = progress(self.u, f, self.permittivity);
        let effective = self.approaching(shape * ((0.1844 + slope) * f).powf(1.5763));
        let powers = Powers::new(self.u, f, self.permittivity);
        let ratio = powers.ratio(effective, self.rest.effective, powers.rise);
        Static { impedance: self.rest.impedance * ratio, effective }
    }

    fn kobayashi(&self, frequency: f64) -> Static {
        let (u, er, rest) = (self.u, self.permittivity, self.rest.effective);
        let way = er - rest;
        let first = (er * ((rest - 1.0) / way).sqrt()).atan() * LIGHT_SPEED;
        let size = TAU * self.height * (0.75 + (0.75 - 0.332 / er.powf(1.73)) * u);
        let half = first / (size * way.sqrt());
        let narrow = 1.0 / (1.0 + u.sqrt());
        let mut power = 1.0 + narrow + 0.32 * narrow.powi(3);
        if u < 0.7 {
            power *= 1.0 + 1.4 / (1.0 + u) * (0.15 - 0.235 * (-0.45 * frequency / half).exp());
        }
        let effective = self.approaching((frequency / half).powf(power.min(2.32)));
        Static { effective, ..self.rest }
    }

    /// The frequency in units of the cutoff of the lowest surface wave.
    fn normalized(&self, frequency: f64) -> f64 {
        4.0 * self.height * frequency * (self.permittivity - 1.0).sqrt() / LIGHT_SPEED
    }

    fn yamashita(&self, frequency: f64) -> Static {
        let (er, rest) = (self.permittivity, self.rest.effective);
        let shape = 0.5 + (1.0 + 2.0 * (1.0 + self.u).log10()).powi(2);
        let f = (self.normalized(frequency) * shape).powf(1.5) / 4.0;
        let ratio = (1.0 + (er / rest).sqrt() * f) / (1.0 + f);
        Static { effective: rest * ratio * ratio, ..self.rest }
    }

    fn hammerstad(&self, frequency: f64) -> Static {
        let Static { impedance, effective: rest } = self.rest;
        let width = (TAU * impedance / VACUUM_IMPEDANCE).sqrt();
        let g = PI * PI / 12.0 * (self.permittivity - 1.0) / rest * width;
        let f = 2.0 * PERMEABILITY * self.height * frequency / impedance;
        let effective = self.approaching(g * f * f);
        let slowed = self.slowed(effective);
        let impedance = slowed.impedance * (effective - 1.0) / (rest - 1.0);
        Static { impedance, effective }
    }

    fn schneider(&self, frequency: f64) -> Static {
        let (er, rest) = (self.permittivity, self.rest.effective);
        let f = self.normalized(frequency).powi(2);
        let ratio = (1.0 + f) / (1.0 + (rest / er).sqrt() * f);
        self.slowed(rest * ratio * ratio)
    }

    fn pramanick(&self, frequency: f64) -> Static {
        let (er, Static { impedance, effective: rest }) = (self.permittivity, self.rest);
        let bend = (er / rest).sqrt() * impedance / (2.0 * PERMEABILITY * self.height);
        let progress = (frequency / bend).powi(2);
        let effective = self.approaching(progress);
        // The width of a guide without fringes, at rest and at this frequency.
        let wide = VACUUM_IMPEDANCE / impedance / rest.sqrt();
        let width = self.u + (wide - self.u) / (1.0 + progress);
        Static { impedance: VACUUM_IMPEDANCE / width / effective.sqrt(), effective }
    }
}

/// The formulas of Getsinger, where a wave between two strips sees `total` as
/// its impedance.
pub(super) fn getsinger(strip: &Strip, total: f64, frequency: f64) -> Static {
    let (er, Static { impedance, effective: rest }) = (strip.permittivity, strip.rest);
    let f = 2.0 * PERMEABILITY * strip.height * frequency / total;
    let effective = strip.approaching((0.6 + 0.009 * total) * f * f);
    let excess = (er - effective) * (effective - rest) / (effective * (er - rest));
    Static { impedance: impedance * (effective / rest).sqrt() / (1.0 + excess), effective }
}

/// From `rest` for no progress to `end` for much of it.
pub(super) fn approach(end: f64, rest: f64, progress: f64) -> f64 {
    end - (end - rest) / (1.0 + progress)
}

/// What Kirschning and Jansen call `P1 P2` and `P3 P4`. `f` is the frequency
/// times the height in GHz mm.
pub(super) fn progress(u: f64, f: f64, permittivity: f64) -> [f64; 2] {
    let p1 = 0.27488 + (0.6315 + 0.525 / (1.0 + 0.0157 * f).powi(20)) * u
        - 0.065683 * (-8.7513 * u).exp();
    let p2 = 0.33622 * (1.0 - (-0.03442 * permittivity).exp());
    let p3 = 0.0363 * (-4.6 * u).exp() * (1.0 - (-(f / 38.7).powf(4.97)).exp());
    let p4 = 1.0 + 2.751 * (1.0 - (-(permittivity / 15.916).powi(8)).exp());
    [p1 * p2, p3 * p4]
}

/// The powers in the impedance of Jansen and Kirschning.
#[derive(Clone, Copy, Debug)]
pub(super) struct Powers {
    /// `R8`.
    pub(super) rise: f64,
    /// `R9`.
    pub(super) offset: f64,
    /// `R17`.
    pub(super) whole: f64,
}

impl Powers {
    pub(super) fn new(u: f64, f: f64, permittivity: f64) -> Self {
        let er = permittivity;
        let r1 = 0.03891 * er.powf(1.4);
        let r2 = 0.267 * u.powi(7);
        let r7 = 1.206 - 0.3144 * (-r1).exp() * (1.0 - (-r2).exp());
        let r10 = 0.00044 * er.powf(2.136) + 0.0184;
        let sixth = (f / 19.47).powi(6);
        let r11 = sixth / (1.0 + 0.0962 * sixth);
        let r12 = 1.0 / (1.0 + 0.00245 * u * u);
        let r15 = 0.707 * r10 * (f / 12.3).powf(1.097);
        let r16 = 1.0 + 0.0503 * er * er * r11 * (1.0 - (-(u / 15.0).powi(6)).exp());
        let bend = 1.1241 * r12 / r16 * (-0.026 * f.powf(1.15656) - r15).exp();
        let offset = Self::offset(u, f, er, 0.0514 * er);
        Self { rise: Self::rise(u, f, er), offset, whole: r7 * (1.0 - bend) }
    }

    /// `R8`.
    fn rise(u: f64, f: f64, er: f64) -> f64 {
        let r3 = 4.766 * (-3.228 * u.powf(0.641)).exp();
        let growth = -0.004625 * r3 * er.powf(1.674) * (f / 18.365).powf(2.745);
        1.0 + 1.275 * (1.0 - growth.exp())
    }

    /// `R9`, whose permittivity may count for less through `weight`.
    pub(super) fn offset(u: f64, f: f64, er: f64, weight: f64) -> f64 {
        let r4 = 0.016 + weight.powf(4.524);
        let r5 = (f / 28.843).powi(12);
        let r6 = 22.20 * u.powf(1.92);
        let sixth = (er - 1.0).powi(6);
        5.086 * r4 * r5 / (0.3838 + 0.386 * r4) * (-r6).exp() / (1.0 + 1.2992 * r5) * sixth
            / (1.0 + 10.0 * sixth)
    }

    /// Whether the formula has a value for a strip with this permittivity at rest.
    /// `offset` only counts for substrates that slow the wave much more.
    pub(super) fn cover(rest: f64) -> bool {
        0.9408 * rest > 0.9603
    }

    /// The impedance over that at rest, for these effective permittivities.
    pub(super) fn ratio(&self, effective: f64, rest: f64, rise: f64) -> f64 {
        let above = 0.9408 * effective.powf(rise) - 0.9603;
        let below = (0.9408 - self.offset) * rest.powf(rise) - 0.9603;
        (above / below).powf(self.whole)
    }
}
