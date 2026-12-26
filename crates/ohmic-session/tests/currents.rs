//! The current into every terminal: that it is the one a source of 0 V in
//! series measures, that the currents into a node cancel, and that asking for
//! them changes no result.
#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::{CancelToken, SimResult};
use ohmic_results::{MemorySink, ResultSink, Run, Silent, Table, TableInfo};
use ohmic_session::{DeviceSetting, LoadContext, Session};

/// Keeps the table and the currents beside it.
#[derive(Default)]
struct Kept {
    memory: MemorySink,
    currents: Vec<(f64, Vec<f64>)>,
}

impl ResultSink for Kept {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.memory.begin(info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        self.memory.row(row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.currents.push((at, currents.to_vec()));
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        self.memory.end()
    }
}

fn load(netlist: &str, terminal_currents: bool) -> Session {
    let context = LoadContext { terminal_currents, ..LoadContext::default() };
    let (session, loaded) =
        Session::parse_in(PathBuf::from("test.cir"), netlist.to_owned(), &[], context);
    session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics))
}

fn run(session: &mut Session) -> (Table, Vec<(f64, Vec<f64>)>) {
    let spec = session.analyses()[0].clone();
    let mut kept = Kept::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut kept, observer: &mut Silent, cancel: &cancel };
    session.run(&spec, &mut run).unwrap();
    (kept.memory.into_tables().remove(0), kept.currents)
}

/// The largest difference between two waveforms and the largest value of one.
fn compare(pairs: impl Iterator<Item = (f64, f64)>) -> (f64, f64) {
    pairs.fold((0.0, 0.0), |(error, size): (f64, f64), (a, b)| {
        (error.max((a - b).abs()), size.max(b.abs()))
    })
}

/// Every source `v_<element>_<terminal>` of 0 V must carry the current into
/// that terminal. Returns how many there were.
fn check_against_sources(netlist: &str, tolerance: f64) -> usize {
    let mut session = load(netlist, true);
    let (table, currents) = run(&mut session);
    let terminals = &session.deck().circuit.detached.as_ref().unwrap().terminals;
    assert_eq!(table.rows(), currents.len());
    let mut checked = 0;
    for (at, terminal) in terminals.iter().enumerate() {
        let source = format!("i(v_{}_{})", terminal.element, terminal.index);
        let Some(column) = table.info.variables.iter().position(|v| v.name == source) else {
            continue;
        };
        let measured = (0..table.rows()).map(|row| table.columns[column][row]);
        let (error, size) = compare(currents.iter().map(|(_, all)| all[at]).zip(measured));
        println!("{source}: {error:.1e} of {size:.1e}");
        assert!(error <= tolerance * size + 1e-11, "{source}: {error:e} of {size:e}");
        checked += 1;
    }
    checked
}

/// The largest sum of currents into a node, relative to the largest current of
/// any terminal there.
fn worst_node(netlist: &str) -> f64 {
    let mut session = load(netlist, true);
    let (_, currents) = run(&mut session);
    let circuit = &session.deck().circuit;
    let detached = circuit.detached.as_ref().unwrap();
    let mut worst: f64 = 0.0;
    for node in 1..circuit.topology.unknowns.len() {
        let here: Vec<usize> = (0..detached.terminals.len())
            .filter(|&at| {
                let parts = &detached.terminals[at].parts;
                parts.iter().any(|part| detached.origins[part.index()].index() == node)
            })
            .collect();
        let sum = |all: &Vec<f64>| here.iter().map(|&at| all[at]).sum::<f64>().abs();
        let largest = |all: &Vec<f64>| here.iter().map(|&at| all[at].abs()).fold(0.0, f64::max);
        let error = currents.iter().map(|(_, all)| sum(all)).fold(0.0, f64::max);
        let size = currents.iter().map(|(_, all)| largest(all)).fold(1e-9, f64::max);
        println!("{}: {error:.1e} of {size:.1e}", circuit.topology.unknowns[node].name);
        worst = worst.max(error / size);
    }
    worst
}

