//! What a netlist can ask of a transistor, by the names of ngspice.

use super::device::Transistor;
use super::evaluation::{BULK, CONTROLS, DRAIN, Evaluation, Flow, GATE, RISE};

impl Transistor {
    /// The result with this name. Currents and charges have the sign of an
    /// n-channel transistor. Those of the channel are seen from the end that acts
    /// as the source, and those of the nodes from the real ones.
    pub(super) fn result(
        &self,
        name: &str,
        volts: [f64; CONTROLS],
        ends: [f64; 2],
        flows: &Evaluation,
    ) -> Option<f64> {
        let m = self.instance.channel.multiplier;
        match name {
            "von" | "vth" => return Some(flows.threshold),
            "vdsat" => return Some(flows.saturation),
            "rs" | "rd" => {
                let end = usize::from(name == "rd");
                let has_series = self.parts.law.has_series(&self.card)[end];
                return Some(if has_series { flows.series[end].value / m } else { 0.0 });
            }
            _ => {}
        }
        let of_nodes = || of_nodes(name, &self.charges(flows, true));
        let value = of_channel(name, flows)
            .or_else(|| self.of_junctions(name, ends, self.controls.polarity * volts[RISE]))
            .or_else(of_nodes)?;
        Some(value * m)
    }

    fn of_junctions(&self, name: &str, ends: [f64; 2], rise: f64) -> Option<f64> {
        let end = usize::from(name.ends_with('d'));
        let junction = &self.parts.junctions(&self.card, rise)[end];
        Some(match name {
            "ibs" | "ibd" => junction.current(ends[end]).value,
            "gbs" | "gbd" => junction.current(ends[end]).slope[0],
            "qbs" | "qbd" => junction.charge(ends[end]).value,
            "capbs" | "capbd" => junction.charge(ends[end]).slope[0],
            _ => return None,
        })
    }
}

/// The slopes by the voltages of gate, drain and bulk above the acting source.
fn acting(flows: &Evaluation, flow: Flow) -> [f64; 3] {
    let (gate, drain, bulk) = (flow.slope[GATE], flow.slope[DRAIN], flow.slope[BULK]);
    if flows.is_reversed { [gate, -(gate + drain + bulk), bulk] } else { [gate, drain, bulk] }
}

fn of_channel(name: &str, flows: &Evaluation) -> Option<f64> {
    let [to_source, to_drain, to_body] = flows.tunnelling;
    // The names are those of the real ends.
    let [to_source, to_drain] =
        if flows.is_reversed { [to_drain, to_source] } else { [to_source, to_drain] };
    let slopes = || acting(flows, flows.current);
    Some(match name {
        "id" | "ids" | "cd" => flows.current.value,
        "isub" => flows.impact[0].value,
        "isubld" => flows.impact[1].value,
        "idsibpc" => flows.raised.value,
        "igidl" => flows.surface[0].value,
        "igisl" => flows.surface[1].value,
        "igs" => to_source.value,
        "igd" => to_drain.value,
        "igb" => to_body.value,
        "gm" => slopes()[0],
        "gds" => slopes()[1],
        "gmb" | "gmbs" => slopes()[2],
        _ => return None,
    })
}

/// Charges in coulombs and capacitances in farads of the inner nodes.
fn of_nodes(name: &str, charges: &[Flow; 6]) -> Option<f64> {
    // The slopes have the order of gate, drain and bulk; the source is last.
    let node = |letter: char| "gdsb".find(letter).map(|at| (charges[at], [0, 1, 3, 2][at]));
    let letters: Vec<char> = name.chars().collect();
    match letters[..] {
        ['q', of] => node(of).map(|(charge, _)| charge.value),
        ['c', of, by] => {
            let ((charge, _), (_, by)) = (node(of)?, node(by)?);
            let slopes = &charge.slope[..3];
            Some(slopes.get(by).copied().unwrap_or_else(|| -slopes.iter().sum::<f64>()))
        }
        _ => None,
    }
}
