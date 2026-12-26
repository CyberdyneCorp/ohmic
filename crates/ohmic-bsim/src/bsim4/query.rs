//! Quantities of a transistor that a script asks for, such as `@m1[gm]`.
//!
//! The names are those of ngspice, which also has `qinv`, `qdef`, `gcrg` and `gtau`.

use ohmic_device::EvalContext;

use super::device::Transistor;
use crate::common::{Mode, bulk_voltages};

impl Transistor {
    /// The voltages of the source and drain junctions, from the solver.
    fn junction_voltages(&self, cx: &EvalContext<'_>, at: [f64; 3]) -> [f64; 2] {
        match &self.nodes.body {
            Some(body) => body.controls.each_ref().map(|controls| controls.voltages(cx)[0]),
            None => bulk_voltages(at),
        }
    }

    /// Voltages, currents and conductances.
    pub(super) fn query_channel(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let at = self.nodes.controls.voltages(cx);
        let [vgs, vds, vbs] = at;
        let [factor, _] = self.factors();
        let currents = self.laws.currents(at);
        let volts = self.junction_voltages(cx, at);
        let junction = |end: usize| self.laws.junctions[end].current(volts[end], cx.gmin) * factor;
        let conductance = factor * self.laws.fingers;
        let [gm, gds, gmbs] = currents.flowing.current.slope.map(|slope| slope * conductance);
        // The channel has the names of the ends that act as source and drain.
        let acting = if currents.mode == Mode::Forward { [0, 1] } else { [1, 0] };
        let to_channel = |end: usize| currents.gate_to_channel[acting[end]] * factor;
        match name {
            "vgs" => Some(vgs),
            "vds" => Some(vds),
            "vbs" => Some(vbs),
            "vbd" => Some(vbs - vds),
            "vth" | "von" => Some(currents.flowing.threshold.value),
            "vdsat" => Some(currents.flowing.vdsat),
            "vgsteff" => Some(currents.flowing.drive.value),
            "vdseff" => Some(currents.flowing.vdseff.value),
            "gm" => Some(gm),
            "gds" => Some(gds),
            "gmb" | "gmbs" => Some(gmbs),
            "ibs" => Some(junction(0).value),
            "ibd" => Some(junction(1).value),
            "gbs" => Some(junction(0).slope[0]),
            "gbd" => Some(junction(1).slope[0]),
            "igs" => Some(currents.gate_over_ends[0] * factor),
            "igd" => Some(currents.gate_over_ends[1] * factor),
            "igcs" => Some(to_channel(0)),
            "igcd" => Some(to_channel(1)),
            "igb" => Some(currents.gate[2].value * factor),
            "igisl" => Some(currents.band_to_band[0] * factor),
            "igidl" => Some(currents.band_to_band[1] * factor),
            "isub" => Some(currents.flowing.impact.value * conductance),
            // The channel alone, as in ngspice.
            "id" => Some(currents.flowing.current.value * conductance),
            _ => None,
        }
    }

    /// Charges and capacitances.
    pub(super) fn query_charge(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let at = self.nodes.controls.voltages(cx);
        let [_, factor] = self.factors();
        let volts = self.junction_voltages(cx, at);
        let junction = |end: usize| self.laws.junctions[end].charge(volts[end]) * factor;
        let (_, seen) = Mode::of(at);
        let currents = self.laws.currents(seen);
        let [gate, bulk, drain] = self.laws.charges(seen, &currents).map(|charge| charge * factor);
        let source = -(gate + bulk + drain);
        let of = |letter: u8| match letter {
            b'g' => Some(gate),
            b'b' => Some(bulk),
            b'd' => Some(drain),
            b's' => Some(source),
            _ => None,
        };
        match name.as_bytes() {
            b"capbs" => Some(junction(0).slope[0]),
            b"capbd" => Some(junction(1).slope[0]),
            b"cgso" => Some(self.laws.overlaps[0].charge(at[0]).slope[0] * factor),
            b"cgdo" => Some(self.laws.overlaps[1].charge(at[0] - at[1]).slope[0] * factor),
            b"cgbo" => Some(self.laws.bulk_overlap * factor),
            b"leff" => Some(self.laws.size[0]),
            b"weff" => Some(self.laws.size[1]),
            [b'q', letter] => of(*letter).map(|charge| charge.value),
            [b'c', letter, by] => {
                let [by_gate, by_drain, by_bulk] = of(*letter)?.slope;
                match by {
                    b'g' => Some(by_gate),
                    b'd' => Some(by_drain),
                    b'b' => Some(by_bulk),
                    b's' => Some(-(by_gate + by_drain + by_bulk)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
