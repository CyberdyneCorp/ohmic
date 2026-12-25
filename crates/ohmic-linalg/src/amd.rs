//! Approximate minimum degree ordering (P. R. Amestoy, T. A. Davis and
//! I. S. Duff, SIAM J. Matrix Anal. Appl. 17(4), 1996).
//!
//! The graph is kept as a quotient graph. An eliminated node becomes an
//! *element* whose members form a clique, so storage never grows beyond the
//! input. Nodes with the same neighbours are merged and eliminated together.

use crate::pattern::{NONE, narrow};

/// Orders the nodes of an undirected graph to keep elimination fill low.
///
/// `neighbours[i]` lists each neighbour of `i` once, without `i`, and the lists
/// are symmetric. The result gives the node to eliminate at each step.
pub(crate) fn minimum_degree(neighbours: Vec<Vec<u32>>) -> Vec<u32> {
    let size = neighbours.len();
    let dense = dense_nodes(&neighbours);
    let mut graph = Quotient::new(neighbours, &dense);
    while let Some(pivot) = graph.degrees.pop_minimum() {
        graph.eliminate(pivot);
    }
    graph.order.extend(dense);
    debug_assert_eq!(graph.order.len(), size);
    graph.order
}

/// Nodes such as supply rails, which touch so many others that updating them
/// at every step costs more than eliminating them last, by rising degree.
fn dense_nodes(neighbours: &[Vec<u32>]) -> Vec<u32> {
    let limit = (100 * neighbours.len()).isqrt().max(16);
    let mut dense: Vec<u32> =
        (0..narrow(neighbours.len())).filter(|&i| neighbours[i as usize].len() > limit).collect();
    dense.sort_by_key(|&i| neighbours[i as usize].len());
    dense
}

struct Quotient {
    /// How many merged nodes a live variable stands for. Zero for elements
    /// and for nodes that were merged, eliminated or set aside.
    weight: Vec<usize>,
    /// For a variable, neighbours not covered by an element. For an element,
    /// its members.
    variables: Vec<Vec<u32>>,
    /// For a variable, the elements it belongs to.
    elements: Vec<Vec<u32>>,
    /// Total weight of a live element, zero otherwise.
    element_weight: Vec<usize>,
    /// Upper bound on the degree of a live variable.
    degree: Vec<usize>,
    degrees: DegreeLists,
    /// Weight of an element outside the current pivot's element.
    outside: Vec<usize>,
    /// Pivot for which `outside` was computed.
    outside_for: Vec<u32>,
    mark: Vec<usize>,
    tag: usize,
    /// Linked list of the nodes merged into each variable.
    next_merged: Vec<u32>,
    last_merged: Vec<u32>,
    /// Total weight of live variables.
    remaining: usize,
    order: Vec<u32>,
}

impl Quotient {
    fn new(mut neighbours: Vec<Vec<u32>>, dense: &[u32]) -> Self {
        let size = neighbours.len();
        let mut weight = vec![1; size];
        for &node in dense {
            weight[node as usize] = 0;
        }
        let mut degrees = DegreeLists::new(size);
        let mut degree = vec![0; size];
        for node in 0..size {
            if weight[node] == 0 {
                neighbours[node] = Vec::new();
                continue;
            }
            neighbours[node].retain(|&other| weight[other as usize] > 0);
            degree[node] = neighbours[node].len();
            degrees.insert(narrow(node), degree[node]);
        }
        Self {
            weight,
            variables: neighbours,
            elements: vec![Vec::new(); size],
            element_weight: vec![0; size],
            degree,
            degrees,
            outside: vec![0; size],
            outside_for: vec![NONE; size],
            mark: vec![0; size],
            tag: 0,
            next_merged: vec![NONE; size],
            last_merged: (0..narrow(size)).collect(),
            remaining: size - dense.len(),
            order: Vec::with_capacity(size),
        }
    }

