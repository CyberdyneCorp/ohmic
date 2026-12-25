//! Checks that every model must pass, whatever its equations.
//!
//! Each deck holds one element. The solution vector is random: these checks
//! need no solution of the circuit.

use ohmic_device::EvalContext;
use proptest::prelude::*;

use crate::circuit::{Circuit, Moment, STATIC, Solution};
use crate::deck::Deck;

const DECKS: &[(&str, &str)] = &[
    ("resistor", "r1 a b 2k tc1=1m m=3"),
    ("wire", "r1 a b 0"),
    ("capacitor", "c1 a b 1n"),
    ("inductor", "l1 a b 1u"),
    ("coupled inductors", "l1 a b 1u\nl2 c d 4u\nk1 l1 l2 0.7"),
    ("voltage source", "v1 a b 3"),
    ("current source", "i1 a b 3"),
    ("vcvs", "e1 a b c d 3"),
    ("vccs", "g1 a b c d 3 m=2"),
    ("cccs", "v1 c d 1\nf1 a b v1 3"),
    ("ccvs", "v1 c d 1\nh1 a b v1 3"),
    ("switch", "s1 a b c d sw\n.model sw sw vt=0.3 vh=0.1 ron=2 roff=1k"),
    ("simple diode", "d1 a b dm\n.model dm d"),
    (
        "full diode",
        "d1 a b dm area=2 pj=3 m=2 temp=60
         .model dm d is=1e-13 n=1.3 rs=5 cjo=2p vj=0.8 m=0.4 tt=5n bv=3 ibv=1m nbv=1.5 isr=1e-10",
    ),
    (
        "diode with sidewall and knees",
        "d1 a b dm area=2 pj=3
         .model dm d is=1e-13 jsw=1e-14 ns=1.2 ikf=1m ikr=1u ikp=2m cjo=2p cjsw=1p mjsw=0.3 php=0.7 jtun=1e-12 jtunsw=1e-13 tlev=2 tlevc=1 cta=1m tt=1n",
    ),
    ("simple npn", "q1 a b c qm\n.model qm npn"),
    ("full npn", "q1 a b c d qm area=2 areab=3 areac=4 m=2 temp=50\n.model qm npn is=1e-15 bf=80 br=3 nf=1.02 nr=1.01 vaf=30 var=10 ikf=5m ikr=2m ise=1e-13 ne=1.6 isc=1e-13 nc=1.7 rb=200 rbm=30 rc=20 re=2 cje=1p cjc=2p cjs=3p mjs=0.4 xcjc=0.6 tf=0.3n xtf=3 vtf=2 itf=5m tr=10n iss=1e-15 xtb=1.2"),
    ("npn with crowding", "q1 a b c qm\n.model qm npn is=1e-15 rb=200 rbm=30 irb=10u nkf=0.6 ikf=1m vaf=20 ibe=2e-15 ibc=3e-15"),
    ("npn with excess phase", "q1 a b c qm\n.model qm npn is=1e-15 tf=1n ptf=40 cje=1p re=3 xtf=2 itf=1m"),
    ("full pnp", "q1 a b c d qm m=2\n.model qm pnp is=1e-15 bf=40 vaf=30 ikf=5m rb=200 rbm=30 rc=20 re=2 cje=1p cjc=2p cjs=3p mjs=0.4 iss=1e-14 xcjc=0.7 tf=1n tr=10n"),
    ("simple njf", "j1 a b c jm\n.model jm njf"),
    ("full njf", "j1 a b c jm area=2 m=2 temp=70\n.model jm njf vto=-1.5 beta=1m lambda=0.02 b=0.6 rd=20 rs=10 cgs=2p cgd=1p is=1e-13 n=1.1 bex=-1.5 tcv=2m xti=3"),
    ("full pjf", "j1 a b c jm\n.model jm pjf vto=-1.5 beta=1m lambda=0.02 b=1.3 cgs=2p cgd=1p rs=10"),
    ("simple nmos", "m1 a b c d mm\n.model mm nmos vto=0.6"),
    ("full nmos", "m1 a b c d mm w=20u l=2u ad=40p as=30p pd=20u ps=15u m=2 temp=80\n.model mm nmos vto=0.7 kp=50u gamma=0.5 phi=0.7 lambda=0.03 rd=30 rs=20 tox=20n cgso=0.2n cgdo=0.3n cgbo=0.1n cj=0.2m cjsw=0.3n js=1u ld=0.1u"),
    ("full pmos", "m1 a b c d mm w=20u l=2u ad=40p as=30p\n.model mm pmos vto=-0.7 gamma=0.5 lambda=0.03 tox=20n nsub=1e16 rsh=10 cbd=0.1p cbs=0.2p cgso=0.2n"),
];

