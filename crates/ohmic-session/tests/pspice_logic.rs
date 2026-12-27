//! `LOGICEXP`, `PINDLY` and `CONSTRAINT` of `PSpice` in parts like those of a
//! library, checked against results worked out by hand.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod digital;

use digital::{NS, column, history, load, run, simulate};
use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::BatchSettings;

const SUPPLY: &str = "$G_DPWR $G_DGND";
const MODELS: &str = ".model none ugate()\n.model edge ueff()\n.model io uio()\n";

/// A full adder for two bits. The carry has rules for each cause.
const ADDER: &str = "\
.subckt add2 a1_i a0_i b1_i b0_i c_i s1_o s0_o c_o
+ optional: DPWR=$G_DPWR DGND=$G_DGND
+ params: MNTYMXDLY=0 IO_LEVEL=0
Ulogic LOGICEXP (5, 3) DPWR DGND
+ a1_i a0_i b1_i b0_i c_i   ; inputs
+ s1 s0 c                   ; outputs
+ none io IO_LEVEL={IO_LEVEL}
* The carry between the bits is a variable.
+ LOGIC:
+   p0 = { a0_i ^ b0_i }  p1 = { a1_i ^ b1_i }
+   k = { (a0_i & b0_i)
*     comments may stand anywhere
+         | (p0 & c_i) }   ; also here; it's so
+   s0 = { p0 ^ c_i }
+
+   s1 = { p1 ^ k }
+   c = { (a1_i & b1_i) | (p1 & k) }
Udelay PINDLY(3,0,5) DPWR DGND
+ s1 s0 c
+ a1_i a0_i b1_i b0_i c_i
+ s1_o s0_o c_o
+ io MNTYMXDLY={MNTYMXDLY} IO_LEVEL={IO_LEVEL}
+ BOOLEAN:
+   carry = { CHANGED(c_i, 0) }
+   data = { CHANGED(a1_i,0) | CHANGED(a0_i,0) | CHANGED(b1_i,0) | CHANGED(b0_i,0) }
+ PINDLY:
+   s1_o, s0_o = {
+     CASE(
+       carry & ~data & TRN_LH, DELAY(-1, 16NS, 24NS),  ; Rule 1
+       carry & ~data & TRN_HL, DELAY(-1, 15NS, 24NS),
+       TRN_LH, DELAY(5NS, 12NS, 20NS),
+       TRN_HL, DELAY(5NS, -1, 25NS),
+       DELAY(-1, 17NS, -1)
+     ) }
+   c_o = { CASE(carry, DELAY(-1, 11NS, 17NS), DELAY(-1, 10NS, 17NS)) }
.ends
";

/// Levels in the order in which they count as digits.
const LEVELS: [f64; 3] = [0.0, 1.0, 0.5];

/// Every combination of 0, 1 and X for so many inputs, first input first.
fn combinations(inputs: u32) -> Vec<Vec<f64>> {
    let digit = |number: usize, place: u32| LEVELS[number / 3_usize.pow(place) % 3];
    (0..3_usize.pow(inputs))
        .map(|number| (0..inputs).rev().map(|place| digit(number, place)).collect())
        .collect()
}

/// Sets `nodes` to one combination after the other, `step` nanoseconds each.
fn play(nodes: &str, rows: &[Vec<f64>], step: usize) -> String {
    let width = rows[0].len();
    let mut deck = format!("Uplay STIM({width},{}) {SUPPLY} {nodes} io\n", "1".repeat(width));
    for (index, row) in rows.iter().enumerate() {
        let digits = row.iter().map(|&level| {
            if level == 0.5 {
                'X'
            } else if level > 0.5 {
                '1'
            } else {
                '0'
            }
        });
        deck += &format!("+ {}n {}\n", index * step, digits.collect::<String>());
    }
    deck + &format!(".tran 1n {}n\n", rows.len() * step)
}

/// The levels of `nodes` at the end of each step.
fn answers(table: &Table, nodes: &str, rows: usize, step: usize) -> Vec<Vec<f64>> {
    let time = column(table, "time");
    let columns: Vec<_> =
        nodes.split(' ').map(|node| column(table, &format!("v({node})"))).collect();
    let at =
        |row: usize| time.partition_point(|&t| t < (((row + 1) * step) as f64 - 0.01) * NS) - 1;
    (0..rows).map(|row| columns.iter().map(|column| column[at(row)]).collect()).collect()
}

/// What a gate makes of levels that may be unknown.
fn and(a: f64, b: f64) -> f64 {
    if a == 0.0 || b == 0.0 { 0.0 } else { if a == 1.0 && b == 1.0 { 1.0 } else { 0.5 } }
}

fn or(a: f64, b: f64) -> f64 {
    1.0 - and(1.0 - a, 1.0 - b)
}

fn xor(a: f64, b: f64) -> f64 {
    if a == 0.5 || b == 0.5 { 0.5 } else { (a - b).abs() }
}

