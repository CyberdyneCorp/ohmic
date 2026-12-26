//! Circuits with the digital devices of `PSpice`, checked against results worked
//! out by hand.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{BatchSettings, Session};

const NS: f64 = 1e-9;

fn load(text: &str) -> (Session, Vec<String>) {
    let text = format!("digital\n.options dialect=pspice\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let messages = loaded.diagnostics.iter().map(|found| found.message.clone()).collect();
    (session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics)), messages)
}

fn simulate(session: &Session) -> Table {
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.tables.remove(0)
}

fn run(text: &str) -> Table {
    let (session, messages) = load(text);
    assert!(messages.is_empty(), "{messages:?}");
    simulate(&session)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`: {:?}", table.info.variables))]
}

/// The level of a digital node at the start, and its changes as `time:level` with
/// times in units of 0.1 ns. An unknown level is `X`.
fn history(table: &Table, name: &str) -> String {
    let show = |level: f64| if level == 0.5 { "X".to_owned() } else { level.to_string() };
    let (time, level) = (column(table, "time"), column(table, name));
    let mut history = show(level[0]);
    for (time, pair) in time.iter().zip(level.windows(2)) {
        if pair[0] != pair[1] {
            history += &format!(" {}:{}", (time / NS * 10.0).round(), show(pair[1]));
        }
    }
    history
}

/// Digital nodes that follow voltage sources without a noticeable delay. `name`
/// becomes one at the first time, zero at the second, and so on.
fn signals(signals: &[(&str, &[f64])]) -> String {
    let mut deck = ".model probe adc_bridge(in_low=0.5 in_high=0.5 rise_delay=1p fall_delay=1p)\n\
                    .model t ugate(tplhty=2n tphlty=3n)\n\
                    .model z utgate(tplhty=2n tphlty=3n tphzty=4n tplzty=5n tpzhty=6n tpzlty=7n)\n\
                    .model f ueff(tpclkqlhty=2n tpclkqhlty=3n tppcqlhty=4n tppcqhlty=5n)\n\
                    .model g ugff(tpgqlhty=2n tpgqhlty=3n tppcqlhty=4n tppcqhlty=5n tpdqlhty=6n \
                    tpdqhlty=7n)\n\
                    .model io uio()\n"
        .to_owned();
    for (name, times) in signals {
        let mut level = 0;
        let mut points = "0 0".to_owned();
        for time in *times {
            points += &format!(" {time}n {level}");
            level = 1 - level;
            points += &format!(" {}n {level}", time + 0.002);
        }
        deck += &format!("V{name} {name}_v 0 pwl({points})\nA{name} [{name}_v] [{name}] probe\n");
    }
    deck
}

#[test]
fn gates_wait_for_their_own_delays() {
    let deck = signals(&[("a", &[10.0, 40.0]), ("b", &[20.0, 60.0])]);
    let table = run(&format!(
        "{deck}\
         U1 AND(2) $G_DPWR $G_DGND a b and t io\n\
         U2 NAND(2) $G_DPWR $G_DGND a b nand t io\n\
         U3 OR(2) $G_DPWR $G_DGND a b or t io\n\
         U4 NOR(2) $G_DPWR $G_DGND a b nor t io\n\
         U5 XOR $G_DPWR $G_DGND a b xor t io\n\
         U6 NXOR $G_DPWR $G_DGND a b nxor t io\n\
         U7 BUF $G_DPWR $G_DGND a buf t io\n\
         U8 INV $G_DPWR $G_DGND a inv t io\n\
         .tran 1n 80n"
    ));
    for (name, expected) in [
        ("and", "0 220:1 430:0"),
        ("nand", "1 230:0 420:1"),
        ("or", "0 120:1 630:0"),
        ("nor", "1 130:0 620:1"),
        ("xor", "0 120:1 230:0 420:1 630:0"),
        ("nxor", "1 130:0 220:1 430:0 620:1"),
        ("buf", "0 120:1 430:0"),
        ("inv", "1 130:0 420:1"),
    ] {
        assert_eq!(history(&table, &format!("v({name})")), expected, "{name}");
    }
}

/// The inputs of the first gate come first, then those of the second one, then
/// the outputs.
#[test]
fn arrays_and_compound_gates_take_their_inputs_in_order() {
    let deck = signals(&[("a", &[10.0]), ("b", &[20.0]), ("c", &[30.0]), ("d", &[40.0])]);
    let table = run(&format!(
        "{deck}\
         U1 ANDA(2,2) $G_DPWR $G_DGND a b c d ab cd t io\n\
         U2 INVA(2) $G_DPWR $G_DGND a d na nd t io\n\
         U3 XORA(2) $G_DPWR $G_DGND a c b d ac bd t io\n\
         U4 AO(2,2) $G_DPWR $G_DGND a b c d ao t io\n\
         U5 OA(2,2) $G_DPWR $G_DGND a b c d oa t io\n\
         U6 AOI(2,2) $G_DPWR $G_DGND a d b c aoi t io\n\
         U7 OAI(2,2) $G_DPWR $G_DGND a b d d oai t io\n\
         .tran 1n 60n"
    ));
    for (name, expected) in [
        ("ab", "0 220:1"),
        ("cd", "0 420:1"),
        ("na", "1 130:0"),
        ("nd", "1 430:0"),
        ("ac", "0 120:1 330:0"),
        ("bd", "0 220:1 430:0"),
        ("ao", "0 220:1"),
        ("oa", "0 320:1"),
        ("aoi", "1 330:0"),
        ("oai", "1 430:0"),
    ] {
        assert_eq!(history(&table, &format!("v({name})")), expected, "{name}");
    }
}

/// The first buffer drives until 30 ns and the second one from then on. The
/// pull-up takes over in between.
#[test]
fn a_bus_can_be_shared() {
    let deck = signals(&[("a", &[10.0]), ("on", &[1.0, 30.0]), ("two", &[45.0])]);
    let table = run(&format!(
        "{deck}\
         .model weak uio(drvh=5k)\n\
         U1 BUF3 $G_DPWR $G_DGND a on bus z io\n\
         U2 INV3A(2) $G_DPWR $G_DGND a $D_HI two bus other z io\n\
         U3 PULLUP(1) $G_DPWR $G_DGND held weak\n\
         U4 BUF3 $G_DPWR $G_DGND $D_LO on held z io\n\
         U5 PULLDN(1) $G_DPWR $G_DGND low io\n\
         .tran 1n 60n"
    ));
    assert_eq!(history(&table, "v(bus)"), "X 80:0 120:1 340:X 520:0");
    assert_eq!(history(&table, "v(held)"), "1 80:0 350:1");
    assert_eq!(history(&table, "v(low)"), "0");
}

/// While the clock is unknown, an edge may take new data over at any time, but
/// no sooner than the delay of the clock allows.
#[test]
fn data_at_an_unknown_clock_take_the_delay_of_the_clock() {
    let table = run(&format!(
        ".options dialect=pspice diginitstate=0\n\
         .model t ueff(tpclkqlhty=5n tpclkqhlty=7n)\n.model io uio()\n\
         U1 STIM(1,1) {SUPPLY} d io 0 0 20n 1\n\
         U2 DFF(1) $G_DPWR $G_DGND $D_HI $D_HI $D_X d q qb t io\n\
         .tran 1n 50n"
    ));
    assert_eq!(history(&table, "v(q)"), "0 250:X");
    assert_eq!(history(&table, "v(qb)"), "1 270:X");
}

/// An output that is as good as off when it is one still comes to rest, and has
/// the delays of a gate. The first pulse is over before its start arrives.
#[test]
fn an_open_collector_marks_a_short_pulse() {
    let table = run(&format!(
        ".options dialect=pspice\n.model io uio()\n\
         .model oc uio(drvh=1meg drvl=50 tpwrt=1n)\n\
         .model slow ugate(tplhty=3n tphlty=9n)\n\
         U1 STIM(1,1) {SUPPLY} a io 0 0 10n 1 13n 0 15n 1 30n 0\n\
         U2 INV {SUPPLY} a y slow oc\n\
         .tran 1n 60n"
    ));
    assert_eq!(history(&table, "v(y)"), "X 240:0 330:X");
}

/// Outputs with an open collector are off when they are one, and need a resistor
/// that pulls the node up. All of their delays are those of a gate.
#[test]
fn open_collectors_share_a_node() {
    let deck = signals(&[("a", &[10.0, 40.0]), ("b", &[20.0, 30.0, 60.0])]);
    let table = run(&format!(
        "{deck}\
         .model oc uio(drvh=1meg drvl=50)\n.model weak uio(drvh=1k)\n\
         U1 INV $G_DPWR $G_DGND a alone t oc\n\
         U2 INV $G_DPWR $G_DGND a wired t oc\n\
         U3 INV $G_DPWR $G_DGND b wired t oc\n\
         U4 PULLUP(1) $G_DPWR $G_DGND wired weak\n\
         .tran 1n 80n"
    ));
    assert_eq!(history(&table, "v(alone)"), "X 130:0 420:X");
    assert_eq!(history(&table, "v(wired)"), "1 130:0 420:1 630:0");
}

#[test]
fn flip_flops_and_latches_store() {
    let clock: &[f64] = &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0];
    let deck = signals(&[("clk", clock), ("d", &[5.0, 25.0, 55.0]), ("on", &[2.0])]);
    let table = run(&format!(
        "{deck}\
         U1 DFF(1) $G_DPWR $G_DGND $D_HI $D_HI clk d q qb f io\n\
         U2 JKFF(1) $G_DPWR $G_DGND $D_HI on clk $D_HI $D_HI half $D_NC f io\n\
         U3 DLTCH(1) $G_DPWR $G_DGND $D_HI $D_HI clk d l $D_NC g io\n\
         U4 SRFF(1) $G_DPWR $G_DGND $D_HI on clk d $D_LO s sb g io\n\
         U5 DFFDE(1) $G_DPWR $G_DGND $D_HI on clk $D_LO $D_HI d de $D_NC f io\n\
         .tran 1n 80n"
    ));
    assert_eq!(history(&table, "v(q)"), "X 120:1 330:0");
    assert_eq!(history(&table, "v(qb)"), "X 130:0 320:1");
    assert_eq!(history(&table, "v(half)"), "0 220:1 430:0 620:1");
    assert_eq!(history(&table, "v(l)"), "X 120:1 330:0 610:1");
    assert_eq!(history(&table, "v(s)"), "0 120:1");
    assert_eq!(history(&table, "v(sb)"), "1 130:0");
    assert_eq!(history(&table, "v(de)"), "0 220:1 430:0 620:1");
}

/// A pulse of 1 ns is swallowed by a gate but not by a delay line, and the I/O
/// model can ask for an unknown level instead.
#[test]
fn short_pulses() {
    let deck = signals(&[("a", &[10.0, 11.0])]);
    let table = run(&format!(
        "{deck}\
         .model line udly(dlyty=5n)\n\
         .model marked uio(tpwrt=0.5n)\n\
         U1 BUF $G_DPWR $G_DGND a y t io\n\
         U2 BUF $G_DPWR $G_DGND a m t marked\n\
         U3 DLYLINE $G_DPWR $G_DGND a late line io\n\
         .tran 1n 30n"
    ));
    assert_eq!(history(&table, "v(y)"), "0");
    assert_eq!(history(&table, "v(m)"), "0 120:X 140:0");
    assert_eq!(history(&table, "v(late)"), "0 150:1 160:0");
}

/// 100 ohms and the 10 pF of the two inputs and the output add 0.7 ns.
#[test]
fn the_load_makes_an_output_slower() {
    let deck = signals(&[("a", &[10.0, 40.0])]);
    let table = run(&format!(
        "{deck}\
         .model heavy uio(drvh=100 drvl=200 inld=2p outld=6p)\n\
         U1 BUF $G_DPWR $G_DGND a y t heavy\n\
         U2 BUFA(2) $G_DPWR $G_DGND y y p q t heavy\n\
         .tran 1n 60n"
    ));
    // 1.386 ns with 200 ohms.
    assert_eq!(history(&table, "v(y)"), "0 127:1 444:0");
}

/// A ripple counter starts only if its flip-flops start at a known level.
#[test]
fn a_counter_counts() {
    let clock: Vec<f64> = (1..=16).map(|edge| f64::from(edge) * 10.0).collect();
    let deck = signals(&[("clk", &clock)]);
    let counter = "\
.subckt count2 clk qa qb optional: DPWR=$G_DPWR DGND=$G_DGND params: MNTYMXDLY=0
U1 JKFF(1) DPWR DGND $D_HI $D_HI clk $D_HI $D_HI qa $D_NC f io MNTYMXDLY={MNTYMXDLY}
U2 JKFF(1) DPWR DGND $D_HI $D_HI qa $D_HI $D_HI qb $D_NC f io MNTYMXDLY={MNTYMXDLY}
.ends
X1 clk a b count2 params: MNTYMXDLY=3
.tran 1n 170n
";
    let table = run(&format!("{deck}{counter}"));
    assert_eq!(history(&table, "v(b)"), "X");
    let table = run(&format!(".options diginitstate=0\n{deck}{counter}"));
    // The maximum delays are 1.6 times the typical ones.
    assert_eq!(history(&table, "v(a)"), "0 232:1 448:0 632:1 848:0 1032:1 1248:0 1432:1 1648:0");
    assert_eq!(history(&table, "v(b)"), "0 480:1 896:0 1280:1 1696:0");
}

#[test]
fn an_input_without_a_driver_is_unknown() {
    let deck = signals(&[("a", &[10.0])]);
    let (session, messages) =
        load(&format!("{deck}U1 OR(2) $G_DPWR $G_DGND a b y t io\n.tran 1n 30n"));
    assert_eq!(messages, ["nothing drives the digital node `b`, so its level is unknown"]);
    assert_eq!(history(&simulate(&session), "v(y)"), "X 120:1");
}

/// The value of a column at a time, between the points around it.
fn at(table: &Table, name: &str, time: f64) -> f64 {
    let (times, values) = (column(table, "time"), column(table, name));
    let next = times.partition_point(|at| *at < time).clamp(1, times.len() - 1);
    let share = (time - times[next - 1]) / (times[next] - times[next - 1]);
    values[next - 1] + share * (values[next] - values[next - 1])
}

fn assert_close(found: f64, expected: f64, tolerance: f64, what: &str) {
    assert!((found - expected).abs() <= tolerance, "{what}: {found} instead of {expected}");
}

/// The first time after `start` at which a column passes `level`.
fn passes(table: &Table, name: &str, level: f64, start: f64) -> f64 {
    let (times, values) = (column(table, "time"), column(table, name));
    let is_pass = |i: &usize| times[*i] > start && (values[i - 1] < level) != (values[*i] < level);
    let i = (1..times.len()).find(is_pass).unwrap_or_else(|| panic!("`{name}` stays"));
    let share = (level - values[i - 1]) / (values[i] - values[i - 1]);
    times[i - 1] + share * (times[i] - times[i - 1])
}

const MODELS: &str = ".model t ugate(tplhty=2n tphlty=3n)\n\
                      .model z utgate(tplhty=2n tphlty=3n tphzty=4n tplzty=5n tpzhty=6n tpzlty=7n)\n\
                      .model io uio()\n";

/// Without subcircuits in the netlist the interfaces are our own: the input
/// switches at half the supply, and the output is half way after the delay.
#[test]
fn analog_nodes_get_interfaces() {
    let table = run(&format!(
        "{MODELS}\
         V1 in 0 pwl(0 0 10n 0 11n 5 40n 5 41n 0)\n\
         U1 INV $G_DPWR $G_DGND in out t io\n\
         R1 out 0 1meg\n\
         U2 BUF $G_DPWR $G_DGND out end t io\n\
         .tran 0.1n 60n"
    ));
    assert_eq!(history(&table, "v(in$atod)"), "0 105:1 405:0");
    // The interface itself takes 0.05 ns of the delays of 3 and 2 ns.
    assert_eq!(history(&table, "v(out$dtoa)"), "1 135:0 425:1");
    assert_close(passes(&table, "v(out)", 2.5, 0.0), 13.5 * NS, 0.02 * NS, "falling");
    assert_close(passes(&table, "v(out)", 2.5, 20.0 * NS), 42.5 * NS, 0.02 * NS, "rising");
    assert_close(at(&table, "v(out)", 5.0 * NS), 5.0, 1e-3, "high");
    assert_close(at(&table, "v(out)", 30.0 * NS), 0.0, 1e-3, "low");
    // The second gate reads the analog voltage.
    assert_eq!(history(&table, "v(end)"), "1 165:0 445:1");
}

/// Outputs have the resistances and capacitances of the I/O model, whether they
/// drive, switch off or do not know their level.
#[test]
fn an_interface_has_the_resistance_of_the_model() {
    let deck = "\
.model t ugate()
.model z utgate(tphzty=4n)
.model weak uio(drvh=150 drvl=100 drvz=50k outld=10p inld=2p)
V5 vdd 0 4
V1 on 0 pwl(0 4 20n 4 20.1n 0)
U1 BUF3 vdd 0 $D_HI on high z weak
R1 high 0 50
U2 BUF vdd 0 $D_LO low t weak
R2 vdd low 300
U3 BUF vdd 0 $D_X mid t weak
R3 mid 0 125
.tran 0.1n 60n
";
    let table = run(deck);
    assert_close(at(&table, "v(high)", 10.0 * NS), 1.0, 1e-3, "150 and 50 ohms");
    assert_close(at(&table, "v(high)", 50.0 * NS), 0.002, 1e-4, "2 V behind 50 kohms");
    assert_close(at(&table, "v(low)", 10.0 * NS), 1.0, 1e-3, "300 and 100 ohms");
    assert_close(at(&table, "v(mid)", 10.0 * NS), 2.0 * 125.0 / 225.0, 1e-3, "2 V, 100 ohms");
    // 10 pF and 125 ohms, after the switching.
    let deck = "\
.model t ugate(tplhty=2n)
.model weak uio(drvh=125 outld=80p)
V1 in 0 pwl(0 0 9.99n 0 10.01n 5)
U1 BUF $G_DPWR $G_DGND in out t weak
R1 out 0 1meg
.tran 0.1n 60n
";
    let table = run(deck);
    let time = passes(&table, "v(out)", 5.0 * (1.0 - (-1f64).exp()), 0.0);
    assert_close(time, 22.0 * NS, 0.15 * NS, "one time constant after 12 ns");
}

/// Subcircuits of our own with the names that the I/O model gives.
const FAMILY: &str = "\
.model t ugate(tplhty=5n tphlty=4n)
.model io uio(atod1=\"in_exact\" atod2=\"in_plain\" dtoa1=\"out_part\" dtoa2=\"out_part\" digpower=\"part_power\"
+ drvh=100 drvl=80 inld=3p outld=4p tswlh1=1n tswhl1=2n)
.model sees doutput(s0name=\"0\" s0vlo=-1 s0vhi=1 s1name=\"R\" s1vlo=0.9 s1vhi=2
+ s2name=\"1\" s2vlo=2 s2vhi=9 s3name=\"F\" s3vlo=1 s3vhi=2.1 rload=10k cload=1p)
.model plain doutput(s0name=0 s0vlo=-1 s0vhi=1.7 s1name=1 s1vlo=0.9 s1vhi=9)
.model drives dinput(s0name=0 s0tsw=2n s0rlo=10 s0rhi=1meg s1name=1 s1tsw=2n s1rlo=1meg s1rhi=10
+ s2name=X s2tsw=2n s2rlo=20 s2rhi=20 s3name=R s3tsw=2n s3rlo=20 s3rhi=20 s4name=F s4tsw=2n s4rlo=20 s4rhi=20
+ s5name=Z s5tsw=2n s5rlo=1meg s5rhi=1meg clo=1f)
.subckt in_exact a d pwr gnd params: capacitance=0
O1 a gnd sees dgtlnet=d io
C1 a gnd {capacitance}
.ends
.subckt in_plain a d pwr gnd params: capacitance=0
O1 a gnd plain dgtlnet=d io
.ends
.subckt out_part d a pwr gnd params: drvl=0 drvh=0 capacitance=0
N1 a gnd high drives dgtlnet=d io
V1 pwr high 0.5
C1 a gnd {capacitance}
.ends
.subckt part_power gnd
V1 $G_DPWR gnd 6
V2 $G_DGND gnd 0
.ends
";

#[test]
fn named_subcircuits_are_the_interfaces() {
    let table = run(&format!(
        "{FAMILY}\
         V1 in 0 pwl(0 0 10n 0 14n 4 50n 4 54n 0)\n\
         U1 INV $G_DPWR $G_DGND in out t io\n\
         R1 out 0 1meg\n\
         U2 BUF $G_DPWR $G_DGND in b t io io_level=2\n\
         .tran 0.1n 80n"
    ));
    let signal = history(&table, "v(in$atod)");
    assert_eq!(signal, "0 110:X 120:1 520:X 530:0");
    assert_eq!(history(&table, "v(in$atod2)"), "0 117:1 531:0");
    assert_close(at(&table, "v($g_dpwr)", NS), 6.0, 1e-9, "the supply");
    assert_close(at(&table, "v(out)", 5.0 * NS), 5.5, 1e-3, "high");
    // `TSWHL1` shortens the delay of 4 ns by 2 ns, and `TSWLH1` that of 5 ns by
    // 1 ns. The gate passes the levels in between on, as they are no pulses.
    assert_eq!(history(&table, "v(out$dtoa)"), "1 130:X 140:0 560:X 570:1");
}

/// The usual interface of `PSpice` says `R` and `F` while the clock moves. That is
/// one edge, so that a ripple counter counts, and its outputs move as long.
#[test]
fn a_counter_with_a_slow_clock_counts() {
    let table = run(&format!(
        ".options diginitstate=0\n{FAMILY}\
         .model f ueff(tpclkqlhty=5n tpclkqhlty=5n)\n\
         V1 c 0 pulse(0 4 6n 4n 4n 16n 40n)\n\
         U1 JKFF(1) $G_DPWR $G_DGND $D_HI $D_HI c $D_HI $D_HI a $D_NC f io\n\
         U2 JKFF(1) $G_DPWR $G_DGND $D_HI $D_HI a $D_HI $D_HI b $D_NC f io\n\
         .tran 0.1n 160n"
    ));
    assert_eq!(
        history(&table, "v(c$atod)"),
        "0 70:X 80:1 280:X 290:0 470:X 480:1 680:X 690:0 870:X 880:1 1080:X 1090:0 1270:X \
         1280:1 1480:X 1490:0"
    );
    // The two capacitances of 3 and 4 pF and 100 or 80 ohms add 0.5 or 0.4 ns.
    let a = "0 335:X 345:1 734:X 744:0 1135:X 1145:1 1534:X 1544:0";
    assert_eq!(history(&table, "v(a)"), a);
    assert_eq!(history(&table, "v(b)"), "0 787:X 797:1 1586:X 1596:0");
}

/// A state name after `is=` holds until the digital node changes.
#[test]
fn a_digital_input_can_start_in_another_state() {
    let table = run(&format!(
        "{FAMILY}.model probe adc_bridge(in_low=0.5 in_high=0.5)\n\
         V2 a 0 pwl(0 0 10n 0 10.1n 1)\nA1 [a] [d] probe\n\
         V1 vdd 0 5\n\
         N1 y 0 vdd drives dgtlnet=d io is=1\n\
         N2 z 0 vdd drives dgtlnet=d io\n\
         .tran 0.1n 30n"
    ));
    assert_close(at(&table, "v(y)", 5.0 * NS), 5.0, 1e-3, "the given state");
    assert_close(at(&table, "v(z)", 5.0 * NS), 0.0, 1e-3, "the usual state");
    assert_close(at(&table, "v(y)", 20.0 * NS), 5.0, 1e-3, "after the change");
}

/// Two inverters with an RC delay: the period follows from the thresholds.
#[test]
fn an_oscillator_of_both_kinds_runs() {
    let table = run(".model t ugate()\n.model io uio(drvh=1 drvl=1)\n\
         .model sees doutput(s0name=0 s0vlo=-9 s0vhi=3 s1name=1 s1vlo=2 s1vhi=9)\n\
         O1 c 0 sees dgtlnet=d io\n\
         U1 INV $G_DPWR $G_DGND d y t io\n\
         R1 y c 100k\nC1 c 0 10p\n.ic v(c)=0\n.tran 10n 5u uic");
    // From 2 V to 3 V and back, each time towards the other rail.
    let half = 1000.0 * NS * 1.5f64.ln();
    let first = passes(&table, "v(c)", 2.5, 1000.0 * NS);
    let second = passes(&table, "v(c)", 2.5, first + 100.0 * NS);
    let third = passes(&table, "v(c)", 2.5, second + 100.0 * NS);
    assert_close(third - first, 2.0 * half, 2.0 * NS, "the period");
}

#[test]
fn missing_interfaces_leave_a_note() {
    let (session, messages) = load(
        ".model t ugate()\n.model io uio(atod1=\"special\")\nV1 a 0 5\n\
         U1 INV $G_DPWR $G_DGND a b t io\nU2 INV $G_DPWR $G_DGND a c t io\n.tran 1n 10n",
    );
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("no subcircuit `special`"), "{messages:?}");
    assert_eq!(history(&simulate(&session), "v(b)"), "0");
}

/// A dynamic node keeps its charge in `PSpice`.
#[test]
fn a_node_that_stores_charge_leaves_a_note() {
    let deck = |storage: &str| {
        let deck = signals(&[("a", &[10.0]), ("on", &[5.0, 15.0])]);
        let (_, messages) = load(&format!(
            "{deck}.model cell uio(drvz=5meg inr=10meg inld=1p tstoremn={storage})\n\
             U1 BUF3 $G_DPWR $G_DGND a on y z cell\nU2 BUF $G_DPWR $G_DGND y q t cell\n\
             .tran 1n 30n"
        ));
        messages
    };
    assert_eq!(deck("10u"), Vec::<String>::new());
    let messages = deck("1u");
    assert!(messages.len() == 1 && messages[0].contains("keeps its charge"), "{messages:?}");
}

/// A subcircuit with `m` is that many in parallel, with all their resistances
/// and capacitances, whether the interfaces are our own or not.
#[test]
fn copies_are_parallel() {
    let results = |uses: &str| {
        let table = run(&format!(
            "{FAMILY}.model own uio(drvh=100 drvl=80 inld=3p outld=4p)\n\
             .subckt gates in a b y\n\
             U1 BUF $G_DPWR $G_DGND in a t io\nU2 BUF $G_DPWR $G_DGND in b t own\n\
             U3 INV $G_DPWR $G_DGND s z t own\n.ends\n\
             .global s\n\
             U0 STIM(1,1) {SUPPLY} e own 0 0 20n 1\nU4 BUF {SUPPLY} e s t own\n\
             V1 v 0 pwl(0 0 5n 0 5.1n 4)\nR1 v in 100\nR2 a 0 50\nR3 b 0 50\nR4 y 0 1\n{uses}\n\
             .tran 0.1n 40n"
        ));
        let start = passes(&table, "v(in)", 2.0, 0.0);
        let volts = ["v(a)", "v(b)"].map(|name| at(&table, name, 39.0 * NS));
        ([start / NS, volts[0], volts[1]], history(&table, "v(s)"))
    };
    let (expected, signal) = results("X1 in a b y gates\nX2 in a b y gates\nX3 in a b y gates");
    let (found, same) = results("X1 in a b y gates m=3");
    for (found, expected) in found.iter().zip(expected) {
        assert_close(*found, expected, 0.01, "three copies");
    }
    // 100 ohms with 4 pF of the gate and 9 pF of the others: 0.9 ns.
    assert_eq!((signal.as_str(), same.as_str()), ("0 259:1", "0 259:1"));
    assert_close(expected[2], 6.0 * 50.0 / (50.0 + 100.0 / 3.0), 1e-2, "divider");
}

/// An unknown level on an analog node does not become a known one behind the
/// next input. That goes for two outputs that fight, but not if one is stronger,
/// and not for a voltage that only passes the middle.
#[test]
fn an_unknown_level_stays_unknown_on_an_analog_node() {
    let table = run(&format!(
        ".options dialect=pspice\n.model t ugate(tplhty=2n tphlty=2n)\n\
         .model oc uio(drvh=1meg drvl=50)\n.model weak uio(drvh=1k drvl=1k)\n\
         .model plain uio(drvh=1k drvl=1k)\n\
         U1 BUF {SUPPLY} $D_X open t oc\nR1 open $G_DPWR 1k\nU2 BUF {SUPPLY} open x t plain\n\
         U3 BUF {SUPPLY} $D_HI both t weak\nU4 BUF {SUPPLY} $D_LO both t weak\n\
         R2 both 0 1meg\nU5 BUF {SUPPLY} both y t plain\n\
         U6 BUF {SUPPLY} $D_X won t weak\nU7 BUF {SUPPLY} $D_HI won t oc2\n\
         .model oc2 uio(drvh=20 drvl=20)\nR3 won 0 1meg\nU8 BUF {SUPPLY} won z t plain\n\
         V1 s 0 pwl(0 0 40n 5)\nU9 BUF {SUPPLY} s slow t plain\n\
         U10 STIM(1,1) {SUPPLY} late plain 0 X 20n 1\nR4 late 0 1meg\n\
         U11 BUF {SUPPLY} late w t plain\n.tran 1n 50n"
    ));
    assert_eq!(history(&table, "v(x)"), "X");
    assert_eq!(history(&table, "v(y)"), "X");
    assert_eq!(history(&table, "v(z)"), "1");
    assert_eq!(history(&table, "v(slow)"), "0 220:1");
    assert_eq!(history(&table, "v(w)"), "X 220:1");
}

const SUPPLY: &str = "$G_DPWR $G_DGND";

#[test]
fn a_stimulus_plays_its_commands() {
    let table = run(&format!(
        ".param half=4n\n.model io uio()\n\
         U1 STIM(1,1) {SUPPLY} clk io 0s 0 REPEAT FOREVER +{{half}} 1 +6ns 0 ENDREPEAT\n\
         U2 STIM(1, 1) {SUPPLY} pulse io 0 1 10n X 20ns 0 25ns R 26ns 1 30ns F 31ns 0 40ns Z\n\
         U3 STIM(1,1) {SUPPLY} late io 5ns 1\n\
         + REPEAT 2 TIMES\n+ 2ns 0\n+ 5ns 1\n+ ENDREPEAT\n+ 30ns 0\n\
         .tran 1n 45n"
    ));
    let clock = "0 40:1 100:0 140:1 200:0 240:1 300:0 340:1 400:0 440:1";
    assert_eq!(history(&table, "v(clk)"), clock);
    assert_eq!(history(&table, "v(pulse)"), "1 100:X 200:0 250:X 260:1 300:X 310:0 400:X");
    assert_eq!(history(&table, "v(late)"), "X 50:1 70:0 100:1 120:0 150:1 300:0");
}

/// The first command after a label waits only when it is not reached by a jump.
#[test]
fn a_stimulus_jumps() {
    let table = run(&format!(
        ".model io uio()\n\
         U1 STIM(1,1) {SUPPLY} a io TIMESTEP=2ns\n\
         + 0s 0\n+ LABEL=again\n+ 3c 1\n+ +4ns 0\n+ 7c GOTO again 1 TIMES\n+ +2c 1\n\
         U2 STIM(4,31) {SUPPLY} b3 b2 b1 b0 io\n\
         + 0 51\n+ LABEL=up\n+ 5n INCR BY 01\n+ 10n GOTO up UNTIL GE 71\n+ +5n DECR BY 21\n\
         .tran 1n 45n"
    ));
    // 1 from 6 to 10 ns; the jump at 14 ns starts at once.
    assert_eq!(history(&table, "v(a)"), "0 60:1 100:0 140:1 180:0 260:1");
    // 11, 12 at 5 ns, 13, 14, 15 at 20 ns, 15 - 5 at 30 ns.
    assert_eq!(history(&table, "v(b3)"), "1");
    assert_eq!(history(&table, "v(b2)"), "0 50:1 300:0");
    assert_eq!(history(&table, "v(b1)"), "1 50:0 150:1");
    assert_eq!(history(&table, "v(b0)"), "1 50:0 100:1 150:0 200:1 300:0");
}

/// A strong stimulus wins against a gate until it lets go of the node, and it
/// drives analog nodes, too.
#[test]
fn a_stimulus_has_strengths() {
    let table = run(&format!(
        ".model t ugate()\n.model io uio()\n.model strong uio(drvh=0 drvl=0)\n\
         U1 STIM(1,1) {SUPPLY} reset strong 0 0 20ns Z\n\
         U2 BUF {SUPPLY} $D_HI reset t io\n\
         U3 STIM(1,1) {SUPPLY} v io 0 0 10ns 1 20ns Z\nR1 v 0 50\n\
         .tran 1n 40n"
    ));
    assert_eq!(history(&table, "v(reset)"), "0 200:1");
    assert_close(at(&table, "v(v)", 15.0 * NS), 2.5, 1e-3, "50 ohms on both sides");
    assert_close(at(&table, "v(v)", 30.0 * NS), 0.0, 1e-3, "off");
}

/// A clock that never ends must not make the simulator remember its edges.
#[test]
fn a_stimulus_runs_through_a_long_analysis() {
    let table = run(&format!(
        ".model io uio()\n.model f ueff()\n.options diginitstate=0\n\
         U1 STIM(1,1) {SUPPLY} clk io 0 0 REPEAT -1 TIMES +0.5us 1 +0.5us 0 ENDREPEAT\n\
         U2 JKFF(1) {SUPPLY} $D_HI $D_HI clk $D_HI $D_HI q $D_NC f io\n\
         .tran 1u 2m"
    ));
    let edges = column(&table, "v(q)").windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert!((1998..=2000).contains(&edges), "{edges}");
}

/// Libraries hand the supplies through their subcircuits. Nothing needs them as
/// long as every node is digital.
#[test]
fn a_supply_that_is_not_used_is_no_node() {
    let part = ".subckt inv a y optional: P=$G_DPWR_3V Q=$G_DGND_3V params: L=0\n\
                U1 INV P Q a y t io io_level={L}\n.ends\n\
                .subckt pair a y P Q\nX1 a b P Q inv\nX2 b y inv\n.ends\n\
                .model t ugate(tplhmn=-1 tplhty=3n tplhmx=6n tphlmn=-1 tphlmx=8n)\n.model io uio()\n";
    let stimulus = format!("U1 STIM(1,1) {SUPPLY} a io 0 0 10n 1\n.tran 1n 40n");
    let table = run(&format!("{part}X1 a y $G_DPWR_3V $G_DGND_3V pair\n{stimulus}"));
    // Without a typical value it is the largest one divided by 1.6.
    assert_eq!(history(&table, "v(y)"), "0 180:1");
    // An analog load needs them.
    let table = run(&format!(
        "{part}X1 a y $G_DPWR_3V $G_DGND_3V pair\nV1 $G_DPWR_3V 0 3\nV2 $G_DGND_3V 0 0\n\
         R1 y 0 1meg\n{stimulus}"
    ));
    assert_close(at(&table, "v(y)", 30.0 * NS), 3.0, 0.01, "the high level");
}

#[test]
fn digital_nodes_are_printed() {
    let deck = format!(
        ".model io uio()\nU1 STIM(2,11) {SUPPLY} a b io 0 00 5n 1X\nV1 c 0 1\nR1 c 0 1\n\
         .tran 1n 10n\n"
    );
    let (session, messages) = load(&format!("{deck}.print tran D(a) v(c)\n.print/dgtlchg tran b"));
    assert!(messages.is_empty(), "{messages:?}");
    let names: Vec<&str> = session.deck().saves.iter().map(|save| save.signal.as_str()).collect();
    assert_eq!(names, ["v(a)", "v(c)", "v(b)"]);
    let table = simulate(&session);
    assert_eq!(
        (history(&table, "v(a)"), history(&table, "v(b)")),
        ("0 50:1".into(), "0 50:X".into())
    );
    let (_, messages) = load(&format!("{deck}.print tran D(c) D(x)"));
    let expected = ["the node `c` is analog", "there is no node `x`"];
    for (message, expected) in messages.iter().zip(expected) {
        assert!(message.starts_with(expected), "{message}");
    }
    assert_eq!(messages.len(), 2, "{messages:?}");
}

/// What `eprint` of ngspice 47 shows for the circuit below.
const NGSPICE: [(&str, &str); 7] = [
    ("y1", "0 230:1 670:0 830:1 1150:0 1430:1"),
    ("y2", "0 330:1 670:0 980:1 1230:0 1530:1"),
    ("y3", "1 350:0 980:1 1550:0"),
    ("y4", "1 250:0 430:1 850:0 1130:1 1450:0 1730:1"),
    ("q1", "0 880:1 1480:0"),
    ("q2", "0 480:1 1780:0"),
    ("q3", "0 280:1 880:0 1480:1"),
];

/// ngspice turns the devices into its own. Its flip-flops and latches then take
/// the mean of both delays and 1 ns more, so both are equal here, and all delays
/// of `e` and `l` were 1 ns shorter there.
#[test]
fn a_circuit_does_what_ngspice_does() {
    let sources: String = [
        ("a", "0 0 30n 0 30.001n 1 95n 1 95.001n 0 150n 0 150.001n 1"),
        ("b", "0 1 62n 1 62.001n 0 118n 0 118.001n 1"),
        ("clk", "0 0 20n 0 20.001n 1 40n 1 40.001n 0 80n 0 80.001n 1 110n 1 110.001n 0 140n 0 140.001n 1 170n 1 170.001n 0"),
        ("r", "0 0 10n 0 10.001n 1"),
    ]
    .iter()
    .map(|(name, points)| format!("V{name} a{name} 0 PWL({points})\nR{name} a{name} 0 1k\n"))
    .collect();
    let table = run(&format!(
        "{sources}\
         A1 [aa ab aclk ar] [a b clk r] bridge\n\
         .model bridge adc_bridge(in_low=0.5 in_high=0.5 rise_delay=1p fall_delay=1p)\n\
         .subckt dut a b clk r y1 y2 y3 y4 q1 q2 q3\n\
         U1 AO(2,2) $G_DPWR $G_DGND a b clk r y1 g io\n\
         U2 NXOR $G_DPWR $G_DGND a b y2 g io\n\
         U3 INVA(2) $G_DPWR $G_DGND a clk y3 y4 g io\n\
         U4 DFF(1) $G_DPWR $G_DGND $D_HI r clk a q1 $D_NC e io\n\
         U5 JKFF(1) $G_DPWR $G_DGND $D_HI r clk a b q2 $D_NC e io\n\
         U6 DLTCH(1) $G_DPWR $G_DGND $D_HI r clk b q3 $D_NC l io\n\
         .model g ugate(tplhTY=3n tphlTY=5n)\n\
         .model e ueff(tpclkqlhTY=8n tpclkqhlTY=8n tppcqlhTY=4n tppcqhlTY=4n)\n\
         .model l ugff(tpgqlhTY=8n tpgqhlTY=8n tpdqlhTY=6n tpdqhlTY=6n tppcqlhTY=4n tppcqhlTY=4n)\n\
         .model io uio()\n.ends\n\
         X1 a b clk r y1 y2 y3 y4 q1 q2 q3 dut\n.tran 0.5n 200n"
    ));
    for (node, expected) in NGSPICE {
        assert_eq!(history(&table, &format!("v({node})")), expected, "{node}");
    }
}
