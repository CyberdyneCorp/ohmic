//! `msopen` in the circuit.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{DeviceModel, EvalContext, Layout, Stamps};

use super::open::OpenEnd;
use super::{LIGHT_SPEED, Microstrip};

/// The capacitance of the field beyond the end of a strip. For small signals it
/// follows the frequency; at rest and over time the end is open.
#[derive(Clone, Debug)]
pub(crate) struct End {
    name: String,
    strip: Microstrip,
    law: OpenEnd,
    /// Row by row, with the sign of the admittance.
    entries: [(MatrixSlot, f64); 4],
}

impl End {
    pub(crate) fn new(
        layout: &mut dyn Layout,
        name: String,
        [plus, minus]: [Unknown; 2],
        (strip, law): (Microstrip, OpenEnd),
    ) -> Self {
        let places =
            [(plus, plus, 1.0), (plus, minus, -1.0), (minus, plus, -1.0), (minus, minus, 1.0)];
        let entries = places.map(|(row, column, sign)| (layout.entry(row, column), sign));
        Self { name, strip, law, entries }
    }

    /// The capacitance of the piece by which the strip seems to be longer, in farads.
    pub(super) fn capacitance(&self, frequency: f64) -> f64 {
        let wave = self.strip.at(frequency);
        let strip = &self.strip.strip;
        let extension = self.law.extension(strip.u, strip.permittivity, wave.effective);
        wave.effective.sqrt() * extension * strip.height / (LIGHT_SPEED * wave.impedance)
    }
}

impl DeviceModel for End {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_linear(&self) -> bool {
        true
    }

    fn eval(&self, _cx: &EvalContext<'_>, _out: &mut Stamps<'_>) {}

    fn dispersion(
        &self,
        _cx: &EvalContext<'_>,
        omega: f64,
        out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
        let admittance = Complex64::new(0.0, omega * self.capacitance((omega / TAU).abs()));
        out.extend(self.entries.map(|(slot, sign)| (slot, sign * admittance)));
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        true
    }
}
