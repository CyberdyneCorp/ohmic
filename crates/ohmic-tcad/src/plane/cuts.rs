//! Where the current of each contact is found.
//!
//! The current through any line around a contact is the same. Rounding errors in the difference
//! of drift and diffusion are smallest where there are few carriers, so the line is the one with
//! the fewest: the minimum cut of a network whose capacities are the carriers, found by the
//! algorithm of E. A. Dinic, Soviet Math. Doklady 11, 1277 (1970).

use std::collections::VecDeque;

use crate::local::Point;
use crate::plane::network::Network;

/// The largest capacity. All are whole numbers, since the algorithm may not end if it has to
/// round. This leaves 30 digits for the concentrations, and room to add up all edges.
const LARGEST: f64 = 1e30;

/// The capacity of an edge that no line may cross: more than that of all others.
const MOST: u128 = 1 << 120;

/// The edges around a contact, each with 1 if it leads away from there and -1 otherwise.
pub(crate) type Cut = Vec<(usize, f64)>;

struct Flow<'a> {
    network: &'a Network,
    /// What is left of each edge from its first to its second end, and back.
    left: Vec<[u128; 2]>,
    /// The edges of each node.
    around: Vec<Vec<usize>>,
    levels: Vec<usize>,
}

impl Flow<'_> {
    /// The other end of an edge and which way leads there, if there is capacity left.
    fn follow(&self, edge: usize, from: usize) -> Option<(usize, usize)> {
        let ends = self.network.edges[edge].ends;
        let way = usize::from(ends[1] == from);
        (self.left[edge][way] > 0).then_some((ends[1 - way], way))
    }

    /// Finds the distance of every node from the source.
    fn measure(&mut self, source: usize) {
        self.levels.fill(usize::MAX);
        let mut queue = VecDeque::new();
        for (node, contact) in self.network.contact_of.iter().enumerate() {
            if *contact == Some(source) {
                self.levels[node] = 0;
                queue.push_back(node);
            }
        }
        while let Some(node) = queue.pop_front() {
            for edge in &self.around[node] {
                if let Some((next, _)) = self.follow(*edge, node)
                    && self.levels[next] == usize::MAX
                {
                    self.levels[next] = self.levels[node] + 1;
                    queue.push_back(next);
                }
            }
        }
    }

    /// Fills shortest ways from a node of the source to the other contacts. `tried` counts
    /// the edges of each node that lead nowhere any more.
    fn fill(&mut self, start: usize, source: usize, tried: &mut [usize]) {
        let mut path: Vec<(usize, usize)> = Vec::new();
        let mut node = start;
        loop {
            if self.network.contact_of[node].is_some_and(|contact| contact != source) {
                let left = |&(edge, way): &(usize, usize)| self.left[edge][way];
                let most = path.iter().map(left).min().unwrap_or(0);
                for (edge, way) in path.drain(..) {
                    self.left[edge][way] -= most;
                    self.left[edge][1 - way] += most;
                }
                node = start;
                continue;
            }
            let next =
                self.around[node][tried[node]..].iter().enumerate().find_map(|(at, edge)| {
                    let (next, way) = self.follow(*edge, node)?;
                    let is_closer = self.levels[next] == self.levels[node] + 1;
                    is_closer.then_some((at, *edge, next, way))
                });
            if let Some((skipped, edge, next, way)) = next {
                tried[node] += skipped;
                path.push((edge, way));
                node = next;
                continue;
            }
            tried[node] = self.around[node].len();
            let Some((edge, way)) = path.pop() else { return };
            node = self.network.edges[edge].ends[way];
            tried[node] += 1;
        }
    }
}

/// The line around the contact `source` that crosses the fewest carriers of the state `points`.
pub(crate) fn around(network: &Network, points: &[Point], source: usize) -> Cut {
    let conductances: Vec<f64> =
        network.edges.iter().map(|edge| network.conductance(edge, points)).collect();
    // A layer has none at a contact, so there is always a line that crosses no layer.
    let scale = LARGEST / conductances.iter().copied().fold(f64::MIN_POSITIVE, f64::max);
    // An edge without carriers counts a little, so that the line around a gate is short.
    let left = conductances.iter().map(|value| [(value * scale) as u128 + 1; 2]);
    let left = left
        .zip(&network.edges)
        .map(|(left, edge)| if edge.is_in_layer() { [MOST; 2] } else { left });
    let left = left.collect();
    let mut around = vec![Vec::new(); network.len()];
    for (index, edge) in network.edges.iter().enumerate() {
        edge.ends.iter().for_each(|end| around[*end].push(index));
    }
    let mut flow = Flow { network, left, around, levels: vec![0; network.len()] };
    let is_other = |contact: &Option<usize>| contact.is_some_and(|contact| contact != source);
    loop {
        flow.measure(source);
        let is_reached = |node: usize| flow.levels[node] != usize::MAX;
        if !(0..network.len()).any(|node| is_other(&network.contact_of[node]) && is_reached(node)) {
            let leaves = |(index, edge): (usize, &super::network::Edge)| {
                let [a, b] = edge.ends.map(is_reached);
                (a != b).then_some((index, if a { 1.0 } else { -1.0 }))
            };
            return network.edges.iter().enumerate().filter_map(leaves).collect();
        }
        let mut tried = vec![0; network.len()];
        for (node, contact) in network.contact_of.iter().enumerate() {
            if *contact == Some(source) {
                flow.fill(node, source, &mut tried);
            }
        }
    }
}