fn text(name: &str) -> String {
    let found = DECKS.iter().find(|(known, _)| *known == name).unwrap();
    found.1.to_owned()
}

/// A generator of bias points: mostly around the junctions, sometimes far away.
fn voltage() -> impl Strategy<Value = f64> {
    prop_oneof![4 => -1.0..1.0f64, 2 => -5.0..5.0f64, 1 => Just(0.0)]
}

/// One solution vector for a circuit of any size used here.
fn bias() -> impl Strategy<Value = Vec<f64>> {
    prop::collection::vec(voltage(), 12)
}

fn solution(circuit: &Circuit, bias: &[f64]) -> Vec<f64> {
    let mut x: Vec<f64> = bias.iter().copied().cycle().take(circuit.size()).collect();
    x[0] = 0.0;
    x
}

/// Fourth-order central difference of `f` and `q` by unknown `column`.
fn difference(
    circuit: &Circuit,
    x: &[f64],
    state: &[f64],
    column: usize,
    step: f64,
) -> (Vec<f64>, Vec<f64>) {
    let at = |factor: f64| {
        let mut moved = x.to_vec();
        moved[column] += factor * step;
        // One time step away from `x`: only so do all charges have a derivative.
        let cx = EvalContext { accepted: Some(state), ..circuit.context(&moved, state, STATIC) };
        circuit.evaluate(&cx)
    };
    let points = [at(-2.0), at(-1.0), at(1.0), at(2.0)];
    let slope = |pick: fn(&crate::circuit::Loads) -> &Vec<f64>| {
        (0..x.len())
            .map(|row| {
                let v = points.each_ref().map(|loads| pick(loads)[row]);
                (v[0] - 8.0 * v[1] + 8.0 * v[2] - v[3]) / (12.0 * step)
            })
            .collect()
    };
    (slope(|loads| &loads.f), slope(|loads| &loads.q))
}

/// Compares the matrices with finite differences, for every row and column:
/// a derivative that has no matrix entry is caught as well.
fn derivatives_match(circuit: &Circuit, x: &[f64]) -> Result<(), TestCaseError> {
    const STEP: f64 = 2e-5;
    let state = circuit.settle(x, STATIC).expect("limiting never ends at a fixed bias");
    let here = circuit.load(x, &state, STATIC);
    prop_assert!(!here.limited);
    // Meyer's capacitances have corners themselves. Within reach of one, a
    // capacitance is off by its slope, about 1 / phi of itself per volt.
    let capacitance = here.c.iter().flatten().fold(0.0, |most: f64, v| most.max(v.abs()));
    let corner = 2.0 * STEP * capacitance;
    for column in 1..x.len() {
        let (by_f, by_q) = difference(circuit, x, &state, column, STEP);
        for row in 1..x.len() {
            let pairs = [
                ("f", here.g[row][column], by_f[row], &here.g[row], here.f[row], 0.0),
                ("q", here.c[row][column], by_q[row], &here.c[row], here.q[row], corner),
            ];
            for (what, exact, estimate, line, value, corner) in pairs {
                let largest = line.iter().fold(0.0, |most: f64, v| most.max(v.abs()));
                // Cancellation in the difference, plus corners within its reach.
                let allowed = 1e-14 * value.abs() / STEP + 1e-5 * largest + corner + 1e-28;
                prop_assert!(
                    (exact - estimate).abs() <= allowed,
                    "d{what}[{}]/dx[{}] = {exact:e}, but differences give {estimate:e} at {x:?}",
                    circuit.topology.unknowns[row].name,
                    circuit.topology.unknowns[column].name,
                );
            }
        }
    }
    Ok(())
}

/// The currents, charges and matrix columns of a device sum to zero over the nodes.
fn conserves(circuit: &Circuit, x: &[f64], moment: Moment) -> Result<(), TestCaseError> {
    let state = vec![0.0; circuit.topology.states];
    let first = circuit.load(x, &state, Moment { first_iteration: true, ..moment });
    for loads in [circuit.load(x, &first.state, moment), first] {
        for values in [&loads.f, &loads.q] {
            let nodes = circuit.conserving();
            let sum: f64 = nodes.iter().map(|&row| values[row]).sum();
            let size: f64 = nodes.iter().map(|&row| values[row].abs()).sum();
            prop_assert!(sum.abs() <= 1e-12 * size, "{sum:e} is left of {size:e} at {x:?}");
        }
    }
    Ok(())
}