    fn eliminate(&mut self, pivot: u32) {
        self.remaining -= self.weight[pivot as usize];
        self.weight[pivot as usize] = 0;
        let mut members = self.gather_members(pivot);
        let mut front: usize = members.iter().map(|&i| self.weight[i as usize]).sum();
        self.measure_overlap(pivot, &members);
        let front_tag = self.tag;
        for &member in &members {
            front -= self.update_member(member, pivot, front_tag);
        }
        members.retain(|&i| self.weight[i as usize] > 0);
        self.merge_indistinguishable(&members);
        members.retain(|&i| self.weight[i as usize] > 0);

        for &member in &members {
            let i = member as usize;
            let others = self.remaining - self.weight[i];
            self.degree[i] = (self.degree[i] + front - self.weight[i]).min(others);
            self.degrees.insert(member, self.degree[i]);
        }
        self.element_weight[pivot as usize] = front;
        self.variables[pivot as usize] = members;
        self.emit(pivot);
    }

    /// Forms the new element: every live neighbour of the pivot, taken out of
    /// the degree lists and marked. Elements of the pivot are absorbed.
    fn gather_members(&mut self, pivot: u32) -> Vec<u32> {
        self.tag += 1;
        let mut members = Vec::new();
        let absorbed = std::mem::take(&mut self.elements[pivot as usize]);
        for source in absorbed.into_iter().chain([pivot]) {
            self.element_weight[source as usize] = 0;
            for variable in std::mem::take(&mut self.variables[source as usize]) {
                let i = variable as usize;
                if self.weight[i] > 0 && self.mark[i] != self.tag {
                    self.mark[i] = self.tag;
                    self.degrees.remove(variable, self.degree[i]);
                    members.push(variable);
                }
            }
        }
        members
    }

    /// Computes, for every element that shares members with the new one, the
    /// weight of its members outside the new one.
    fn measure_overlap(&mut self, pivot: u32, members: &[u32]) {
        for &member in members {
            for &element in &self.elements[member as usize] {
                let e = element as usize;
                if self.element_weight[e] == 0 {
                    continue;
                }
                if self.outside_for[e] != pivot {
                    self.outside_for[e] = pivot;
                    self.outside[e] = self.element_weight[e];
                }
                self.outside[e] -= self.weight[member as usize];
            }
        }
    }

    /// Prunes the lists of a member and bounds its degree outside the new
    /// element. A member with nothing outside is eliminated with the pivot,
    /// and its weight is returned.
    fn update_member(&mut self, member: u32, pivot: u32, front_tag: usize) -> usize {
        let i = member as usize;
        let mut external = 0;
        let (element_weight, outside) = (&mut self.element_weight, &self.outside);
        self.elements[i].retain(|&element| {
            let e = element as usize;
            if element_weight[e] > 0 && outside[e] == 0 {
                // Contained in the new element, so it carries no information.
                element_weight[e] = 0;
            }
            external += if element_weight[e] > 0 { outside[e] } else { 0 };
            element_weight[e] > 0
        });
        let (weight, mark) = (&self.weight, &self.mark);
        self.variables[i].retain(|&other| {
            let keep = weight[other as usize] > 0 && mark[other as usize] != front_tag;
            external += if keep { weight[other as usize] } else { 0 };
            keep
        });
        if external == 0 {
            let eliminated = std::mem::take(&mut self.weight[i]);
            self.remaining -= eliminated;
            self.join(pivot, member);
            return eliminated;
        }
        self.degree[i] = self.degree[i].min(external);
        self.elements[i].push(pivot);
        0
    }