#[test]
fn an_adder_has_its_truth_table() {
    let rows = combinations(5);
    let deck = format!("{MODELS}{ADDER}{}", play("a1 a0 b1 b0 c", &rows, 50));
    let table = run(&format!("{deck}X1 a1 a0 b1 b0 c s1 s0 co add2"));
    let found = answers(&table, "s1 s0 co", rows.len(), 50);
    let mut unknown = 0;
    for (row, found) in rows.iter().zip(&found) {
        let &[a1, a0, b1, b0, c] = &row[..] else { panic!() };
        let (p0, p1) = (xor(a0, b0), xor(a1, b1));
        let k = or(and(a0, b0), and(p0, c));
        let expected = [xor(p1, k), xor(p0, c), or(and(a1, b1), and(p1, k))];
        assert_eq!(found[..], expected, "{row:?}");
        unknown += usize::from(found.contains(&0.5));
        if !row.contains(&0.5) {
            let sum = 2.0 * (a1 + b1) + a0 + b0 + c;
            assert_eq!(4.0 * found[2] + 2.0 * found[0] + found[1], sum, "{row:?}");
        }
    }
    // One unknown input is enough to hide the sum.
    assert_eq!((rows.len(), unknown), (243, 243 - 32));
}

/// Each change takes the delay of the first rule that fits it.
#[test]
fn rules_choose_the_delay() {
    let deck = |choice: &str| {
        format!(
            "{MODELS}{ADDER}\
             U1 STIM(5,11111) {SUPPLY} a1 a0 b1 b0 c io 0 00000\n\
             + 100n 01000 200n 01001 300n 00000 400n 00001 500n 00000 600n 0000X 700n 00001\n\
             X1 a1 a0 b1 b0 c s1 s0 co add2 {choice}\n.tran 1n 800n"
        )
    };
    let table = run(&deck(""));
    // 100: data, up. 200: carry, s0 down and s1 up. 300: both, s1 down, which
    // has only a minimum and a maximum. 400 and 500: carry alone. 600: no rule
    // is for an unknown level.
    assert_eq!(history(&table, "v(s0)"), "0 1120:1 2150:0 4160:1 5150:0 6170:X 7170:1");
    assert_eq!(history(&table, "v(s1)"), "0 2160:1 3150:0");
    assert_eq!(history(&table, "v(co)"), "0");
    let table = run(&deck("params: MNTYMXDLY=1"));
    assert_eq!(history(&table, "v(s0)"), "0 1050:1 2060:0 4064:1 5060:0 6068:X 7068:1");
    assert_eq!(history(&table, "v(s1)"), "0 2064:1 3050:0");
    let table = run(&deck("params: MNTYMXDLY=3"));
    assert_eq!(history(&table, "v(s0)"), "0 1200:1 2240:0 4240:1 5240:0 6272:X 7272:1");
}

/// A counter with a clear that acts at once and a load at the clock. The limits
/// are in the part itself and in a checker of its own.
const COUNTER: &str = "\
.subckt count3 clk_i clr_i load_i en_i a_i b_i c_i qa_o qb_o qc_o carry_o
+ optional: DPWR=$G_DPWR DGND=$G_DGND
Ulogic LOGICEXP(10,11) DPWR DGND
+ clk_i clr_i load_i en_i a_i b_i c_i qa qb qc
+ clk clr load en a b c da db dc carry
+ none io
+ LOGIC:
+ clk = {clk_i} clr = {clr_i} load = {load_i} en = {en_i} a = {a_i} b = {b_i} c = {c_i}
+ go = { load & en }
+ da = { (~load & a) | (load & (qa ^ go)) }
+ db = { (~load & b) | (load & (qb ^ (go & qa))) }
+ dc = { (~load & c) | (load & (qc ^ (go & qa & qb))) }
+ carry = { en & qa & qb & qc }
Uflops DFF(3) DPWR DGND $D_HI clr clk da db dc qa qb qc $D_NC $D_NC $D_NC edge io
Udelay PINDLY(4,0,3) DPWR DGND
+ qa qb qc carry  clk clr en  qa_o qb_o qc_o carry_o
+ io
+ BOOLEAN: step = { CHANGED_LH(clk, 0) }
+ PINDLY:
+ qa_o qb_o qc_o = {
+   CASE( step & TRN_LH, DELAY(-1,13ns,24ns),
+         step & TRN_HL, DELAY(-1,18ns,27ns),
+         CHANGED_HL(clr,0), DELAY(-1,20ns,28ns),
+         DELAY(-1,30ns,40ns) ) }
+ carry_o = { CASE( CHANGED(en,0), DELAY(-1,9ns,14ns), DELAY(-1,25ns,35ns) ) }
Ulimits CONSTRAINT(7) DPWR DGND
+ clk clr load en a b c
+ io
+ FREQ: NODE = clk MAXFREQ = 25MEG
+ WIDTH: NODE = clr MIN_LO = 20ns
+ SETUP_HOLD: DATA(3) = a b c CLOCK LH = clk SETUPTIME = 20ns HOLDTIME = 3ns
+   WHEN = { clr != '0 & load == '0 }
+ SETUP_HOLD: DATA(1) = clr CLOCK LH = clk RELEASETIME_LH = 25ns
.ends
";

