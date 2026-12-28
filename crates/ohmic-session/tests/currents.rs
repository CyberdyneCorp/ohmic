//! The current into every terminal: that it is the one a source of 0 V in
//! series measures, that the currents into a node cancel, and that asking for
//! them changes no result.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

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
    // A digital signal that changes has two rows at the same time.
    let time = &table.columns[0];
    let is_twice =
        |row: usize| table.info.analysis == "tran" && time.get(row + 1) == Some(&time[row]);
    let rows: Vec<usize> = (0..table.rows()).filter(|&row| !is_twice(row)).collect();
    assert_eq!(rows.len(), currents.len());
    let mut checked = 0;
    for (at, terminal) in terminals.iter().enumerate() {
        let source = format!("i(v_{}_{})", terminal.element, terminal.index);
        let Some(column) = table.info.variables.iter().position(|v| v.name == source) else {
            continue;
        };
        let measured = rows.iter().map(|&row| table.columns[column][row]);
        let (error, size) = compare(currents.iter().map(|(_, all)| all[at]).zip(measured));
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
    let unknowns = circuit.topology.unknowns.iter().enumerate();
    for (node, _) in unknowns.skip(1) {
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

/// Transfer functions have states of their own, and charge expressions no value.
const FUNCTIONS: &str = "transfer functions and charges
v1 in 0 pulse(0 1 1u 100n 100n 5u 10u)
v_e1_0 out e1p 0
v_e1_1 0 e1n 0
e1 e1p e1n laplace {v(in)} = {1/(1 + s/1meg + (s/2meg)^2)}
r1 out 0 1k
v_g1_0 g g1p 0
v_g1_1 0 g1n 0
g1 g1p g1n laplace {v(in)} = {1m*(1 + s/5meg)/(1 + s/1meg)}
r2 g 0 1k
v_c1_0 out c1p 0
c1 c1p g q={1n*v(out,g)+0.2n*v(out,g)^2}
v_c2_0 out c2p 0
c2 c2p 0 {100p*(1+v(in))}
v_r3_0 out r3p 0
r3 r3p g {1k*(1+v(in)^2)}
v_b1_0 g b1p 0
b1 b1p 0 i={1m*v(out)^2}
";

/// Integrals and derivatives, whose own devices are no elements of the netlist.
const MEMORIES: &str = "expressions that remember
v1 in 0 pulse(0 1 100n 50n 50n 1u 2u)
v_r1_0 in r1p 0
r1 r1p b 100
v_l1_0 b l1p 0
l1 l1p c {1u*(1+0.2*i(l1)^2)}
v_l2_0 c l2p 0
l2 l2p out flux={2u*i(l2)-0.1u*i(l2)^3}
v_c1_0 out c1p 0
c1 c1p 0 {1n*(1+0.1*v(out))}
v_b1_0 out b1p 0
b1 b1p 0 i={0.2n*ddt(v(out)) + 1k*idt(v(out)*1u)}
r3 out 0 1k
v_r2_0 f r2p 0
r2 r2p 0 1k
e1 f 0 value={1u*ddt(v(out))}
";

const FURTHER: &str = "further transistor models
vcc vcc 0 5
vin in 0 pulse(0 1 10n 5n 5n 100n 200n)
v_q1_0 a q1c 0
v_q1_1 in q1b 0
v_q1_2 0 q1e 0
v_q1_3 0 q1s 0
v_q1_4 hot q1t 0
q1 q1c q1b q1e q1s q1t vbic
rh hot 0 1meg
r1 vcc a 1k
v_q2_0 b q2c 0
v_q2_1 in q2b 0
v_q2_2 0 q2e 0
q2 q2c q2b q2e epi
r2 vcc b 1k
v_j1_0 c j1d 0
v_j1_1 low j1g 0
v_j1_2 0 j1s 0
j1 j1d j1g j1s park
e1 low 0 in 0 -1
r3 vcc c 200
v_m1_0 d m1d 0
v_m1_1 in m1g 0
v_m1_2 0 m1s 0
v_m1_3 0 m1b 0
m1 m1d m1g m1s m1b power6 w=20u l=1u
r4 vcc d 10k
.model vbic npn(level=4 is=1e-16 ibei=1e-18 ibci=1e-17 rbi=50 rci=60 rcx=8 re=2 cje=60f cjc=45f cjcp=90f tf=9p rth=900 cth=1p selft=1)
.model epi npn(is=1e-15 bf=80 rco=50 vo=2 gamma=1e-9 qco=2p cjc=1p cje=1p tf=0.1n)
.model park njf(level=2 vto=-1.7 beta=2m lambda=0.03 cgs=2p cgd=0.7p taug=1u taud=3u lfgam=0.05 hfgam=0.08)
.model power6 nmos(level=6 vto=0.5 kv=1.1 nv=0.7 kc=40u nc=1.3 cgso=0.2n cgdo=0.3n)
";

const VENDOR: &str = "transistors of vendor libraries
vdd vdd 0 5
vin in 0 pulse(0 5 10n 5n 5n 100n 200n)
v_m1_0 a m1d 0
v_m1_1 in m1g 0
v_m1_2 0 m1s 0
v_m1_3 0 m1b 0
m1 m1d m1g m1s m1b n2 w=20u l=2u ad=60p as=60p pd=40u ps=40u
r1 vdd a 10k
v_m2_0 b m2d 0
v_m2_1 in m2g 0
v_m2_2 0 m2s 0
m2 m2d m2g m2s 0 n3 w=20u l=1u
r2 vdd b 10k
v_m3_0 c m3d 0
v_m3_1 in m3g 0
v_m3_2 0 m3s 0
m3 m3d m3g m3s power
r3 vdd c 10
v_z1_0 d z1d 0
v_z1_1 bias z1g 0
v_z1_2 0 z1s 0
z1 z1d z1g z1s fet 2
r4 vdd d 1k
r5 bias 0 100k
c1 in bias 0.1p
.model n2 nmos(level=2 vto=0.8 tox=40n nsub=1e16 uo=600 cj=0.3m cgso=0.2n cgdo=0.2n)
.model n3 nmos(level=3 vto=0.8 tox=20n nsub=3e16 uo=550 theta=0.06 vmax=1.6e5 cgso=0.2n cgdo=0.2n)
.model power vdmos(vto=3 kp=5 rd=20m rs=10m rg=2 cgs=500p cgdmax=400p cgdmin=30p cjo=200p is=1p)
.model fet nmf(vto=-1.5 beta=20m b=0.4 alpha=2.5 lambda=0.06 rd=1 rs=1 cgs=0.6p cgd=0.05p pb=0.8)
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
        (FUNCTIONS, 8, [".op", ".tran 50n 20u", ".tran 50n 20u uic"]),
        (MEMORIES, 6, [".op", ".tran 5n 4u", ".tran 5n 4u uic"]),
        (FURTHER, 15, [".op", ".tran 1n 400n", ".tran 1n 400n uic"]),
        (VENDOR, 13, [".op", ".tran 1n 400n", ".tran 1n 400n uic"]),
    ] {
        for analysis in analyses {
            for method in ["trap", "gear"] {
                let netlist = format!("{deck}{analysis}\n.options method={method}\n.end\n");
                assert_eq!(check_against_sources(&netlist, 1e-4), count, "{analysis}");
            }
        }
    }
}