    /// Merges members whose element and variable lists are equal.
    fn merge_indistinguishable(&mut self, members: &[u32]) {
        let mut hashed: Vec<(u64, u32)> = members.iter().map(|&i| (self.hash(i), i)).collect();
        hashed.sort_unstable();
        for (start, &(hash, kept)) in hashed.iter().enumerate() {
            let same_hash = hashed[start + 1..].iter().take_while(|&&(other, _)| other == hash);
            if self.weight[kept as usize] == 0 || same_hash.clone().next().is_none() {
                continue;
            }
            self.tag += 1;
            let lists = [&self.elements[kept as usize], &self.variables[kept as usize]];
            for &other in lists.into_iter().flatten() {
                self.mark[other as usize] = self.tag;
            }
            let counts = (self.elements[kept as usize].len(), self.variables[kept as usize].len());
            // Indices of equal lists cannot overlap by accident: a node is
            // either an element or a variable.
            for &(_, candidate) in same_hash {
                let c = candidate as usize;
                let equal = self.weight[c] > 0
                    && counts == (self.elements[c].len(), self.variables[c].len())
                    && self.lists(candidate).all(|&other| self.mark[other as usize] == self.tag);
                if equal {
                    self.weight[kept as usize] += std::mem::take(&mut self.weight[c]);
                    self.degree[kept as usize] = self.degree[kept as usize].min(self.degree[c]);
                    self.elements[c] = Vec::new();
                    self.variables[c] = Vec::new();
                    self.join(kept, candidate);
                }
            }
        }
    }

    fn lists(&self, variable: u32) -> impl Iterator<Item = &u32> {
        self.elements[variable as usize].iter().chain(&self.variables[variable as usize])
    }

    fn hash(&self, variable: u32) -> u64 {
        self.lists(variable).map(|&other| u64::from(other)).sum()
    }

    /// Appends the nodes merged into `from`, and itself, to those of `into`.
    fn join(&mut self, into: u32, from: u32) {
        self.next_merged[self.last_merged[into as usize] as usize] = from;
        self.last_merged[into as usize] = self.last_merged[from as usize];
    }

    fn emit(&mut self, pivot: u32) {
        let mut node = pivot;
        while node != NONE {
            self.order.push(node);
            node = self.next_merged[node as usize];
        }
    }
}

/// Doubly linked lists of variables by degree.
struct DegreeLists {
    heads: Vec<u32>,
    next: Vec<u32>,
    previous: Vec<u32>,
    /// No list below this degree has a member.
    minimum: usize,
}

impl DegreeLists {
    fn new(size: usize) -> Self {
        let empty = vec![NONE; size];
        Self { heads: empty.clone(), next: empty.clone(), previous: empty, minimum: 0 }
    }

    fn insert(&mut self, node: u32, degree: usize) {
        let head = std::mem::replace(&mut self.heads[degree], node);
        self.next[node as usize] = head;
        self.previous[node as usize] = NONE;
        if head != NONE {
            self.previous[head as usize] = node;
        }
        self.minimum = self.minimum.min(degree);
    }

    fn remove(&mut self, node: u32, degree: usize) {
        let (next, previous) = (self.next[node as usize], self.previous[node as usize]);
        if previous == NONE {
            self.heads[degree] = next;
        } else {
            self.next[previous as usize] = next;
        }
        if next != NONE {
            self.previous[next as usize] = previous;
        }
    }