#[test]
fn a_counter_counts_loads_and_clears() {
    let table = run(&format!(
        "{MODELS}{COUNTER}\
         Uclk STIM(1,1) {SUPPLY} clk io 0s 0 REPEAT FOREVER +50ns 1 +50ns 0 ENDREPEAT\n\
         * clear, load, enable, then the data c b a\n\
         U1 STIM(6,1113) {SUPPLY} clr load en c b a io\n\
         + 0s 0110 20ns 1110 320ns 1015 420ns 1110 730ns 1100 740ns 1110 1080ns 0110\n\
         X1 clk clr load en a b c qa qb qc carry count3\n\
         .tran 1n 1150n"
    ));
    // Edges at 50, 150, ...: 1, 2, 3, then 5 at 350, 6, 7, 0 at 650, 1 at 750,
    // 2, 3, 4 at 1050, and 0 from 1080 on.
    assert_eq!(
        history(&table, "v(qa)"),
        "0 630:1 1680:0 2630:1 4680:0 5630:1 6680:0 7630:1 8680:0 9630:1 10680:0"
    );
    assert_eq!(history(&table, "v(qb)"), "0 1630:1 3680:0 4630:1 6680:0 8630:1 10680:0");
    assert_eq!(history(&table, "v(qc)"), "0 3630:1 6680:0 10630:1 11000:0");
    assert_eq!(history(&table, "v(carry)"), "0 5750:1 6750:0");
}

/// Everything that a run warns about.
fn warnings(text: &str) -> Vec<String> {
    let (session, messages) = load(text);
    assert!(messages.is_empty(), "{messages:?}");
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.warnings.iter().map(ToString::to_string).collect()
}

/// The counter with its limits, each of them violated once.
#[test]
fn a_part_reports_its_limits() {
    let found = warnings(&format!(
        "{MODELS}{COUNTER}\
         Uclk STIM(1,1) {SUPPLY} clk io 0 0 50n 1 80n 0 150n 1 180n 0 250n 1 270n 0 285n 1 300n 0\n\
         U1 STIM(6,1113) {SUPPLY} clr load en c b a io\n\
         + 0s 0110 30ns 1110 120ns 1010 135ns 1011 152ns 1013 200ns 0110 210ns 1110\n\
         X1 clk clr load en a b c qa qb qc carry count3\n\
         .tran 1n 400n"
    ));
    let expected = [
        "`x1.ulimits` at 50 ns: `x1.clr` changed 20 ns before `x1.clk` rose, but the release time \
         is 25 ns",
        "`x1.ulimits` at 150 ns: `x1.a` was stable for 15 ns before `x1.clk` rose, but the setup \
         time is 20 ns",
        "`x1.ulimits` at 152 ns: `x1.b` changed 2 ns after the edge of `x1.clk`, but the hold time \
         is 3 ns",
        "`x1.ulimits` at 210 ns: `x1.clr` was low for 10 ns, but the shortest time is 20 ns",
        "`x1.ulimits` at 285 ns: the period of `x1.clk` was 35 ns, but the shortest one is 40 ns",
    ];
    assert_eq!(found, expected);
}

/// Buffers that share a line, each with an enable of its own.
#[test]
fn outputs_switch_off_with_their_own_delays() {
    let table = run(&format!(
        "{MODELS}\
         .subckt buf3 a oe y optional: P=$G_DPWR G=$G_DGND\n\
         U1 PINDLY(1,1,0) P G a oe y io\n\
         + TRISTATE:\n\
         +ENABLE LO = oe\n\
         + y = {{ CASE( TRN_LH, DELAY(-1,2n,-1), TRN_HL, DELAY(-1,3n,-1), TRN_HZ, DELAY(-1,4n,-1),\n\
         +   TRN_LZ, DELAY(-1,5n,-1), TRN_ZH, DELAY(-1,6n,-1), TRN_ZL, DELAY(-1,7n,-1),\n\
         +   DELAY(-1,9n,-1) ) }}\n\
         .ends\n\
         U2 STIM(3,111) {SUPPLY} a b oe io 0 001 20n 000 40n 100 60n 000 80n 001 100n 101 120n 100\n\
         + 140n 101 160n 10X 180n 100\n\
         U3 INV {SUPPLY} oe other none io\n\
         X1 a oe alone buf3\nX2 a oe bus buf3\nX3 b other bus buf3\n.tran 1n 200n"
    ));
    assert_eq!(history(&table, "v(alone)"), "X 270:0 420:1 630:0 850:X 1260:1 1440:X 1890:1");
    // The other buffer has a 0. It lets go before the first one drives a 0,
    // but overlaps with a 1.
    assert_eq!(
        history(&table, "v(bus)"),
        "0 250:X 270:0 420:1 630:0 850:X 870:0 1250:X 1260:1 1440:X 1470:0 1690:X 1890:1"
    );
}

