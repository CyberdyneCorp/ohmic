//! Random circuits, checked by a program that is too simple to be wrong.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use std::fmt::Write as _;

use common::{cell, verdict};
use ohmic_lvs::Verdict;
use proptest::prelude::*;

/// Devices stay as they are drawn, so that the graphs are those that the test has made.
const PLAIN: &str = ".device n kind=transistor parallel=no\n.device c kind=capacitor swap=yes \
                     parallel=no series=no";

/// Drain, gate and source, and the width.
type Transistor = ([usize; 3], usize);

fn write(devices: &[Transistor], names: &[usize]) -> String {
    let mut out = String::new();
    for (at, ([drain, gate, source], width)) in devices.iter().enumerate() {
        let [d, g, s] = [drain, gate, source].map(|&net| names[net]);
        let _ = writeln!(out, "M{at} n{d} n{g} n{s} bulk n w={width}u l=1u");
    }
    out
}

fn sorted(devices: &[Transistor], places: &[usize]) -> Vec<Transistor> {
    let mut found: Vec<_> = devices
        .iter()
        .map(|&([d, g, s], width)| {
            let [d, g, s] = [places[d], places[g], places[s]];
            ([d.min(s), g, d.max(s)], width)
        })
        .collect();
    found.sort_unstable();
    found
}

/// Every order of the numbers below `count`.
fn orders(count: usize) -> Vec<Vec<usize>> {
    if count == 0 {
        return vec![Vec::new()];
    }
    let shorter = orders(count - 1);
    let insert = |at: usize| {
        shorter.iter().map(move |order| {
            let mut order = order.clone();
            order.insert(at, count - 1);
            order
        })
    };
    (0..count).flat_map(insert).collect()
}

/// Whether some way to exchange the nets makes one circuit the other. The first `fixed`
/// nets are pins.
fn is_same(own: &[Transistor], other: &[Transistor], fixed: usize) -> bool {
    let target = sorted(other, &(0..NETS).collect::<Vec<_>>());
    let keeps = |order: &&Vec<usize>| (0..fixed).all(|net| order[net] == net);
    orders(NETS).iter().filter(keeps).any(|order| sorted(own, order) == target)
}

const NETS: usize = 5;

fn transistor() -> impl Strategy<Value = Transistor> {
    ([0..NETS, 0..NETS, 0..NETS], 1..3_usize)
}

fn circuit() -> impl Strategy<Value = Vec<Transistor>> {
    prop::collection::vec(transistor(), 1..7)
}

fn order(count: usize) -> impl Strategy<Value = Vec<usize>> {
    Just((0..count).collect::<Vec<_>>()).prop_shuffle()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    /// The second circuit is the first with other names and up to two changes, so that both
    /// answers are common.
    #[test]
    fn the_verdict_is_that_of_trying_every_way(
        own in circuit(),
        names in order(NETS),
        changes in prop::collection::vec((any::<prop::sample::Index>(), transistor()), 0..3),
        fixed in 0..3_usize,
    ) {
        let mut other: Vec<Transistor> = own
            .iter()
            .map(|&(nets, width)| {
                let place = |net: usize| if fixed == 0 { names[net] } else { net };
                (nets.map(place), width)
            })
            .collect();
        for (at, change) in changes {
            let at = at.index(other.len());
            other[at] = change;
        }
        other.reverse();
        let same = is_same(&own, &other, fixed);
        let pins = (0..fixed).fold("bulk".to_owned(), |pins, net| format!("{pins} n{net}"));
        let plain: Vec<usize> = (0..NETS).collect();
        let [layout, schematic] = [&own, &other].map(|c| cell(&pins, &write(c, &plain)));
        let expected = if same { Verdict::Match } else { Verdict::Mismatch };
        prop_assert_eq!(verdict(&layout, &schematic, PLAIN), expected);
    }
}

/// Capacitors between numbered nets.
fn capacitors(edges: impl IntoIterator<Item = (usize, usize)>) -> String {
    edges.into_iter().enumerate().fold(String::new(), |mut out, (at, (a, b))| {
        let _ = writeln!(out, "C{at} n{a} n{b} 1p");
        out
    })
}

#[test]
fn rings_that_look_alike_from_every_net_are_told_apart() {
    let ring = |start: usize, count: usize| {
        (0..count).map(move |at| (start + at, start + (at + 1) % count))
    };
    let [one, two] = [capacitors(ring(0, 6)), capacitors(ring(0, 3).chain(ring(3, 3)))];
    assert_eq!(verdict(&one, &two, PLAIN), Verdict::Mismatch);
    let turned = capacitors(ring(0, 6).map(|(a, b)| (5 - b, 5 - a)));
    assert_eq!(verdict(&one, &turned, PLAIN), Verdict::Match);
}

/// The rook's graph and that of Shrikhande: in both, every two nets have the same number of
/// neighbours in common. Only trying one net after the other shows that they differ.
#[test]
fn two_strongly_regular_circuits_are_told_apart() {
    let graph = |is_edge: fn(usize, usize) -> bool| {
        let pairs = (0..16).flat_map(|a| (a + 1..16).map(move |b| (a, b)));
        capacitors(pairs.filter(|&(a, b)| is_edge(a, b)))
    };
    let rook = graph(|a, b| a / 4 == b / 4 || a % 4 == b % 4);
    let shrikhande = graph(|a, b| {
        let step = ((b / 4 + 4 - a / 4) % 4, (b % 4 + 4 - a % 4) % 4);
        matches!(step, (0, 1 | 3) | (1 | 3, 0) | (1, 1) | (3, 3))
    });
    assert_eq!(rook.lines().count(), shrikhande.lines().count());
    assert_eq!(verdict(&rook, &shrikhande, PLAIN), Verdict::Mismatch);
    assert_eq!(verdict(&rook, &rook, PLAIN), Verdict::Match);
    assert_eq!(verdict(&shrikhande, &shrikhande, PLAIN), Verdict::Match);
}
