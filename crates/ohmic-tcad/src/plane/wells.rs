//! Carriers that no contact holds: those of an inversion layer below an insulator, for example.
//!
//! At rest their number follows from recombination or from the few that cross a barrier. Both can
//! be smaller than the rounding errors of the currents within the layer, and then the equations
//! of its nodes decide nothing. Their sum does, since these currents cancel in it term by term.
//! So the sum takes the place of the equation of the node with the most carriers.

use crate::local::Point;
use crate::plane::network::Network;

/// How many times more carriers there must be inside than on the way out. Each factor of ten
/// costs one of 16 digits.
const DEEP: f64 = 1e5;

/// Nodes that have far more carriers of a kind than any way to a contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Well {
    /// The equation of these carriers.
    pub(crate) carrier: usize,
    /// The node with the most.
    pub(crate) peak: usize,
    /// All nodes, in order.
    pub(crate) nodes: Vec<usize>,
}

/// A region that grows from the nodes with the most carriers down.
struct Region {
    /// The node with the most, unless there is a contact.
    peak: Option<usize>,
    nodes: Vec<usize>,
}

/// Finds the wells of a carrier.
pub(crate) fn find(network: &Network, points: &[Point], carrier: usize) -> Vec<Well> {
    let mut order: Vec<usize> =
        (0..network.len()).filter(|node| !network.nodes[*node].is_insulator).collect();
    order.sort_by(|a, b| points[*b][carrier].total_cmp(&points[*a][carrier]).then(a.cmp(b)));
    let mut around = vec![Vec::new(); network.len()];
    for edge in network.edges.iter().filter(|edge| edge.conducts()) {
        let [a, b] = edge.ends;
        around[a].push(b);
        around[b].push(a);
    }
    let mut wells = Vec::new();
    let mut regions: Vec<Region> = Vec::new();
    // The region of each node that was taken.
    let mut region_of = vec![usize::MAX; network.len()];
    for node in order {
        let mut own = regions.len();
        let peak = network.contact_of[node].is_none().then_some(node);
        regions.push(Region { peak, nodes: vec![node] });
        region_of[node] = own;
        for next in &around[node] {
            let other = region_of[*next];
            if other == usize::MAX || other == own {
                continue;
            }
            own = join(&mut regions, &mut region_of, [own, other], |region| {
                let level = points[node][carrier].max(0.0);
                if let Some(peak) = region.peak.filter(|at| points[*at][carrier] > DEEP * level) {
                    let mut nodes = region.nodes.clone();
                    nodes.sort_unstable();
                    wells.push(Well { carrier, peak, nodes });
                }
            });
        }
    }
    wells
}

/// Joins two regions into the one with a contact or with more carriers, which `leave` sees the
/// other one of before. Returns its number.
fn join(
    regions: &mut [Region],
    region_of: &mut [usize],
    pair: [usize; 2],
    mut leave: impl FnMut(&Region),
) -> usize {
    // Regions with a contact come first, and then those that began with more carriers.
    let rank = |at: &usize| (regions[*at].peak.is_some(), *at);
    let [keep, other] = if rank(&pair[0]) < rank(&pair[1]) { pair } else { [pair[1], pair[0]] };
    leave(&regions[other]);
    let mut nodes = std::mem::take(&mut regions[other].nodes);
    nodes.iter().for_each(|node| region_of[*node] = keep);
    // The smaller list moves.
    let own = &mut regions[keep].nodes;
    if own.len() < nodes.len() {
        std::mem::swap(own, &mut nodes);
    }
    own.append(&mut nodes);
    keep
}