/// Three inputs and an enable, with the delays of the timing model.
#[test]
fn a_decoder_has_its_truth_table() {
    let mut rows = combinations(4);
    rows.push(vec![0.0; 4]);
    let outputs = "y0 y1 y2 y3 y4 y5 y6 y7";
    let mut part = format!(
        ".model slow ugate(tplhty=4n tphlty=7n)\n\
         .subckt dec3 g c b a {outputs}\n\
         U1 LOGICEXP(4,8) {SUPPLY} g c b a {outputs} slow io\n+ LOGIC:\n+ on = {{ ~g }}\n"
    );
    for output in 0..8 {
        let term = |bit: usize, name: &str| {
            if output >> bit & 1 == 1 { name.to_owned() } else { format!("~{name}") }
        };
        let terms = [term(2, "c"), term(1, "b"), term(0, "a")].join(" & ");
        part += &format!("+ y{output} = {{ ~(on & {terms}) }}\n");
    }
    let deck = play("g c b a", &rows, 20);
    let table = run(&format!("{MODELS}{part}.ends\n{deck}X1 g c b a {outputs} dec3"));
    for (row, found) in rows.iter().zip(answers(&table, outputs, rows.len(), 20)) {
        for (output, &found) in found.iter().enumerate() {
            let selected =
                [2, 1, 0].iter().zip(&row[1..]).fold(1.0 - row[0], |all, (bit, &input)| {
                    and(all, if output >> bit & 1 == 1 { input } else { 1.0 - input })
                });
            assert_eq!(found, 1.0 - selected, "output {output} for {row:?}");
        }
    }
    let changes = history(&table, "v(y1)");
    // The second row selects it at 20 ns, the third one makes it unknown.
    assert!(changes.starts_with("1 270:0 440:X 640:1"), "{changes}");
}

/// Outputs that are inputs as well make a latch, in which an output that was
/// assigned before has no delay, and a long chain within one
/// device comes to rest.
#[test]
fn a_device_can_feed_itself() {
    let table = run(&format!(
        "{MODELS}.model t ugate(tplhty=2n tphlty=3n)\n\
         U1 STIM(2,11) {SUPPLY} s r io 0 01 20n 00 40n 10 60n 00 80n 01\n\
         U2 LOGICEXP(4,2) {SUPPLY} s r q qb q qb t io LOGIC: q = {{ ~(r | qb) }} qb = {{ ~(s | q) }}\n\
         .tran 1n 100n"
    ));
    assert_eq!(history(&table, "v(q)"), "0 450:1 830:0");
    assert_eq!(history(&table, "v(qb)"), "1 430:0 820:1");
    let nodes =
        |first: usize| (first..first + 60).map(|index| format!(" n{index}")).collect::<String>();
    let gates: String =
        (0..60).rev().map(|index| format!("+ n{} = {{ ~n{index} }}\n", index + 1)).collect();
    let table = run(&format!(
        "{MODELS}U1 STIM(1,1) {SUPPLY} n0 io 0 1\n\
         U2 LOGICEXP(60,60) {SUPPLY}{}{} none io\n+ LOGIC:\n{gates}.tran 1n 5n",
        nodes(0),
        nodes(1)
    ));
    assert_eq!((history(&table, "v(n59)"), history(&table, "v(n60)")), ("0".into(), "1".into()));
}

/// The five levels are constants, unless a node has such a name.
#[test]
fn expressions_have_constants() {
    let table = run(&format!(
        "{MODELS}U1 STIM(2,11) {SUPPLY} a 1 io 0 00 20n 10\n\
         U2 LOGICEXP(1,4) {SUPPLY} a w x y z none io\n\
         + LOGIC: w = {{ a & 1 }} x = {{ a | X }} y = {{ a & '1 }} z = {{ a ^ '1 }}\n\
         U3 LOGICEXP(2,2) {SUPPLY} a 1 u v none io\n\
         + LOGIC: u = {{ a & 1 }} v = {{ a & '1 }}\n.tran 1n 40n"
    ));
    for (name, expected) in [
        ("w", "0 200:1"),
        ("x", "X 200:1"),
        ("y", "0 200:1"),
        ("z", "1 200:0"),
        ("u", "0"),
        ("v", "0 200:1"),
    ] {
        assert_eq!(history(&table, &format!("v({name})")), expected, "{name}");
    }
}

/// A pulse that is shorter than its delay gets lost, and one with a node that
/// is analog has the delay up to the middle of the voltage.
#[test]
fn delays_are_inertial_and_know_the_interface() {
    let part = "+ PINDLY: y = { CASE(TRN_LH, DELAY(-1,8n,-1), DELAY(-1,5n,-1)) }\n";
    let table = run(&format!(
        "{MODELS}U1 STIM(1,1) {SUPPLY} a io 0 0 20n 1 26n 0 40n 1 60n 0\n\
         U2 PINDLY(1,0,0) {SUPPLY} a y io\n{part}.tran 1n 80n"
    ));
    assert_eq!(history(&table, "v(y)"), "0 480:1 650:0");
    let table = run(&format!(
        "{MODELS}U1 STIM(1,1) {SUPPLY} a io 0 0 20n 1\n\
         U2 PINDLY(1,0,0) {SUPPLY} a y io\n{part}R1 y 0 1meg\n.tran 0.1n 40n"
    ));
    let (time, volts) = (column(&table, "time"), column(&table, "v(y)"));
    let middle = time[volts.iter().position(|&volts| volts > 2.5).unwrap()];
    assert!((middle / NS - 28.0).abs() < 0.1, "{middle}");
}