const PASSIVE: &str = "passive parts
v1 in 0 pulse(0 5 0 1u 1u 40u 100u)
v_r1_0 in a 0
r1 a b 100
v_c1_0 b c 0
c1 c 0 100n
v_l1_0 b d 0
l1 d e 1m
v_l1_1 f e 0
v_l2_0 g h 0
l2 h 0 4m
k1 l1 l2 0.98
r2 f 0 50
r3 g 0 1k
v_i1_0 f j 0
i1 j 0 sin(0 10m 20k)
v_s1_0 in s 0
s1 s t b 0 gate
v_s1_1 u t 0
r4 u 0 1k
.model gate sw(vt=2 vh=0.5 ron=1 roff=1meg)
";

const TRANSISTORS: &str = "transistors
vcc vcc 0 12
vin in 0 sin(0 0.02 100k)
c1 in base 1u
r1 vcc base 82k
r2 base 0 15k
v_q1_0 col q1c 0
v_q1_1 base q1b 0
v_q1_2 emi q1e 0
q1 q1c q1b q1e fast
rc vcc col 4.7k
re emi 0 1k
v_q2_0 out q2c 0
v_q2_1 col q2b 0
v_q2_2 e2 q2e 0
q2 q2c q2b q2e slow
re2 vcc e2 1k
r5 out 0 4.7k
v_d1_0 out d1a 0
d1 d1a d1k plain
v_d1_1 clamp d1k 0
r6 clamp 0 10k
v_d2_1 clamp d2a 0
d2 0 d2a reference
.model fast npn(is=10f bf=200 vaf=80 cje=8p cjc=4p tf=400p rb=50)
.model slow pnp(is=10f bf=150 vaf=60 cje=8p cjc=4p tf=1n)
.model plain d(is=2.5n n=1.75 rs=0.5 cjo=4p tt=10n)
.model reference d(is=1f bv=5.1 ibv=5m rs=0.5 cjo=4p)
";

const FIELD_EFFECT: &str = "field effect transistors
vdd vdd 0 5
vin in 0 pulse(0 5 10n 2n 2n 100n 200n)
v_m1_0 out m1d 0
v_m1_1 in m1g 0
v_m1_2 0 m1s 0
v_m1_3 0 m1b 0
m1 m1d m1g m1s m1b nm w=100u l=1u
v_m2_0 out m2d 0
v_m2_1 in m2g 0
v_m2_2 vdd m2s 0
m2 m2d m2g m2s vdd pm w=200u l=1u
cl out 0 1p
v_j1_0 out j1d 0
v_j1_1 bias j1g 0
v_j1_2 0 j1s 0
j1 j1d j1g j1s nj
rb bias 0 1meg
cb in bias 1p
v_j2_0 0 j2d 0
v_j2_1 out j2g 0
v_j2_2 vdd j2s 0
j2 j2d j2g j2s pj
.model nm nmos(level=1 vto=1 kp=100u lambda=0.02 cgso=300p cgdo=300p tox=20n)
.model pm pmos(level=1 vto=-1 kp=40u lambda=0.02 cgso=300p cgdo=300p tox=20n)
.model nj njf(vto=-2 beta=1m lambda=0.01 cgs=4p cgd=2p)
.model pj pjf(vto=-2 beta=1m lambda=0.01 cgs=4p cgd=2p)
";

/// A follower and an inverter. Output and input of the first share a node.
const AMPLIFIERS: &str = "amplifiers in subcircuits
v1 in 0 sin(0 1 1k)
v_x1_0 in p 0
v_x1_1 out m 0
v_x1_2 out o 0
x1 p m o opamp
x2 0 minus inverted opamp
r1 out minus 1k
r2 minus inverted 10k
v_x3_0 inverted n1 0
v_x3_1 0 n2 0
x3 n1 n2 load
.subckt load a b
x1 b a half
r1 a b 3k
.ends
.subckt half a b
r1 a mid 1k
r2 mid b 1k
c1 a b 10n
.ends
.subckt opamp plus minus out
rin plus minus 10meg
b1 0 x i={5m*tanh(v(plus,minus)/5m)}
c1 x 0 1n
r1 x 0 30meg
e1 y 0 x 0 1
rout y out 75
.ends
";