/// While a device limits, it must return the tangent at the voltage it chose:
/// two evaluations from the same state differ by exactly the matrix times the step.
fn limiting_is_affine(circuit: &Circuit, x: &[f64], y: &[f64]) -> Result<(), TestCaseError> {
    let state = vec![0.0; circuit.topology.states];
    let first = Moment { first_iteration: true, ..STATIC };
    let (at_x, at_y) = (circuit.load(x, &state, first), circuit.load(y, &state, first));
    for row in 1..x.len() {
        for (from, to, matrix) in [(&at_x.f, &at_y.f, &at_x.g), (&at_x.q, &at_y.q, &at_x.c)] {
            let terms = (1..x.len()).map(|column| matrix[row][column] * (y[column] - x[column]));
            let (mut expected, mut size) = (from[row], from[row].abs() + to[row].abs());
            for term in terms {
                expected += term;
                size += term.abs();
            }
            prop_assert!((to[row] - expected).abs() <= 1e-12 * size, "row {row}: {x:?} to {y:?}");
        }
    }
    Ok(())
}

fn check(name: &str) {
    let circuit = Circuit::new(&text(name));
    // The base resistance multiplies an unlimited voltage; its product is not affine.
    let affine = !text(name).contains("rb=");
    let config = ProptestConfig { cases: 300, failure_persistence: None, ..Default::default() };
    proptest!(config, |(first in bias(), second in bias())| {
        let (x, y) = (solution(&circuit, &first), solution(&circuit, &second));
        derivatives_match(&circuit, &x)?;
        conserves(&circuit, &x, STATIC)?;
        if affine {
            limiting_is_affine(&circuit, &x, &y)?;
        }
    });
}

/// Values stay finite at any bias, from any earlier bias.
fn stays_finite(name: &str) {
    const EXTREMES: [f64; 9] = [-1e6, -1e3, -50.0, -1.0, 0.0, 1.0, 50.0, 1e3, 1e6];
    for celsius in [-55.0, 27.0, 175.0] {
        let circuit = Circuit::at(&text(name), celsius);
        let mut state = vec![0.0; circuit.topology.states];
        let mut moment = Moment { first_iteration: true, ..STATIC };
        for seed in 0..1000usize {
            let mut digits = seed.wrapping_mul(2_654_435_761);
            let x: Vec<f64> = (0..circuit.size())
                .map(|at| {
                    digits = digits.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(at + 1);
                    if at == 0 { 0.0 } else { EXTREMES[(digits >> 33) % EXTREMES.len()] }
                })
                .collect();
            let loads = circuit.load(&x, &state, moment);
            moment.first_iteration = false;
            let matrices = loads.g.iter().chain(&loads.c).flatten();
            let all = loads.f.iter().chain(&loads.q).chain(&loads.state).chain(matrices);
            for value in all {
                assert!(value.is_finite(), "{name}: {value} at {x:?} from {state:?}");
            }
            // Noise evaluates without limiting.
            for source in circuit.noise_sources(&Solution { x, state }) {
                assert!(source.white.is_finite() && source.flicker.is_finite(), "{source:?}");
            }
            state = loads.state;
        }
    }
}

macro_rules! conformance {
    ($($test:ident: $name:literal,)*) => {
        $(
            #[test]
            fn $test() {
                check($name);
                stays_finite($name);
            }
        )*

        #[test]
        fn every_deck_is_checked() {
            let checked = [$($name),*];
            assert_eq!(checked.len(), DECKS.len());
            for (name, _) in DECKS {
                assert!(checked.contains(name), "{name}");
                assert!(!Deck::parse(&text(name)).elements.is_empty());
            }
        }
    };
}

conformance! {
    resistor: "resistor",
    wire: "wire",
    capacitor: "capacitor",
    inductor: "inductor",
    coupled_inductors: "coupled inductors",
    voltage_source: "voltage source",
    current_source: "current source",
    vcvs: "vcvs",
    vccs: "vccs",
    cccs: "cccs",
    ccvs: "ccvs",
    switch: "switch",
    simple_diode: "simple diode",
    full_diode: "full diode",
    diode_with_sidewall_and_knees: "diode with sidewall and knees",
    simple_npn: "simple npn",
    full_npn: "full npn",
    npn_with_crowding: "npn with crowding",
    npn_with_excess_phase: "npn with excess phase",
    full_pnp: "full pnp",
    simple_njf: "simple njf",
    full_njf: "full njf",
    full_pjf: "full pjf",
    simple_nmos: "simple nmos",
    full_nmos: "full nmos",
    full_pmos: "full pmos",
}