/// Conditions of every kind, one output for each.
#[test]
fn conditions_follow_the_manual() {
    let conditions = [
        ("TRUE", true),
        ("~TRUE", false),
        ("FALSE | TRUE ^ TRUE", false),
        ("TRUE == ~FALSE", true),
        ("TRUE != ~FALSE", false),
        ("one == '1 & zero == 0", true),
        ("one != zero", true),
        ("x == 'X", true),
        ("x != '1", true),
        ("CHANGED(old, 9n)", false),
        ("CHANGED(old, 10n)", true),
        ("CHANGED_LH(old, 10n)", false),
        ("CHANGED_HL(old, 10n)", true),
        ("TRN_LH & TRN_L$ & TRN_$H", true),
        ("TRN_HL | TRN_ZH | TRN_LZ | TRN_$Z", false),
    ];
    let names = |letter: char| -> String {
        (0..conditions.len()).map(|index| format!(" {letter}{index}")).collect()
    };
    let mut deck = format!(
        "{MODELS}U1 STIM(2,11) {SUPPLY} a old io 0 00 10n 01 20n 00 30n 10\n\
         U2 LOGICEXP(1,{n}) {SUPPLY} a{} none io\n+ LOGIC:\n",
        names('d'),
        n = conditions.len()
    );
    for index in 0..conditions.len() {
        deck += &format!("+ d{index} = {{ a }}\n");
    }
    deck += &format!(
        "U3 PINDLY({},0,4) {SUPPLY}{} old $D_HI $D_LO $D_X{} io\n+ PINDLY:\n",
        conditions.len(),
        names('d'),
        names('y')
    );
    for (index, (condition, _)) in conditions.iter().enumerate() {
        let condition =
            condition.replace("one", "$D_HI").replace("zero", "$D_LO").replace("x ", "$D_X ");
        deck +=
            &format!("+ y{index} = {{ CASE({condition}, DELAY(1n,2n,3n), DELAY(4n,5n,6n)) }}\n");
    }
    let table = run(&format!("{deck}.tran 1n 50n"));
    for (index, (condition, holds)) in conditions.iter().enumerate() {
        let expected = if *holds { "0 320:1" } else { "0 350:1" };
        assert_eq!(history(&table, &format!("v(y{index})")), expected, "{condition}");
    }
}

/// Runs a checker for the inputs `c` and `d`, which play `rows`.
fn check(limits: &str, rows: &str) -> Vec<String> {
    let found = warnings(&format!(
        "{MODELS}U1 STIM(2,11) {SUPPLY} c d io {rows}\n\
         U2 CONSTRAINT(2) {SUPPLY} c d io\n+ {limits}\n.tran 1n 200n"
    ));
    found.iter().map(|text| text.strip_prefix("`u2` at ").unwrap().to_owned()).collect()
}

#[test]
fn setup_and_hold_times() {
    let setup = "SETUP_HOLD: CLOCK LH = c DATA(1) = d SETUPTIME = 10n";
    let both = "SETUP_HOLD: CLOCK LH = c DATA(1) = d SETUPTIME = 10n HOLDTIME = 5n";
    let hold = "SETUP_HOLD: CLOCK LH = c DATA(1) = d HOLDTIME = 5n";
    let release = "SETUP_HOLD: CLOCK LH = c DATA(1) = d RELEASETIME_LH = 10n";
    let falling = "SETUP_HOLD: CLOCK HL = c DATA(1) = d SETUPTIME_LO = 10n HOLDTIME_HI = 5n";
    let quiet = "SETUP_HOLD: CLOCK LH = c DATA(1) = d SETUPTIME = 10n WHEN = { d == '1 }";
    for (limits, rows, expected) in [
        (setup, "0 00 20n 01 30n 11", ""),
        (setup, "0 00 21n 01 30n 11", "30 ns: `d` was stable for 9 ns"),
        // Data that change with the clock count as they were before.
        (setup, "0 00 30n 11", ""),
        (setup, "0 00 25n 01 30n 10", "30 ns: `d` was stable for 5 ns"),
        (both, "0 00 30n 11", "30 ns: `d` changed 0 ps after"),
        (both, "0 00 30n 10 35n 11", ""),
        (both, "0 00 30n 10 34n 11", "34 ns: `d` changed 4 ns after"),
        // Only the first change counts, and none after the clock has fallen.
        (both, "0 00 30n 10 36n 11 36.5n 10", ""),
        (both, "0 00 30n 10 31n 00 32n 01", ""),
        (both, "0 00 20n 0X 30n 1X 32n 10", ""),
        (hold, "0 00 30n 11 40n 10", ""),
        (hold, "0 00 30n 11 32n 10", "32 ns: `d` changed 2 ns after"),
        (release, "0 00 20n 01 30n 11", ""),
        (release, "0 00 25n 01 30n 11", "30 ns: `d` changed 5 ns before `c` rose"),
        (release, "0 00 30n 11", "30 ns: `d` changed 0 ps before `c` rose"),
        (release, "0 01 25n 00 30n 10", ""),
        (falling, "0 10 25n 11 30n 01 34n 00", "34 ns: `d` changed 4 ns after"),
        (falling, "0 11 25n 10 30n 00 34n 01", "30 ns: `d` was stable for 5 ns before `c` fell"),
        (quiet, "0 01 25n 00 30n 10", ""),
        (quiet, "0 00 25n 01 30n 11", "30 ns: `d` was stable for 5 ns"),
        (setup, "0 X0 25n X1 30n 11", ""),
    ] {
        let found = check(limits, rows);
        assert_eq!(found.len(), usize::from(!expected.is_empty()), "{limits} {rows}: {found:?}");
        let is_expected = found.first().is_none_or(|text| text.starts_with(expected));
        assert!(is_expected, "{limits} {rows}: {found:?}");
    }
}