#[test]
fn currents_agree_with_sources_in_series() {
    for (deck, count, analyses) in [
        (PASSIVE, 8, [".op", ".tran 1u 300u", ".tran 1u 300u uic"]),
        (TRANSISTORS, 9, [".op", ".tran 100n 30u", ".tran 100n 30u uic"]),
        (FIELD_EFFECT, 13, [".op", ".tran 1n 400n", ".tran 1n 400n 100n"]),
    ] {
        for analysis in analyses {
            for method in ["trap", "gear"] {
                println!("{} {method}", &analysis);
                let netlist = format!("{deck}{analysis}\n.options method={method}\n.end\n");
                assert_eq!(check_against_sources(&netlist, 1e-4), count, "{analysis}");
            }
        }
    }
}

#[test]
fn a_subcircuit_has_the_currents_of_what_is_inside() {
    for analysis in [".op", ".tran 10u 3m"] {
        let netlist = format!("{AMPLIFIERS}{analysis}\n.end\n");
        assert_eq!(check_against_sources(&netlist, 1e-4), 5);
    }
}

#[test]
fn the_currents_into_a_node_cancel() {
    for (deck, analysis) in [
        (PASSIVE, ".tran 1u 3m"),
        (TRANSISTORS, ".tran 100n 300u"),
        (FIELD_EFFECT, ".tran 1n 4u"),
        (AMPLIFIERS, ".tran 10u 30m"),
    ] {
        let worst = worst_node(&format!("{deck}{analysis}\n.end\n"));
        println!("{}: {worst:.1e}", deck.lines().next().unwrap());
        assert!(worst < 1e-4, "{worst:e}");
    }
}

#[test]
fn terminals_that_share_a_node_are_told_apart() {
    let deck = "diode-connected
v1 a 0 pulse(0 3 0 10n 10n 100n 200n)
r1 a d 1k
m1 d d 0 0 nm w=100u l=1u
.model nm nmos(level=1 vto=1 kp=100u cgso=300p cgdo=300p)
.tran 1n 200n
.end
";
    let mut session = load(deck, true);
    let (_, currents) = run(&mut session);
    let terminals = &session.deck().circuit.detached.as_ref().unwrap().terminals;
    let of = |index| {
        let is_it = |t: &ohmic_device::Terminal| t.element == "m1" && t.index == index;
        terminals.iter().position(is_it).unwrap()
    };
    let settled = &currents.iter().find(|(time, _)| *time > 90e-9).unwrap().1;
    assert!(settled[of(0)] > 1e-4, "the drain conducts: {:e}", settled[of(0)]);
    assert!(settled[of(1)].abs() < 1e-7, "the gate does not: {:e}", settled[of(1)]);
}

#[test]
fn asking_for_currents_changes_no_result() {
    for (deck, analysis) in [(PASSIVE, ".tran 1u 300u"), (FIELD_EFFECT, ".tran 1n 400n")] {
        let netlist = format!("{deck}{analysis}\n.end\n");
        let (plain, none) = run(&mut load(&netlist, false));
        let (asked, some) = run(&mut load(&netlist, true));
        assert!(none.is_empty() && !some.is_empty());
        assert_eq!(plain.columns, asked.columns);
    }
}

#[test]
fn a_changed_device_changes_its_current() {
    let deck = "divider\nv1 a 0 10\nr1 a b 1k\nr2 b 0 1k\n.op\n.end\n";
    let mut session = load(deck, true);
    let setting = DeviceSetting { instance: "r2".into(), parameter: "r".into(), value: 4000.0 };
    session.alter(&setting).unwrap();
    let (_, currents) = run(&mut session);
    let terminals = &session.deck().circuit.detached.as_ref().unwrap().terminals;
    let at = terminals.iter().position(|t| t.element == "r2" && t.index == 0).unwrap();
    assert!((currents[0].1[at] - 2e-3).abs() < 1e-9);
}
