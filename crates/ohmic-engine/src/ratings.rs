//! `.ratings`: how much of its limits every device uses.

use std::collections::HashMap;

use ohmic_base::SimResult;
use ohmic_device::{Circuit, Ratings, Stress, Watch};
use ohmic_results::{Quantity, RATINGS, Run};

use crate::losses::Columns;

/// The name of a safe operating area where it is that of pulses.
const PULSE: &str = "pulse";

/// The unit of a limit as what a column measures.
fn quantity(unit: &str) -> Quantity {
    match unit {
        "V" => Quantity::Voltage,
        "A" => Quantity::Current,
        "W" => Quantity::Power,
        _ => Quantity::Temperature,
    }
}

/// Writes the table of what was seen in an analysis, if the netlist asks for it. `place` is what
/// the analysis goes through, if it goes through something.
///
/// A device without a limit, or one of which none can be judged, has no number.
pub(crate) fn write(
    circuit: &Circuit,
    watch: &Watch,
    place: Option<Quantity>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let Ratings { limits, report: Some(allowed), devices, .. } = &circuit.ratings else {
        return Ok(());
    };
    let mut found: HashMap<&str, Vec<(&str, Stress, f64)>> = HashMap::new();
    for (index, rating) in limits.iter().enumerate() {
        let seen =
            [(&*rating.parameter, watch.highest(index)), (PULSE, watch.highest_pulse(index))];
        for (parameter, highest) in seen {
            if let Some((stress, at)) = highest {
                found.entry(&rating.device).or_default().push((parameter, stress, at));
            }
        }
    }
    let highest = |own: &Vec<(&str, Stress, f64)>| {
        own.iter().map(|(_, stress, _)| stress.share).fold(0.0, f64::max)
    };
    let uses: Vec<Option<f64>> =
        devices.iter().map(|device| found.get(device.as_str()).map(highest)).collect();
    let judged = || uses.iter().flatten();
    let count = |number: usize| number as f64;
    let mut table = Columns::default();
    table.push("allowed", Quantity::Percent, 100.0 * allowed);
    let worst = judged().copied().reduce(f64::max);
    table.push("worst", Quantity::Percent, worst.map_or(f64::NAN, |worst| 100.0 * worst));
    table.push("checked", Quantity::Other, count(judged().count()));
    let failed = judged().filter(|share| **share > *allowed).count();
    table.push("failed", Quantity::Other, count(failed));
    table.push("unchecked", Quantity::Other, count(devices.len() - judged().count()));
    for (device, share) in devices.iter().zip(&uses) {
        let share = share.map_or(f64::NAN, |share| 100.0 * share);
        table.push(format!("use({device})"), Quantity::Percent, share);
        for (parameter, stress, at) in found.get(device.as_str()).into_iter().flatten() {
            let Stress { share, value, limit, unit } = *stress;
            let name = |what: &str| format!("{what}({device},{parameter})");
            table.push(name("use"), Quantity::Percent, 100.0 * share);
            table.push(name("value"), quantity(unit), value);
            table.push(name("limit"), quantity(unit), limit);
            if let Some(place) = place {
                table.push(name("when"), place, *at);
            }
        }
    }
    table.write(circuit, RATINGS, run)
}