#[test]
fn widths_periods_and_general_limits() {
    let width = "WIDTH: NODE = c MIN_HI = 10n MIN_LO = 5n MESSAGE = \"Too; Short\"";
    let clock =
        "0 00 10n 10 15n 00 40n 10 45n 00 55n 10 60n 00 70n 10 75n 00 110n 10 115n 00 120n 10";
    for (limits, rows, expected) in [
        (width, "0 10 5n 00 10n 10 20n 00 30n X0 32n 00", &[][..]),
        (
            width,
            "0 00 10n 10 19n 00 23n 10",
            &[
                "19 ns: `c` was high for 9 ns, but the shortest time is 10 ns. Too; Short",
                "23 ns: `c` was low for 4 ns, but the shortest time is 5 ns. Too; Short",
            ],
        ),
        // The periods are 30, 15, 15, 40 and 10 ns. Of several short ones in a
        // row the first counts.
        (
            "FREQ: NODE = c MAXFREQ = 50meg",
            clock,
            &[
                "55 ns: the period of `c` was 15 ns, but the shortest one is 20 ns",
                "120 ns: the period of `c` was 10 ns, but the shortest one is 20 ns",
            ],
        ),
        ("FREQ: NODE = c MINFREQ = 25meg", clock, &[]),
        (
            "FREQ: NODE = c MINFREQ = 40meg WHEN { d == '0 }",
            clock,
            &[
                "40 ns: the period of `c` was 30 ns, but the longest one is 25 ns",
                "110 ns: the period of `c` was 40 ns, but the longest one is 25 ns",
            ],
        ),
        (
            "BOOLEAN: both = { c == '1 & d == '1 } GENERAL: WHEN { both } MESSAGE = \"Both\"",
            "0 00 10n 11 20n 01 30n 11",
            &["10 ns: Both", "30 ns: Both"],
        ),
        (
            "GENERAL: WHEN { TRUE } MESSAGE = \"Change\" ERRORLIMIT = 2",
            clock,
            &["10 ns: Change", "15 ns: Change (no more violations of this limit are reported)"],
        ),
    ] {
        assert_eq!(check(limits, rows), expected, "{limits} {rows}");
    }
}

/// A driver that lets go of a line changes its strength, but not its level if
/// a weaker one holds it.
#[test]
fn another_strength_is_no_change() {
    let found = warnings(&format!(
        "{MODELS}.model three utgate()\n.model weak uio(drvh=5k drvl=5k)\n\
         U1 STIM(2,11) {SUPPLY} en a io 0 10 10n 11 20n 01\n\
         U2 BUF3 {SUPPLY} a en c three io\nU3 BUF {SUPPLY} a c none weak\n\
         U4 CONSTRAINT(1) {SUPPLY} c io GENERAL: WHEN {{ c == '1 }} MESSAGE = \"High\"\n\
         .tran 1n 50n"
    ));
    assert_eq!(found, ["`u4` at 10 ns: High"]);
}

/// `DIGERRDEFAULT` counts for each limit, and zero is no limit but the one of an
/// analysis.
#[test]
fn the_number_of_messages_has_a_limit() {
    let count = |option: &str| {
        let found = warnings(&format!(
            "{MODELS}.options dialect=pspice {option}\n\
             U1 STIM(1,1) {SUPPLY} c io 0 0 REPEAT FOREVER +1n 1 +1n 0 ENDREPEAT\n\
             U2 CONSTRAINT(1) {SUPPLY} c io GENERAL: WHEN {{TRUE}} MESSAGE=\"m\"\n.tran 1n 1.5u"
        ));
        (found.len(), found.last().unwrap().contains("not reported"))
    };
    assert_eq!(count("").0, 20);
    assert_eq!(count("digerrdefault=3").0, 3);
    assert_eq!(count("digerrdefault=0"), (1000, true));
}