    fn pop_minimum(&mut self) -> Option<u32> {
        while let Some(&head) = self.heads.get(self.minimum) {
            if head != NONE {
                self.remove(head, self.minimum);
                return Some(head);
            }
            self.minimum += 1;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;

    fn graph(size: usize, edges: impl IntoIterator<Item = (usize, usize)>) -> Vec<Vec<u32>> {
        let mut sets = vec![BTreeSet::new(); size];
        for (a, b) in edges {
            if a != b {
                sets[a].insert(narrow(b));
                sets[b].insert(narrow(a));
            }
        }
        sets.into_iter().map(|set| set.into_iter().collect()).collect()
    }

    /// Edges of the elimination graph that the input lacks, checking on the
    /// way that `order` is a permutation.
    fn fill(neighbours: &[Vec<u32>], order: &[u32]) -> usize {
        let mut sets: Vec<BTreeSet<u32>> =
            neighbours.iter().map(|list| list.iter().copied().collect()).collect();
        assert_eq!(order.iter().collect::<BTreeSet<_>>().len(), neighbours.len());
        assert_eq!(order.len(), neighbours.len());
        let mut added = 0;
        for &pivot in order {
            let front: Vec<u32> = std::mem::take(&mut sets[pivot as usize]).into_iter().collect();
            for &i in &front {
                sets[i as usize].remove(&pivot);
                for &j in &front {
                    added += usize::from(i < j && sets[i as usize].insert(j));
                    if i != j {
                        sets[j as usize].insert(i);
                    }
                }
            }
        }
        added
    }

    fn grid(side: usize) -> Vec<Vec<u32>> {
        let at = move |x: usize, y: usize| x * side + y;
        graph(
            side * side,
            (0..side).flat_map(move |x| {
                (0..side).flat_map(move |y| {
                    [(at(x, y), at((x + 1) % side, y)), (at(x, y), at(x, (y + 1) % side))]
                        .into_iter()
                        .take(if x + 1 < side && y + 1 < side { 2 } else { 0 })
                })
            }),
        )
    }

    #[test]
    fn trees_and_stars_have_no_fill() {
        let tree = graph(200, (1..200).map(|k| (k, (k * 7919) % k)));
        assert_eq!(fill(&tree, &minimum_degree(tree.clone())), 0);
        // The hub exceeds the dense limit and must come last.
        let star = graph(500, (1..500).map(|k| (0, k)));
        let order = minimum_degree(star.clone());
        assert_eq!(order[499], 0);
        assert_eq!(fill(&star, &order), 0);
    }

    #[test]
    fn cliques_and_empty_graphs() {
        assert!(minimum_degree(Vec::new()).is_empty());
        assert_eq!(fill(&graph(5, []), &minimum_degree(graph(5, []))), 0);
        let clique = graph(12, (0..12).flat_map(|a| (0..a).map(move |b| (a, b))));
        assert_eq!(fill(&clique, &minimum_degree(clique.clone())), 0);
    }

    #[test]
    fn grid_fill_is_far_below_the_natural_order() {
        let grid = grid(30);
        let natural: Vec<u32> = (0..900).collect();
        let (ordered, natural) =
            (fill(&grid, &minimum_degree(grid.clone())), fill(&grid, &natural));
        assert!(3 * ordered < natural, "{ordered} against {natural}");
    }

    /// Greedy exact minimum degree, the quality the approximation aims at.
    fn exact_minimum_degree(neighbours: &[Vec<u32>]) -> Vec<u32> {
        let mut sets: Vec<BTreeSet<u32>> =
            neighbours.iter().map(|list| list.iter().copied().collect()).collect();
        let mut left: BTreeSet<u32> = (0..narrow(neighbours.len())).collect();
        let mut order = Vec::new();
        while let Some(&pivot) = left.iter().min_by_key(|&&i| sets[i as usize].len()) {
            left.remove(&pivot);
            order.push(pivot);
            let front = std::mem::take(&mut sets[pivot as usize]);
            for &i in &front {
                sets[i as usize].extend(front.iter().filter(|&&j| j != i));
                sets[i as usize].remove(&pivot);
            }
        }
        order
    }

    proptest! {
        #[test]
        fn fill_is_close_to_exact_minimum_degree(
            (n, edges) in (1..60_usize)
                .prop_flat_map(|n| (Just(n), prop::collection::vec((0..n, 0..n), 0..3 * n)))
        ) {
            let graph = graph(n, edges);
            let approximate = fill(&graph, &minimum_degree(graph.clone()));
            let exact = fill(&graph, &exact_minimum_degree(&graph));
            prop_assert!(approximate <= exact + exact / 2 + 20, "{approximate} against {exact}");
        }
    }
}
