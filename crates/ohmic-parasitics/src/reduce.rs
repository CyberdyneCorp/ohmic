//! Makes a network of resistors and capacitors smaller by the elimination of quick nodes,
//! known as TICER. `DESIGN.md` has the method, its sources and the proof of the bound.

use std::collections::BTreeMap;
use std::f64::consts::{SQRT_2, TAU};

/// A node with more neighbours is not eliminated: the work grows with their square.
const MOST_NEIGHBOURS: usize = 24;
/// The first round takes nodes that are so much quicker than the bound allows.
const FIRST_LEVEL: f64 = 1.0 / 4096.0;

/// A resistor and a capacitor between two nodes. One of them can be missing, with a value of 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// Numbers of nodes. Node 0 is ground.
    pub ends: [u32; 2],
    /// Siemens.
    pub conductance: f64,
    /// Farads.
    pub capacitance: f64,
}

/// A network, and which of its nodes have to stay.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    /// For each node whether it stays. Ground always does.
    pub keep: Vec<bool>,
    /// The parts. Several between the same nodes add up.
    pub parts: Vec<Part>,
}

/// How far a smaller network may differ from the full one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Up to this frequency, in hertz, the error has a bound.
    pub frequency: f64,
    /// The bound: the relative error of the admittance between the nodes that stay.
    pub error: f64,
}

/// A smaller network.
#[derive(Clone, Debug, Default)]
pub struct Reduced {
    /// What is left, at most one part for each pair of nodes.
    pub parts: Vec<Part>,
    /// How many nodes were eliminated.
    pub eliminated: usize,
    /// The bound of the error for the nodes that were eliminated, at most that of the limits.
    pub error: f64,
}

/// What connects two nodes: siemens and farads.
#[derive(Clone, Copy, Debug, Default)]
struct Edge {
    g: f64,
    c: f64,
}

impl Edge {
    /// How many elements it takes.
    fn count(self) -> usize {
        usize::from(self.g != 0.0) + usize::from(self.c != 0.0)
    }

    fn add(&mut self, other: Self) {
        self.g += other.g;
        self.c += other.c;
    }
}

struct Work {
    keep: Vec<bool>,
    /// The neighbours of each node that does not stay.
    stars: Vec<BTreeMap<u32, Edge>>,
    /// Between nodes that stay. They can have very many neighbours, which nobody looks up.
    fixed: BTreeMap<[u32; 2], Edge>,
    gone: Vec<bool>,
}

/// Eliminates quick nodes as long as that makes no additional elements and the error stays
/// within the limits. Resistances at DC, the total capacitance and Elmore delays do not change.
///
/// ```
/// use ohmic_parasitics::{Limits, Mesh, Part, reduce};
///
/// // 1 -- 1 kOhm -- 2 -- 1 kOhm -- 3, with 1 fF at node 2.
/// let part = |ends, conductance, capacitance| Part { ends, conductance, capacitance };
/// let parts = vec![part([1, 2], 1e-3, 0.0), part([2, 3], 1e-3, 0.0), part([2, 0], 0.0, 1e-15)];
/// let mesh = Mesh { keep: vec![true, true, false, true], parts };
/// let reduced = reduce(&mesh, Limits { frequency: 1e9, error: 0.05 });
/// assert_eq!(reduced.eliminated, 1);
/// assert!(reduced.error < 0.01);
/// ```
#[must_use]
pub fn reduce(mesh: &Mesh, limits: Limits) -> Reduced {
    let mut work = Work::new(mesh);
    let mut result = Reduced::default();
    let omega = TAU * limits.frequency;
    let budget = if limits.error > 0.0 { limits.error.ln_1p() } else { 0.0 };
    let mut spent = 0.0;
    // Nodes without a capacitor cost nothing.
    let mut level = 0.0;
    loop {
        loop {
            let threshold = f64::min(level, slowest(budget - spent));
            let (count, slowest) = work.round(omega, threshold);
            if count == 0 {
                break;
            }
            result.eliminated += count;
            spent += cost(slowest);
        }
        let most = slowest(budget - spent);
        if level >= most {
            break;
        }
        level = if level == 0.0 { most * FIRST_LEVEL } else { level * 2.0 };
    }
    result.error = spent.exp_m1();
    result.parts = work.parts();
    result
}

/// What a round costs whose slowest node has the time constant `theta` over the period: the
/// logarithm of the factor on the error.
fn cost(theta: f64) -> f64 {
    let error = 2.0 * SQRT_2 * theta;
    error / (1.0 - error).sqrt()
}

/// The inverse of [`cost`].
fn slowest(cost: f64) -> f64 {
    if cost <= 0.0 {
        return 0.0;
    }
    // From error^2 = cost^2 (1 - error), and a little less because of rounding.
    let error = 2.0 * cost / (cost + (cost * cost + 4.0).sqrt());
    error / (2.0 * SQRT_2) * (1.0 - 1e-9)
}