#[test]
fn only_elements_of_the_netlist_have_terminals() {
    let session = load(&format!("{MEMORIES}.op\n.end\n"), true);
    let terminals = &session.deck().circuit.detached.as_ref().unwrap().terminals;
    let helper = terminals.iter().find(|terminal| terminal.element.contains('#'));
    assert!(helper.is_none(), "{helper:?}");
}

/// Nothing uses the supply at the first port of the parts, so it is no node.
#[test]
fn digital_parts_leave_the_terminals_of_others_alone() {
    let deck = "gates and an analog load
.options dialect=pspice
u1 stim(1,1) $g_dpwr $g_dgnd a io 0s 0 100ns 1
r1 a out 1k
v_x1_1 out x1b 0
x1 $g_dpwr x1b 0 outer
.subckt outer p a b
x2 p a b inner
.ends
.subckt inner p a b
r1 a b 1k
c1 a b 10p
.ends
.model io uio(drvh=50 drvl=50 outld=1p)
.tran 1n 300n
.end
";
    assert_eq!(check_against_sources(deck, 1e-4), 1);
    let session = load(deck, true);
    let terminals = &session.deck().circuit.detached.as_ref().unwrap().terminals;
    let names: Vec<_> = terminals.iter().map(|t| (t.element.as_str(), t.index)).collect();
    let expected =
        [("r1", 0), ("r1", 1), ("v_x1_1", 0), ("v_x1_1", 1), ("x1", 0), ("x1", 1), ("x1", 2)];
    assert_eq!(names, expected);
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
        (FUNCTIONS, ".tran 50n 100u"),
        (MEMORIES, ".tran 5n 20u"),
        (FURTHER, ".tran 1n 1u"),
        (VENDOR, ".tran 1n 1u"),
    ] {
        let worst = worst_node(&format!("{deck}{analysis}\n.end\n"));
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

/// Its inner unknowns come after those of all other devices, lines and `A` elements included.
#[test]
fn a_numerical_diode_has_terminal_currents() {
    let circuit = "test
R1 in a 1k
V_d1_0 a b 0
D1 b c step area=100
V_d1_1 0 c 0
T1 a 0 d 0 z0=1k td=1n
R2 d 0 100k
A1 a e double
R3 e 0 1k
.model double gain(gain=2)
.model step numd level=1
+ options defa=1p
+ x.mesh loc=0 n=1
+ x.mesh loc=2 n=101
+ domain num=1 material=1
+ material num=1 silicon tn=1u tp=1u
+ doping unif n.type conc=1e16
+ doping gauss p.type conc=1e19 x.l=0 x.h=0 char.l=0.2
+ models srh auger bgn concmob fieldmob aval
";
    for (analysis, tolerance) in [
        ("V1 in 0 5\n.op", 1e-6),
        ("V1 in 0 -60\n.op", 1e-6),
        ("V1 in 0 pulse(0 5 1n 0.1n 0.1n 5n 1)\n.tran 0.05n 10n", 1e-6),
        ("V1 in 0 pulse(0 5 1n 0.1n 0.1n 5n 1)\n.tran 0.05n 10n uic", 1e-3),
    ] {
        let netlist = format!("{circuit}{analysis}\n.end\n");
        assert_eq!(check_against_sources(&netlist, tolerance), 2, "{analysis}");
    }
}
