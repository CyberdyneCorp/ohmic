//! Joins devices in parallel and in series.
//!
//! A layout divides wide transistors into fingers and long resistors into strips, and a
//! schematic counts copies with `m`. Both become one device with the sizes that act the same.
//! Devices are only joined if a size keeps the memory of it: eight bipolar transistors
//! without an area stay eight, so that seven of them never look the same.

use std::collections::HashMap;

use crate::circuit::{Circuit, Class, Device, Size};
use crate::kind::Join;
use crate::rules::Traits;

/// Joins all that can be joined.
pub(crate) fn reduce(circuit: &mut Circuit) {
    loop {
        parallel(circuit);
        if !series(circuit) {
            return;
        }
    }
}

/// How a size of a kind of device is joined.
type Rule = fn(crate::Kind, &str) -> Join;

/// A number for comparison that ignores the rounding of a calculation.
fn rounded(value: f64) -> String {
    format!("{value:.8e}")
}

/// The sizes that must agree before two devices are joined, or nothing if no size would
/// remember that there were two.
fn fixed(device: &Device, traits: &Traits, rule: Rule) -> Option<Vec<(String, String)>> {
    let mut remembers = false;
    let mut fixed = Vec::new();
    for (name, size) in &device.sizes {
        let value = match (size, rule(traits.kind, name)) {
            (Size::Number(value), Join::Same) => rounded(*value),
            (Size::Number(value), Join::Reciprocal) if *value == 0.0 => return None,
            (Size::Number(_), _) => {
                remembers = true;
                String::new()
            }
            (Size::Text(text), _) => format!("\"{text}"),
        };
        fixed.push((name.clone(), value));
    }
    remembers.then_some(fixed)
}

/// Whether a device could ever be joined with another one in parallel, and in series.
pub(crate) fn joins(device: &Device, class: &Class) -> [bool; 2] {
    let traits = &class.traits;
    let can = |is_on: bool, rule: Rule| is_on && fixed(device, traits, rule).is_some();
    let has_ends = traits.kind.pair().is_some();
    [
        can(traits.parallel, crate::Kind::parallel),
        can(traits.series && has_ends, crate::Kind::series),
    ]
}

/// Makes `other` a part of `device`.
fn join(device: &mut Device, other: &Device, traits: &Traits, rule: Rule) {
    device.count += other.count;
    for ((name, own), (_, added)) in device.sizes.iter_mut().zip(&other.sizes) {
        if let (Size::Number(own), Size::Number(added)) = (own, added) {
            match rule(traits.kind, name) {
                Join::Sum => *own += added,
                Join::Reciprocal => *own = 1.0 / (1.0 / *own + 1.0 / added),
                Join::Same => {}
            }
        }
    }
}

fn parallel(circuit: &mut Circuit) {
    let devices = std::mem::take(&mut circuit.devices);
    circuit.devices = in_parallel(devices, &circuit.classes);
}

/// Joins devices at the same nets.
pub(crate) fn in_parallel(devices: Vec<Device>, classes: &[Class]) -> Vec<Device> {
    let mut known = HashMap::new();
    let mut kept: Vec<Device> = Vec::with_capacity(devices.len());
    for device in devices {
        let class = &classes[device.class];
        let traits = &class.traits;
        let rule = crate::Kind::parallel;
        let Some(fixed) = traits.parallel.then(|| fixed(&device, traits, rule)).flatten() else {
            kept.push(device);
            continue;
        };
        let mut nets = device.nets.clone();
        class.sort(&mut nets);
        match known.entry((device.class, nets, fixed)) {
            std::collections::hash_map::Entry::Occupied(place) => {
                let first: &mut Device = &mut kept[*place.get()];
                join(first, &device, traits, rule);
            }
            std::collections::hash_map::Entry::Vacant(place) => {
                place.insert(kept.len());
                kept.push(device);
            }
        }
    }
    kept
}

/// Joins devices that share a net with nothing else on it. Returns whether there were any.
fn series(circuit: &mut Circuit) -> bool {
    let mut pins: Vec<Vec<(usize, usize)>> = vec![Vec::new(); circuit.nets.len()];
    for (at, device) in circuit.devices.iter().enumerate() {
        device.nets.iter().enumerate().for_each(|(pin, &net)| pins[net].push((at, pin)));
    }
    let mut gone = vec![false; circuit.devices.len()];
    for net in 0..pins.len() {
        if circuit.nets[net].is_port || circuit.nets[net].is_global {
            continue;
        }
        let &[one, two] = &pins[net][..] else { continue };
        let (one, two) = (one.min(two), one.max(two));
        let Some((near, far)) = chain(circuit, one, two) else { continue };
        let [kept, lost] = [one.0, two.0];
        let traits = &circuit.classes[circuit.devices[kept].class].traits;
        let other = circuit.devices[lost].clone();
        join(&mut circuit.devices[kept], &other, traits, crate::Kind::series);
        circuit.devices[kept].nets[near] = other.nets[far];
        gone[lost] = true;
        pins[net].clear();
        for (pin, &at) in other.nets.iter().enumerate() {
            pins[at].retain(|place| *place != (lost, pin));
        }
        pins[other.nets[far]].push((kept, near));
    }
    let mut gone = gone.into_iter();
    let before = circuit.devices.len();
    circuit.devices.retain(|_| !gone.next().unwrap_or(false));
    circuit.devices.len() < before
}

/// Whether the pins `one` and `two`, alone on their net, join two devices in series. Returns
/// the pin of the first device on that net, and the pin at the other end of the second one.
fn chain(circuit: &Circuit, one: (usize, usize), two: (usize, usize)) -> Option<(usize, usize)> {
    let [first, second] = [&circuit.devices[one.0], &circuit.devices[two.0]];
    let class = &circuit.classes[first.class];
    let traits = &class.traits;
    let ends = traits.kind.pair().filter(|_| traits.series)?;
    if one.0 == two.0 || first.class != second.class {
        return None;
    }
    let opposite =
        |pin: usize| ends.contains(&pin).then(|| if pin == ends[0] { ends[1] } else { ends[0] });
    let far = opposite(two.1)?;
    opposite(one.1)?;
    // Without exchangeable pins, the end of one must meet the start of the other.
    if !traits.swap && one.1 == two.1 {
        return None;
    }
    let rule = crate::Kind::series;
    // A ring becomes one device with both ends at one net. In parallel, its last two would have a
    // value that depends on which ones were joined before them.
    (same_between(class, ends, [&first.nets, &second.nets])
        && fixed(first, traits, rule).is_some()
        && fixed(first, traits, rule) == fixed(second, traits, rule))
    .then_some((one.1, far))
}

/// Whether two devices are at the same nets but for their ends.
fn same_between(class: &Class, ends: [usize; 2], nets: [&[usize]; 2]) -> bool {
    let [own, other] = nets.map(|nets| {
        let mut nets = nets.to_vec();
        // No group has an end and another pin, as such devices are not joined in series.
        ends.iter().for_each(|&end| nets[end] = 0);
        class.sort(&mut nets);
        nets
    });
    own == other
}