fn pair(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

impl Work {
    fn new(mesh: &Mesh) -> Self {
        let highest = mesh.parts.iter().flat_map(|part| part.ends).max().unwrap_or(0) as usize;
        let mut keep = mesh.keep.clone();
        keep.resize(keep.len().max(highest + 1), false);
        keep[0] = true;
        // The bound holds only where all values are positive.
        let is_good = |value: f64| value >= 0.0 && value.is_finite();
        for part in &mesh.parts {
            if !(is_good(part.conductance) && is_good(part.capacitance)) {
                part.ends.iter().for_each(|end| keep[*end as usize] = true);
            }
        }
        let nodes = keep.len();
        let mut work = Self {
            keep,
            stars: vec![BTreeMap::new(); nodes],
            fixed: BTreeMap::new(),
            gone: vec![false; nodes],
        };
        for part in mesh.parts.iter().filter(|part| part.ends[0] != part.ends[1]) {
            work.add(part.ends, Edge { g: part.conductance, c: part.capacitance });
        }
        work
    }

    fn add(&mut self, [a, b]: [u32; 2], edge: Edge) {
        let stays = [a, b].map(|node| self.keep[node as usize]);
        if stays == [true, true] {
            return self.fixed.entry(pair(a, b)).or_default().add(edge);
        }
        for (from, to, stays) in [(a, b, stays[0]), (b, a, stays[1])] {
            if !stays {
                self.stars[from as usize].entry(to).or_default().add(edge);
            }
        }
    }

    fn edge(&self, a: u32, b: u32) -> Edge {
        let found = if !self.keep[a as usize] {
            self.stars[a as usize].get(&b)
        } else if !self.keep[b as usize] {
            self.stars[b as usize].get(&a)
        } else {
            self.fixed.get(&pair(a, b))
        };
        found.copied().unwrap_or_default()
    }

    /// Eliminates nodes of which no two are neighbours. Returns their number, and the largest
    /// ratio of capacitive to resistive admittance among them.
    fn round(&mut self, omega: f64, threshold: f64) -> (usize, f64) {
        let mut blocked = vec![false; self.keep.len()];
        let (mut count, mut slowest) = (0, 0.0);
        for node in 0..self.keep.len() {
            if self.keep[node] || self.gone[node] || blocked[node] {
                continue;
            }
            let star = &self.stars[node];
            let g: f64 = star.values().map(|edge| edge.g).sum();
            let c: f64 = star.values().map(|edge| edge.c).sum();
            let theta = omega * c / g;
            // Without a resistor the ratio is infinite or not a number.
            if theta.is_nan() || theta > threshold || star.len() > MOST_NEIGHBOURS {
                continue;
            }
            let star: Vec<_> = star.iter().map(|(to, edge)| (*to, *edge)).collect();
            let new = replacement(&star, g);
            if !self.is_smaller(&star, &new) {
                continue;
            }
            for (to, _) in &star {
                blocked[*to as usize] = true;
                self.stars[*to as usize].remove(&(node as u32));
            }
            for (ends, edge) in new {
                self.add(ends, edge);
            }
            self.stars[node].clear();
            self.gone[node] = true;
            count += 1;
            slowest = f64::max(slowest, theta);
        }
        (count, slowest)
    }

    /// Whether the new edges take no more elements than the old ones.
    fn is_smaller(&self, star: &[(u32, Edge)], new: &[([u32; 2], Edge)]) -> bool {
        let old: usize = star.iter().map(|(_, edge)| edge.count()).sum();
        let mut added = 0;
        for ([a, b], edge) in new {
            let before = self.edge(*a, *b);
            let mut after = before;
            after.add(*edge);
            added += after.count().saturating_sub(before.count());
        }
        added <= old
    }

    fn parts(self) -> Vec<Part> {
        let part = |ends, edge: Edge| Part { ends, conductance: edge.g, capacitance: edge.c };
        let mut parts: Vec<Part> =
            self.fixed.into_iter().map(|(ends, edge)| part(ends, edge)).collect();
        for (node, star) in self.stars.iter().enumerate() {
            let node = node as u32;
            // Two nodes that do not stay both have the edge.
            let is_first = |to: u32| self.keep[to as usize] || node < to;
            let own = star.iter().filter(|(to, _)| is_first(**to));
            parts.extend(own.map(|(to, edge)| part([node, *to], *edge)));
        }
        parts
    }
}

/// The edges between the neighbours of a node that take its place. `g` is the sum of its
/// conductances.
fn replacement(star: &[(u32, Edge)], g: f64) -> Vec<([u32; 2], Edge)> {
    let mut new = Vec::new();
    for (index, (a, first)) in star.iter().enumerate() {
        for (b, second) in &star[index + 1..] {
            let edge = Edge {
                g: first.g * second.g / g,
                c: (first.g * second.c + second.g * first.c) / g,
            };
            if edge.count() > 0 {
                new.push(([*a, *b], edge));
            }
        }
    }
    new
}