/// The solver takes some steps back, which must not double a message or lose a
/// change.
#[test]
fn steps_that_are_repeated_report_once() {
    let found = warnings(&format!(
        "{MODELS}V1 a 0 pulse(0 5 10n 1n 1n 4n 20n)\nR1 a b 100\nC1 b 0 5p\nD1 b 0 dx\nR2 y c 1k\n\
         C2 c 0 1p\n.model dx d\n\
         U1 PINDLY(1,0,0) {SUPPLY} a y io PINDLY: y = {{ DELAY(-1,1n,-1) }}\n\
         + WIDTH: NODE = a MIN_HI = 10n\n\
         .tran 1n 100n"
    ));
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found[0].contains("`a` was high for 5 ns"), "{found:?}");
}

/// Violations of a `PINDLY` do not change its outputs.
#[test]
fn affects_is_noted() {
    let text = format!(
        "{MODELS}U1 STIM(1,1) {SUPPLY} a io 0 0 10n 1 15n 0\n\
         U2 PINDLY(1,0,0) {SUPPLY} a y io PINDLY: y = {{ DELAY(-1,1n,-1) }}\n\
         + WIDTH: NODE = a MIN_HI = 10n AFFECTS(1) = y\n.tran 1n 30n"
    );
    let (session, messages) = load(&text);
    let [message] = &messages[..] else { panic!("{messages:?}") };
    assert!(message.contains("`affects` has no effect"), "{message}");
    assert_eq!(history(&simulate(&session), "v(y)"), "0 110:1 160:0");
}

/// Four parts that ngspice 47 can read: it takes neither `'1` in an expression nor
/// `$G_DPWR` as the supply of a device. All rules of a part give the same delay, as
/// ngspice uses the smallest one of all for every change.
const SHARED: &str = "\
.subckt add2 a1_i a0_i b1_i b0_i c_i s1_o s0_o c_o optional: DPWR=$G_DPWR DGND=$G_DGND params: MNTYMXDLY=0 IO_LEVEL=0
Ulog LOGICEXP(5,3) DPWR DGND
+ a1_i a0_i b1_i b0_i c_i s1 s0 c
+ D0_GATE IO_STD
+ LOGIC:
+ p0 = { a0_i ^ b0_i }
+ p1 = { a1_i ^ b1_i }
+ k = { (a0_i & b0_i) | (p0 & c_i) }
+ s0 = { p0 ^ c_i }
+ s1 = { p1 ^ k }
+ c = { (a1_i & b1_i) | (p1 & k) }
Udly PINDLY(3,0,5) DPWR DGND
+ s1 s0 c  a1_i a0_i b1_i b0_i c_i  s1_o s0_o c_o
+ IO_STD
+ BOOLEAN:
+ carry = { CHANGED(c_i, 0) }
+ PINDLY:
+ s1_o s0_o = {
+   CASE(
+     carry & TRN_LH, DELAY(-1, 6ns, 9ns),
+     carry & TRN_HL, DELAY(-1, 6ns, 9ns),
+     DELAY(-1, 6ns, 9ns)
+   )
+ }
+ c_o = {
+   CASE(
+     carry, DELAY(-1, 6ns, 9ns),
+     DELAY(-1, 6ns, 9ns)
+   )
+ }
.model D0_GATE UGATE()
.model IO_STD UIO()
.ends
.subckt buf3 a_i oe_i y_o optional: DPWR=$G_DPWR DGND=$G_DGND
Udly PINDLY(1,1,0) DPWR DGND
+ a_i oe_i y_o IO_STD
+ TRISTATE:
+ ENABLE LO = oe_i
+ y_o = {
+   CASE(
+     TRN_LH, DELAY(-1, 5ns, 9ns),
+     TRN_HL, DELAY(-1, 5ns, 9ns),
+     TRN_$Z, DELAY(-1, 5ns, 9ns),
+     DELAY(-1, 5ns, 9ns)
+   )
+ }
.model IO_STD UIO()
.ends
.subckt dec2 g_i b_i a_i y0_o y1_o y2_o y3_o optional: DPWR=$G_DPWR DGND=$G_DGND
Ulog LOGICEXP(3,4) DPWR DGND
+ g_i b_i a_i y0_o y1_o y2_o y3_o
+ TG IO_STD
+ LOGIC:
+ on = { ~g_i }
+ y0_o = { ~(on & ~b_i & ~a_i) }
+ y1_o = { ~(on & ~b_i & a_i) }
+ y2_o = { ~(on & b_i & ~a_i) }
+ y3_o = { ~(on & b_i & a_i) }
.model TG UGATE(TPLHTY=4ns TPHLTY=7ns)
.model IO_STD UIO()
.ends
.subckt cnt2 clk_i clr_i load_i a_i b_i qa_o qb_o optional: DPWR=$G_DPWR DGND=$G_DGND
Ulog LOGICEXP(7,7) DPWR DGND
+ clk_i clr_i load_i a_i b_i qa qb
+ clk clr load a b da db
+ D0_GATE IO_STD
+ LOGIC:
+ clk = { clk_i }
+ clr = { clr_i }
+ load = { load_i }
+ a = { a_i }
+ b = { b_i }
+ da = { (~load_i & a_i) | (load_i & ~qa) }
+ db = { (~load_i & b_i) | (load_i & (qb ^ qa)) }
Uff DFF(2) DPWR DGND $D_HI clr clk da db qa qb $D_NC $D_NC D0_EFF IO_STD
Udly PINDLY(2,0,2) DPWR DGND
+ qa qb clk clr qa_o qb_o
+ IO_STD
+ BOOLEAN:
+ edge = { CHANGED_LH(clk, 0) }
+ PINDLY:
+ qa_o qb_o = {
+   CASE(
+     edge & TRN_LH, DELAY(-1, 13ns, 24ns),
+     edge & TRN_HL, DELAY(-1, 13ns, 24ns),
+     DELAY(-1, 13ns, 28ns)
+   )
+ }
Ucon CONSTRAINT(5) DPWR DGND clk clr load a b IO_STD
+ WIDTH: NODE = clk MIN_LO = 5ns MIN_HI = 5ns
.model D0_GATE UGATE()
.model D0_EFF UEFF()
.model IO_STD UIO()
.ends
";

