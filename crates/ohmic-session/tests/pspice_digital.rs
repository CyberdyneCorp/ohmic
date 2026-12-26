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
