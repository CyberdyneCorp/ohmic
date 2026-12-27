//! The delay of the transport current of a bipolar transistor, and of the
//! channel current of a GaAs transistor.

use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{EvalContext, Layout, Stamps};

use crate::dual::Dual;
use crate::stamp::Flow;

/// Siemens between the amperes of the filtered current and the volts of its
/// unknown. It makes `vntol` on that unknown mean `abstol` amperes.
const PHASE_SCALE: f64 = 1e-6;

/// A filter that delays the forward transport current `i`, which depends on `N` controls.
///
/// Its two unknowns are `y`, the delayed current, and `z = τ dy/dt`, with
/// `y + τ dy/dt + (τ/3) dz/dt = i`: a second-order Bessel response, after
/// P. B. Weil and L. P. McNamee, IEEE Trans. Circuits Syst. 25 (1978) 114.
#[derive(Clone, Debug)]
pub(crate) struct ExcessPhase<const N: usize> {
    unknowns: [Unknown; 2],
    slots: [[MatrixSlot; 2]; 2],
    /// Entries of the first equation at both nodes of every control. The
    /// input is a quantity, not a current, so nothing flows back to ground.
    input: [[MatrixSlot; 2]; N],
    output: Flow<1>,
}

impl<const N: usize> ExcessPhase<N> {
    pub(crate) fn new(
        layout: &mut dyn Layout,
        name: &str,
        ends: [Unknown; 2],
        controls: &[[Unknown; 2]; N],
    ) -> Self {
        let unknowns =
            [layout.internal_node(name, "phase"), layout.internal_node(name, "phase_rate")];
        let slots = unknowns.map(|row| unknowns.map(|column| layout.entry(row, column)));
        Self {
            unknowns,
            slots,
            input: controls.map(|pair| pair.map(|column| layout.entry(unknowns[0], column))),
            output: Flow::new(layout, ends, &[[unknowns[0], Unknown::GROUND]]),
        }
    }

    /// Adds the filter and its output. `input` is that of the n-type device.
    pub(crate) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        polarity: f64,
        input: Dual<N>,
        delay: f64,
    ) {
        let [delayed, rate] = self.unknowns;
        let conductance = PHASE_SCALE;
        let third = conductance * delay / 3.0;
        let (y, z) = (cx.at(delayed), cx.at(rate));
        out.add_f(delayed, conductance * y - polarity * input.value);
        for ([plus, minus], slope) in self.input.iter().zip(input.slope) {
            out.add_g(*plus, -slope);
            out.add_g(*minus, slope);
        }
        out.add_f(rate, conductance * z);
        out.add_g(self.slots[0][0], conductance);
        out.add_g(self.slots[1][1], conductance);
        out.add_q(delayed, conductance * delay * y + third * z);
        out.add_q(rate, -conductance * delay * y);
        out.add_c(self.slots[0][0], conductance * delay);
        out.add_c(self.slots[0][1], third);
        out.add_c(self.slots[1][0], -conductance * delay);
        self.output.current(out, 1.0, Dual { value: conductance * y, slope: [conductance] });
    }
}