/// The inputs of these parts, one level for each 40 ns, and `ck` 20 ns later.
const INPUTS: [(&str, &str); 15] = [
    ("c", "010101010101010101010101010101010"),
    ("b0", "001100110011001100110011001100110"),
    ("b1", "000011110000111100001111000011110"),
    ("a0", "000000001111111100000000111111110"),
    ("a1", "000000000000000011111111111111110"),
    ("d", "010110000110011001001100111011000"),
    ("oe", "110101101111100110001111000101101"),
    ("g", "110100010010110010110111010101101"),
    ("sb", "101010101110101000000001010011010"),
    ("sa", "011100110101000110001101010101101"),
    ("ld", "001111101111010010100111100000101"),
    ("da", "100001110000110010011001101101100"),
    ("db", "011110011100100011110001001100111"),
    ("ck", "010101010101010101010101010101010"),
    ("cl", "011111111111111111111011111111111"),
];

/// What `eprint` of ngspice 47 shows for them.
const NGSPICE: [(&str, &str); 10] = [
    ("s1", "0 1260:1 2860:0 3660:1 5260:0 6460:1 7660:0 9260:1 10060:0 11660:1 12860:0"),
    (
        "s0",
        "0 460:1 1260:0 2060:1 2860:0 3260:1 3660:0 4460:1 5260:0 6060:1 6460:0 6860:1 7660:0 8460:1 9260:0 9660:1 10060:0 10860:1 11660:0 12460:1 12860:0",
    ),
    ("co", "0 2860:1 3260:0 5260:1 6460:0 7660:1 9660:0 10060:1 12860:0"),
    (
        "y",
        "X 850:0 1250:X 1650:1 2050:X 2850:0 3250:X 5250:1 6050:X 6850:1 7250:0 8050:X 9650:1 10850:X 11250:1 11650:X 12450:0 12850:X",
    ),
    ("n0", "1 2070:0 2440:1 6870:0 7240:1 9670:0 10040:1 10470:0 10840:1"),
    ("n1", "1 4470:0 4840:1 6070:0 6440:1 8070:0 8440:1"),
    ("n2", "1 1670:0 2040:1 3270:0 3640:1 5670:0 6040:1 11270:0 11640:1 12470:0 12840:1"),
    ("n3", "1 870:0 1240:1 2470:0 2840:1 3670:0 4040:1"),
    (
        "qa",
        "0 1530:1 2330:0 3130:1 3930:0 4730:1 5530:0 7930:1 8530:0 9530:1 10330:0 11130:1 12730:0",
    ),
    ("qb", "0 730:1 2330:0 3130:1 3930:0 5530:1 6330:0 7130:1 8530:0 11130:1 11930:0 12730:1"),
];

#[test]
fn parts_do_what_ngspice_does() {
    let mut deck = format!("{MODELS}.options dialect=pspice diginitstate=0\n{SHARED}");
    for (name, levels) in INPUTS {
        let offset = if name == "ck" { 20 } else { 0 };
        deck += &format!("U{name} STIM(1,1) {SUPPLY} {name} io");
        for (index, level) in levels.char_indices() {
            deck += &format!(" {}n {level}", 40 * index + if index > 0 { offset } else { 0 });
        }
        deck += "\n";
    }
    let table = run(&format!(
        "{deck}X1 a1 a0 b1 b0 c s1 s0 co add2\nX2 d oe y buf3\nX3 g sb sa n0 n1 n2 n3 dec2\n\
         X4 ck cl ld da db qa qb cnt2\n.tran 0.5n 1320n"
    ));
    for (node, expected) in NGSPICE {
        assert_eq!(history(&table, &format!("v({node})")), expected, "{node}");
    }
}
