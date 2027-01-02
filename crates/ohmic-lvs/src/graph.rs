//! A circuit as a graph: devices and nets are its corners, pins its edges.

use std::collections::HashMap;

use crate::circuit::{Circuit, Size};

/// The graph of one side. The corners are the devices, followed by the nets in use.
pub(crate) struct Graph<'c> {
    pub(crate) circuit: &'c Circuit,
    pub(crate) devices: usize,
    /// The nets of the circuit that are corners here.
    pub(crate) nets: Vec<usize>,
    /// The corner of each net of the circuit.
    pub(crate) corners: Vec<Option<usize>>,
    /// Where the edges of each corner start in `edges`.
    starts: Vec<usize>,
    /// The corner at the other end, and the label of the pin.
    edges: Vec<(u32, u32)>,
}

impl<'c> Graph<'c> {
    /// `is_kept` tells which nets without a device belong to it.
    pub(crate) fn new(circuit: &'c Circuit, is_kept: impl Fn(usize) -> bool) -> Self {
        let devices = circuit.devices.len();
        let mut degrees = vec![0; circuit.nets.len()];
        circuit.devices.iter().flat_map(|device| &device.nets).for_each(|&net| degrees[net] += 1);
        let mut corners = vec![None; circuit.nets.len()];
        let mut nets = Vec::new();
        for net in 0..circuit.nets.len() {
            if degrees[net] > 0 || is_kept(net) {
                corners[net] = Some(devices + nets.len());
                nets.push(net);
            }
        }
        let mut lists: Vec<Vec<(u32, u32)>> = vec![Vec::new(); devices + nets.len()];
        for (at, device) in circuit.devices.iter().enumerate() {
            let class = &circuit.classes[device.class];
            for (pin, &net) in device.nets.iter().enumerate() {
                let label = class.label(pin) as u32;
                if let Some(net) = corners[net] {
                    lists[at].push((net as u32, label));
                    lists[net].push((at as u32, label));
                }
            }
        }
        let mut starts = vec![0];
        let mut edges = Vec::with_capacity(lists.iter().map(Vec::len).sum());
        for list in lists {
            edges.extend(list);
            starts.push(edges.len());
        }
        Self { circuit, devices, nets, corners, starts, edges }
    }

    pub(crate) fn len(&self) -> usize {
        self.devices + self.nets.len()
    }

    /// The neighbours of a corner with the labels of the pins between them.
    pub(crate) fn edges(&self, corner: usize) -> &[(u32, u32)] {
        &self.edges[self.starts[corner]..self.starts[corner + 1]]
    }

    /// The net of the circuit behind a corner.
    pub(crate) fn net(&self, corner: usize) -> Option<usize> {
        corner.checked_sub(self.devices).map(|at| self.nets[at])
    }
}

/// The least tolerance: rounding must not decide where a rule asks for equal sizes.
pub(crate) const EXACT: f64 = 1e-9;

/// Whether two sizes are the same within a share of the larger one.
fn is_close(own: &Size, other: &Size, tolerance: f64) -> bool {
    match (own, other) {
        (Size::Number(a), Size::Number(b)) => (a - b).abs() <= tolerance * a.abs().max(b.abs()),
        (Size::Text(a), Size::Text(b)) => a == b,
        _ => false,
    }
}

/// The sizes of two devices of one class that differ. `None` stands for one that is not given.
/// `margin` is how much closer than the tolerance they have to be, as a share.
pub(crate) fn unlike_sizes(
    circuits: [&Circuit; 2],
    devices: [usize; 2],
    margin: f64,
) -> Vec<(String, [Option<Size>; 2])> {
    let [own, other] = [0, 1].map(|side| &circuits[side].devices[devices[side]]);
    let traits = &circuits[0].classes[own.class].traits;
    let find = |list: &[(String, Size)], name: &str| {
        list.iter().find(|(known, _)| known == name).map(|(_, size)| size.clone())
    };
    let mut names: Vec<&String> = own.sizes.iter().chain(&other.sizes).map(|(n, _)| n).collect();
    names.sort();
    names.dedup();
    let pairs = names
        .into_iter()
        .map(|name| (name.clone(), [find(&own.sizes, name), find(&other.sizes, name)]));
    let differ = |(name, sizes): &(String, [Option<Size>; 2])| match sizes {
        [Some(a), Some(b)] => !is_close(a, b, traits.tolerance(name).max(EXACT) - margin),
        _ => true,
    };
    pairs.filter(differ).collect()
}

/// A value, with the side and the number of its device.
type Place = (f64, usize, usize);

/// A number for each device, which is the same for devices whose sizes may agree. Values that
/// are a chain of small steps apart share a number, so this never separates a good pair.
pub(crate) fn size_groups(circuits: [&Circuit; 2]) -> [Vec<Vec<u32>>; 2] {
    let mut values: HashMap<(usize, &str), Vec<Place>> = HashMap::new();
    let mut texts: HashMap<&str, u32> = HashMap::new();
    let mut groups = circuits.map(|circuit| vec![Vec::new(); circuit.devices.len()]);
    for (side, circuit) in circuits.into_iter().enumerate() {
        for (at, device) in circuit.devices.iter().enumerate() {
            for (name, size) in &device.sizes {
                match size {
                    Size::Number(value) => {
                        let list = values.entry((device.class, name)).or_default();
                        list.push((*value, side, at));
                    }
                    Size::Text(text) => {
                        let next = texts.len() as u32;
                        groups[side][at].push((name.clone(), *texts.entry(text).or_insert(next)));
                    }
                }
            }
        }
    }
    for ((class, name), mut list) in values {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tolerance = circuits[0].classes[class].traits.tolerance(name).max(EXACT);
        let (mut group, mut last) = (0, None);
        for (value, side, at) in list {
            let is_near =
                |last: f64| is_close(&Size::Number(last), &Size::Number(value), tolerance);
            if !last.is_none_or(is_near) {
                group += 1;
            }
            last = Some(value);
            groups[side][at].push((name.to_owned(), group));
        }
    }
    let mut names: HashMap<String, u32> = HashMap::new();
    let mut known: Vec<&String> = groups.iter().flatten().flatten().map(|(name, _)| name).collect();
    known.sort();
    known.dedup();
    names.extend(known.into_iter().enumerate().map(|(at, name)| (name.clone(), at as u32)));
    groups.map(|side| {
        let numbers = |mut own: Vec<(String, u32)>| {
            own.sort();
            own.into_iter().flat_map(|(name, group)| [names[&name], group]).collect()
        };
        side.into_iter().map(numbers).collect()
    })
}
