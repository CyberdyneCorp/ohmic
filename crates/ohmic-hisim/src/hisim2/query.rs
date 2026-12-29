//! What a netlist can ask of a transistor, by the names of ngspice.

use super::device::Transistor;
use super::evaluation::Evaluation;
use ohmic_models::kit::Dual;

impl Transistor {
    /// The result with this name. Currents and charges have the sign of an
    /// n-channel transistor. Those of the channel are seen from the end that acts
    /// as the source, and those of the nodes from the real ones.
    pub(super) fn result(
        &self,
        name: &str,
        volts: [f64; 3],
        ends: [f64; 2],
        flows: &Evaluation,
        is_reversed: bool,
    ) -> Option<f64> {
        match name {
            "von" | "vth" => return Some(flows.threshold),
            "vdsat" => return Some(flows.saturation),
            _ => {}
        }
        let of_nodes = || {
            let charges = self.charges(volts, flows, is_reversed, true);
            of_nodes(name, &charges)
        };
        let value =
            of_channel(name, flows).or_else(|| self.of_junctions(name, ends)).or_else(of_nodes)?;
        Some(value * self.instance.channel.multiplier)
    }

    fn of_junctions(&self, name: &str, ends: [f64; 2]) -> Option<f64> {
        let end = usize::from(name.ends_with('d'));
        let junction = &self.parts.junctions[end];
        Some(match name {
            "ibs" | "ibd" => junction.current(ends[end]).value,
            "gbs" | "gbd" => junction.current(ends[end]).slope[0],
            "qbs" | "qbd" => junction.charge(ends[end]).value,
            "capbs" | "capbd" => junction.charge(ends[end]).slope[0],
            _ => return None,
        })
    }
}

fn of_channel(name: &str, flows: &Evaluation) -> Option<f64> {
    let [gm, gds, gmbs] = flows.current.slope;
    let [to_source, to_drain, to_body] = flows.tunnelling;
    Some(match name {
        "id" | "ids" | "cd" => flows.current.value,
        "isub" => flows.impact.value,
        "igidl" => flows.surface[0].value,
        "igisl" => flows.surface[1].value,
        "igs" => to_source.value,
        "igd" => to_drain.value,
        "igb" => to_body.value,
        "gm" => gm,
        "gds" => gds,
        "gmb" | "gmbs" => gmbs,
        _ => return None,
    })
}

/// Charges in coulombs and capacitances in farads of the nodes.
fn of_nodes(name: &str, charges: &[Dual<3>; 4]) -> Option<f64> {
    // The slopes have the order of gate, drain and body; the source is last.
    let node = |letter: char| "gdsb".find(letter).map(|at| (charges[at], [0, 1, 3, 2][at]));
    let letters: Vec<char> = name.chars().collect();
    match letters[..] {
        ['q', of] => node(of).map(|(charge, _)| charge.value),
        ['c', of, by] => {
            let ((charge, _), (_, by)) = (node(of)?, node(by)?);
            let by_source = -charge.slope.iter().sum::<f64>();
            Some(charge.slope.get(by).copied().unwrap_or(by_source))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacitances_have_the_nodes_as_letters() {
        let gate = Dual { value: 1.0, slope: [2.0, 3.0, 4.0] };
        let other = Dual::constant(0.0);
        let charges = [gate, other, other, other];
        let of = |name| of_nodes(name, &charges);
        assert_eq!([of("qg"), of("cgg"), of("cgd")], [Some(1.0), Some(2.0), Some(3.0)]);
        assert_eq!([of("cgb"), of("cgs"), of("cxx")], [Some(4.0), Some(-9.0), None]);
    }
}
