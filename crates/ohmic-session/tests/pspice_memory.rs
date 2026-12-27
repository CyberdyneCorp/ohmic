//! Memories and logic arrays of `PSpice`, checked against results worked out by
//! hand from the *PSpice Reference Guide* of 31 May 2000 and against simple
//! models in the tests.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod digital;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use digital::{NS, column, history, load, run, simulate};
use ohmic_base::CancelToken;
use ohmic_circuit::{LoadContext, NetlistFiles};
use ohmic_results::Table;
use ohmic_session::{BatchSettings, Session};

const MODELS: &str = ".model io uio()\n\
    .model rom urom(tpadhty=10n tpadlty=12n tpedhty=5n tpedlty=6n tpedhzty=3n tpedlzty=4n)\n\
    .model ram uram(tpadhty=10n tpadlty=12n tperdhty=5n tperdlty=6n tperdhzty=3n tperdlzty=4n)\n\
    .model pld upld(tplhty=2n tphlty=3n)\n\
    .model t ugate(tplhty=2n tphlty=3n)\n";

/// Files in memory.
#[derive(Debug)]
struct Files(HashMap<PathBuf, String>);

impl NetlistFiles for Files {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let known = self.0.contains_key(path);
        known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        Ok(self.0[identity].clone().into_bytes())
    }
}

/// Runs a netlist beside files. Returns the messages about it, too.
fn run_beside(files: &[(&str, &str)], body: &str) -> (Option<Table>, Vec<String>) {
    let files = files.iter().map(|(name, text)| (PathBuf::from(name), (*text).to_owned()));
    let context = LoadContext { files: Arc::new(Files(files.collect())), ..LoadContext::default() };
    let text = format!("memory\n.options dialect=pspice\n{MODELS}{body}\n.end\n");
    let (session, loaded) = Session::parse_in("deck.cir".into(), text, &[], context);
    let messages = loaded.diagnostics.iter().map(|found| found.message.clone()).collect();
    (session.map(|session| simulate(&session)), messages)
}

/// What the analysis reports.
fn warnings(session: &Session) -> Vec<String> {
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.warnings.iter().map(ToString::to_string).collect()
}

/// A device that plays `rows` of levels, one every `step` nanoseconds.
fn stimulus(nodes: &[String], step: usize, rows: &[String]) -> String {
    let width = nodes.len();
    let mut deck = format!("Ustim STIM({width}, {}) $G_DPWR $G_DGND", "1".repeat(width));
    for part in nodes.chunks(10) {
        let _ = write!(deck, "\n+ {}", part.join(" "));
    }
    deck += " io";
    for (index, row) in rows.iter().enumerate() {
        let _ = write!(deck, "\n+ {}n {row}", index * step);
    }
    deck + "\n"
}

fn names(name: &str, count: usize) -> Vec<String> {
    (0..count).rev().map(|index| format!("{name}{index}")).collect()
}

/// The levels of some nodes at a time in nanoseconds, with `X` for one that is
/// not known.
fn levels(table: &Table, nodes: &[String], time: f64) -> String {
    let times = column(table, "time");
    let last = times.partition_point(|&at| at <= time * NS) - 1;
    let letter = |name: &String| match column(table, &format!("v({name})"))[last] {
        0.0 => '0',
        1.0 => '1',
        _ => 'X',
    };
    nodes.iter().map(letter).collect()
}

/// Numbers that look random, by the generator of Marsaglia with 64 bits.
struct Random(u64);

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % below
    }
}

/// The multiplier of the guide, for a few products.
#[test]
fn a_rom_multiplies() {
    let mut data = String::new();
    for a in 0..16 {
        data += "\n+ ";
        (0..16).for_each(|b| data += &format!(" {:02X}", a * b));
    }
    let table = run(&format!(
        "{MODELS}UMULTIPLY ROM(8, 8) $G_DPWR $G_DGND ENABLE AIN3 AIN2 AIN1 AIN0 BIN3 BIN2 BIN1 \
         BIN0 OUT7 OUT6 OUT5 OUT4 OUT3 OUT2 OUT1 OUT0 rom io DATA=X$ ; the data\n\
         * B input value{data}$\n\
         U1 STIM(9, 144) $G_DPWR $G_DGND ENABLE AIN3 AIN2 AIN1 AIN0 BIN3 BIN2 BIN1 BIN0 io \
         0 1FF 100n 1D7 200n 133 300n 10F\n\
         .tran 10n 400n"
    ));
    let outputs = names("out", 8);
    for (time, product) in [(90.0, 15 * 15), (190.0, 13 * 7), (290.0, 9), (390.0, 0)] {
        assert_eq!(levels(&table, &outputs, time), format!("{product:08b}"), "{time}");
    }
}

/// Changes of the address have other delays than those of the enable input. An
/// output that is off shows as unknown.
#[test]
fn a_rom_waits_for_its_delays() {
    let deck = |choice| {
        format!(
            "{MODELS}U1 ROM(1, 2) $G_DPWR $G_DGND en a y1 y0 rom io DATA=B$ 01 10 $ {choice}\n\
             U2 STIM(2, 11) $G_DPWR $G_DGND en a io 0 10 100n 11 200n 01 300n 11 400n 1X 500n 10\n\
             .tran 10n 600n"
        )
    };
    let table = run(&deck(""));
    assert_eq!(history(&table, "v(y1)"), "0 1100:1 2030:X 3050:1 4120:X 5120:0");
    assert_eq!(history(&table, "v(y0)"), "1 1120:0 2040:X 3060:0 4100:X 5100:1");
    // The shortest delays are 0.4 of the typical ones.
    let table = run(&deck("MNTYMXDLY=1"));
    assert_eq!(history(&table, "v(y1)"), "0 1040:1 2012:X 3020:1 4048:X 5048:0");
}

/// Read enable, write enable, address, data. The guide: the new value is sent to
/// the outputs on the falling edge of write enable.
#[test]
fn a_ram_reads_what_was_written() {
    let table = run(&format!(
        "{MODELS}U1 RAM(1, 1) $G_DPWR $G_DGND re we a d q ram io\n\
         U2 STIM(4, 1111) $G_DPWR $G_DGND re we a d io 0 1001 100n 1101 200n 1001 300n 1010\n\
         + 400n 1110 500n 1010 600n 1000 700n 0000 800n 1000\n\
         .tran 10n 900n"
    ));
    // One is written to the first word and zero to the second one.
    assert_eq!(history(&table, "v(q)"), "X 2100:1 3120:X 5120:0 6100:1 7030:X 8050:1");
}

#[test]
fn a_ram_can_start_with_data() {
    let table = run(&format!(
        "{MODELS}U1 RAM(2, 3) $G_DPWR $G_DGND $D_HI $D_LO a1 a0 $D_LO $D_LO $D_LO q2 q1 q0 ram io \
         DATA=O$ 5 0 2 7 $\n\
         U2 STIM(2, 11) $G_DPWR $G_DGND a1 a0 io 0 00 100n 01 200n 10 300n 11\n\
         .tran 10n 400n"
    ));
    let word = |time| levels(&table, &names("q", 3), time);
    assert_eq!([90.0, 190.0, 290.0, 390.0].map(word), ["101", "000", "010", "111"]);
}

/// Setup 5 ns, hold 4 ns, at least 50 ns high and 30 ns low.
#[test]
fn a_ram_reports_what_is_too_short() {
    let messages = |rows: &str| {
        let (session, found) = load(&format!(
            "{MODELS}.model tight uram(tsuaewty=5n tsudewty=5n thaewty=4n thdewty=4n twewhty=50n \
             twewlty=30n)\n\
             U1 RAM(1, 1) $G_DPWR $G_DGND $D_LO we a d q tight io\n\
             U2 STIM(3, 111) $G_DPWR $G_DGND we a d io {rows}\n\
             .tran 10n 300n"
        ));
        assert!(found.is_empty(), "{found:?}");
        warnings(&session)
    };
    let clean = messages("0 000 90n 001 100n 101 160n 001 170n 010 200n 110 260n 010");
    assert!(clean.is_empty(), "{clean:?}");
    for (rows, expected) in [
        ("0 000 97n 001 100n 101 160n 001", "setup time"),
        ("0 000 97n 010 100n 110 160n 010", "setup time"),
        ("0 000 100n 100 160n 000 162n 010", "hold time"),
        ("0 000 100n 100 160n 000 162n 001", "hold time"),
        ("0 000 100n 100 120n 101 160n 001", "changed while `we` was high"),
        ("0 000 100n 100 140n 000", "`we`"),
        ("0 000 100n 100 160n 000 180n 100 240n 000", "`we`"),
    ] {
        let found = messages(rows);
        assert_eq!(found.len(), 1, "{rows}: {found:?}");
        assert!(found[0].contains(expected), "{rows}: {found:?}");
    }
}

/// Random words of a `ROM` at random addresses, some with unknown lines.
#[test]
fn a_rom_agrees_with_a_table() {
    const LINES: usize = 6;
    const WIDTH: usize = 5;
    let mut random = Random(7);
    let words: Vec<usize> = (0..1 << LINES).map(|_| random.next(1 << WIDTH)).collect();
    let data: String = words.iter().map(|word| format!("{word:0WIDTH$b} ")).collect();
    let data = data
        .split(' ')
        .collect::<Vec<_>>()
        .chunks(10)
        .map(|part| part.join(" "))
        .fold(String::new(), |all, part| all + "\n+ " + &part);
    let mut rows = Vec::new();
    for _ in 0..200 {
        let line = |_| match random.next(12) {
            0 => 'X',
            other => ['0', '1'][other % 2],
        };
        rows.push((0..LINES).map(line).collect::<String>());
    }
    let (inputs, outputs) = (names("a", LINES), names("q", WIDTH));
    let table = run(&format!(
        "{MODELS}{}U1 ROM({LINES}, {WIDTH}) $G_DPWR $G_DGND $D_HI {} {} rom io DATA=B$ {data} $\n\
         .tran 100n {}n",
        stimulus(&inputs, 100, &rows),
        inputs.join(" "),
        outputs.join(" "),
        100 * rows.len(),
    ));
    for (index, row) in rows.iter().enumerate() {
        let fits = |address: usize| {
            let text = format!("{address:0LINES$b}");
            text.chars().zip(row.chars()).all(|(own, line)| line == 'X' || line == own)
        };
        let possible: Vec<String> = (0..1 << LINES)
            .filter(|address| fits(*address))
            .map(|address| format!("{:0WIDTH$b}", words[address]))
            .collect();
        let bit = |place: usize| {
            let mut bits = possible.iter().map(|word| word.as_bytes()[place]);
            let first = bits.next().unwrap();
            if bits.all(|bit| bit == first) { char::from(first) } else { 'X' }
        };
        let expected: String = (0..WIDTH).map(bit).collect();
        let found = levels(&table, &outputs, 100.0 * index as f64 + 90.0);
        assert_eq!(found, expected, "row {index}, address {row}");
    }
}

/// Random writes and reads, compared with a map in the test and with a `d_ram`
/// that sees the same signals.
#[test]
fn a_ram_agrees_with_a_map_and_with_d_ram() {
    const LINES: usize = 4;
    const WIDTH: usize = 3;
    let mut random = Random(11);
    let mut words = vec!["X".repeat(WIDTH); 1 << LINES];
    let (mut rows, mut expected) = (Vec::new(), Vec::new());
    for _ in 0..300 {
        let (address, value) = (random.next(1 << LINES), random.next(1 << WIDTH));
        let (address_bits, bits) = (format!("{address:0LINES$b}"), format!("{value:0WIDTH$b}"));
        let writes = random.next(2) == 1;
        // The lines settle before the write enable rises and stay after it falls.
        for enable in [0, usize::from(writes), 0] {
            rows.push(format!("{enable}{address_bits}{bits}"));
        }
        if writes {
            words[address] = bits;
        }
        expected.push(words[address].clone());
    }
    let (address, data) = (names("a", LINES), names("d", WIDTH));
    let (own, other) = (names("q", WIDTH), names("r", WIDTH));
    let inputs: Vec<String> =
        [vec!["we".to_owned()], address.clone(), data.clone()].into_iter().flatten().collect();
    let table = run(&format!(
        "{MODELS}{}U1 RAM({LINES}, {WIDTH}) $G_DPWR $G_DGND $D_HI we {} {} {} ram io\n\
         A1 [{}] [{}] [{}] we [$D_HI] other\n.model other d_ram(select_value=1 ic=2 read_delay=1n)\n\
         .tran 1u {}n",
        stimulus(&inputs, 50, &rows),
        address.join(" "),
        data.join(" "),
        own.join(" "),
        data.join(" "),
        other.join(" "),
        address.join(" "),
        50 * rows.len(),
    ));
    for (index, expected) in expected.iter().enumerate() {
        // After the last of the three rows.
        let time = 50.0 * (3 * index + 3) as f64 - 5.0;
        assert_eq!(levels(&table, &own, time), *expected, "access {index}");
        if expected != "XXX" {
            assert_eq!(levels(&table, &other, time), *expected, "access {index} of d_ram");
        }
    }
}

/// The decoder of the guide, and a gate with some of the inputs.
#[test]
fn an_array_decodes() {
    let table = run(&format!(
        "{MODELS}UDECODE PLANDC(3, 8) $G_DPWR $G_DGND IN1 IN2 IN3 OUT0 OUT1 OUT2 OUT3 OUT4 OUT5 \
         OUT6 OUT7 pld io DATA=B$ ; the programming data\n\
         * IN1 IN2 IN3\n+ 01 01 01 ; OUT0\n+ 01 01 10\n+ 01 10 01\n+ 01 10 10\n+ 10 01 01\n\
         + 10 01 10\n+ 10 10 01\n+ 10 10 10 $ ; OUT7\n\
         U1 STIM(3, 3) $G_DPWR $G_DGND IN1 IN2 IN3 io 0 0 100n 1 200n 2 300n 3 400n 4 500n 5 \
         600n 6 700n 7\n\
         U2 PLANDC(3, 1) $G_DPWR $G_DGND IN1 IN2 IN3 y pld io DATA=B$ 01 10 00 $\n\
         .tran 10n 800n"
    ));
    for number in 0..8 {
        let outputs: Vec<String> = (0..8).map(|index| format!("out{index}")).collect();
        let expected: String =
            (0..8).map(|index| if index == number { '1' } else { '0' }).collect();
        assert_eq!(levels(&table, &outputs, 100.0 * number as f64 + 90.0), expected);
    }
    assert_eq!(history(&table, "v(y)"), "0 2020:1 4030:0");
}

/// All types with random connections and inputs, against the same gates one by one.
#[test]
fn arrays_agree_with_gates() {
    const INPUTS: usize = 4;
    let mut random = Random(3);
    let inputs = names("a", INPUTS);
    let row = |random: &mut Random| {
        (0..INPUTS).map(|_| ['0', '1', '0', '1', 'X'][random.next(5)]).collect::<String>()
    };
    let rows: Vec<String> = (0..60).map(|_| row(&mut random)).collect();
    let mut deck = format!("{MODELS}{}", stimulus(&inputs, 20, &rows));
    for input in &inputs {
        let _ = writeln!(deck, "Un{input} INV $G_DPWR $G_DGND {input} n{input} fast io");
    }
    deck += ".model fast ugate()\n";
    let mut pairs = Vec::new();
    for gate in ["and", "or", "xor", "nand", "nor", "nxor"] {
        for complement in ["", "c"] {
            let columns: Vec<String> = inputs
                .iter()
                .flat_map(|input| [input.clone(), format!("n{input}")])
                .step_by(if complement.is_empty() { 2 } else { 1 })
                .collect();
            let name = format!("{gate}{complement}");
            let mut data = String::new();
            for output in 0..2 {
                let mut used: Vec<bool> = columns.iter().map(|_| random.next(2) == 1).collect();
                // The gates need two inputs, and the last two are never complements.
                let last = columns.len() - 1;
                (used[0], used[last]) = (true, true);
                let connected = columns.iter().zip(&used).filter(|(_, used)| **used);
                let nodes: Vec<&str> = connected.map(|(node, _)| node.as_str()).collect();
                data.extend(used.iter().map(|used| if *used { '1' } else { '0' }));
                let wide = gate.replace("nxor", "xor");
                if wide == "xor" {
                    // An exclusive or has two inputs, so there is a chain of them.
                    let mut before = nodes[0].to_owned();
                    for (place, node) in nodes[1..].iter().enumerate() {
                        let is_last = place + 2 == nodes.len();
                        let kind = if is_last { gate } else { "xor" };
                        let next = if is_last {
                            format!("g_{name}{output}")
                        } else {
                            format!("h_{name}{output}_{place}")
                        };
                        let _ = writeln!(
                            deck,
                            "U{next} {kind} $G_DPWR $G_DGND {before} {node} {next} fast io"
                        );
                        before = next;
                    }
                } else {
                    let _ = writeln!(
                        deck,
                        "Ug_{name}{output} {gate}({}) $G_DPWR $G_DGND {} g_{name}{output} fast io",
                        nodes.len(),
                        nodes.join(" ")
                    );
                }
                pairs.push((format!("p_{name}{output}"), format!("g_{name}{output}")));
            }
            let _ = writeln!(
                deck,
                "Up_{name} PL{gate}{complement}({INPUTS}, 2) $G_DPWR $G_DGND {} p_{name}0 \
                 p_{name}1 pld io DATA=B$ {data} $",
                inputs.join(" ")
            );
        }
    }
    let table = run(&format!("{deck}.tran 100n {}n", 20 * rows.len()));
    for (array, gate) in pairs {
        for (index, row) in rows.iter().enumerate() {
            let time = 20.0 * index as f64 + 19.0;
            let [array, gate] =
                [&array, &gate].map(|name| levels(&table, std::slice::from_ref(name), time));
            assert_eq!(array, gate, "row {index}, {row}");
        }
    }
}

/// Every word of four inputs through arrays with three gates each. The levels were
/// recorded with ngspice 47, where `d_and` and the like with the same inputs, some
/// inverted, stand for the arrays.
#[test]
fn arrays_agree_with_ngspice() {
    const NGSPICE: [(&str, [&str; 3]); 6] = [
        ("PLANDC", ["0000000011110000", "0100010000000000", "0000000000000010"]),
        ("PLNANDC", ["1111111100001111", "1011101111111111", "1111111111111101"]),
        ("PLORC", ["1111000011111111", "1111111111011101", "1011111111111111"]),
        ("PLNORC", ["0000111100000000", "0000000000100010", "0100000000000000"]),
        ("PLXORC", ["1111000000001111", "0110011010011001", "1001011001101001"]),
        ("PLNXORC", ["0000111111110000", "1001100101100110", "0110100110010110"]),
    ];
    let words: Vec<String> = (0..16).map(|word| format!("{word:04b}")).collect();
    let mut deck = format!("{MODELS}{}", stimulus(&names("a", 4), 20, &words));
    for (kind, _) in NGSPICE {
        let _ = writeln!(
            deck,
            "U{kind} {kind}(4, 3) $G_DPWR $G_DGND a3 a2 a1 a0 {kind}0 {kind}1 {kind}2 pld io\n\
             + DATA=B$ 10010000 01000110 10101001 $"
        );
    }
    let table = run(&format!("{deck}.tran 100n 320n"));
    for (kind, outputs) in NGSPICE {
        for (output, expected) in outputs.iter().enumerate() {
            let node = [format!("{}{output}", kind.to_lowercase())];
            let found: String =
                (0..16).map(|word| levels(&table, &node, f64::from(word) * 20.0 + 15.0)).collect();
            assert_eq!(found, *expected, "{kind} {output}");
        }
    }
}

/// With nothing connected a gate has the value of no inputs.
#[test]
fn an_array_can_be_empty() {
    let (session, messages) = load(&format!(
        "{MODELS}U1 PLAND(1, 2) $G_DPWR $G_DGND $D_X y1 y0 pld io DATA=B$ 0 $\n\
         U2 PLNOR(1, 1) $G_DPWR $G_DGND $D_X z pld io\n.tran 1n 10n"
    ));
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages[0].contains("data for 1 of 2 bits; the rest is not connected"));
    assert!(messages[1].contains("no input is connected"));
    let table = simulate(&session);
    assert_eq!(["v(y1)", "v(y0)", "v(z)"].map(|name| history(&table, name)), ["1", "1", "1"]);
}

#[test]
fn a_file_fills_a_memory() {
    // The names of files keep their case, or fit without it.
    let hex = ":020000000FF0FF\n:0100020055A8\n:00000001FF\n";
    let deck = |data: &str| {
        format!(
            "U1 ROM(2, 8) $G_DPWR $G_DGND $D_HI a1 a0 q7 q6 q5 q4 q3 q2 q1 q0 rom io {data}\n\
             U2 STIM(2, 11) $G_DPWR $G_DGND a1 a0 io 0 00 100n 01 200n 10 300n 11\n.tran 10n 400n"
        )
    };
    let files = [("sub/Prog.HEX", hex)];
    let (table, messages) = run_beside(&files, &deck("FILE=\"sub\\Prog.HEX\""));
    assert_eq!(messages, [""; 0]);
    let word = |time| levels(table.as_ref().unwrap(), &names("q", 8), time);
    assert_eq!(
        [90.0, 190.0, 290.0, 390.0].map(word),
        ["00001111", "11110000", "01010101", "XXXXXXXX"]
    );
    let (_, messages) = run_beside(&files, &deck("DATA=X$ 00 $ FILE=sub/Prog.HEX"));
    assert!(messages[0].contains("no effect") && messages.len() == 1, "{messages:?}");
    for (files, data, why) in [
        (&files[..], "FILE=other.hex", "cannot read `other.hex`"),
        (&[("p", ":00")], "FILE=p", "`p`: line 1: this record is too short"),
        (&files[..], "FILE=|name|", "between `|` is not supported"),
    ] {
        let (table, messages) = run_beside(files, &deck(data));
        assert!(table.is_none() && messages[0].contains(why), "{data}: {messages:?}");
    }
    let wide = "U1 ROM(1, 4) $G_DPWR $G_DGND $D_HI $D_LO a b c d rom io FILE=sub/Prog.HEX";
    assert!(run_beside(&files, wide).1[0].contains("words of 4 bits"));
}

/// A zero is a fuse that connects. The fuses of the second output come first.
#[test]
fn a_fuse_map_programs_an_array() {
    let map = "\u{2}Example*QF9*F1*L0001 10 01*L0005 1010*\u{3}";
    let (table, messages) = run_beside(
        &[("a.jed", map)],
        "U1 PLANDC(2, 2) $G_DPWR $G_DGND a b y1 y0 fuses io FILE=a.jed\n\
         .model fuses upld(offset=5 compoffset=6 inscale=2 outscale=-4)\n.tran 1n 10n",
    );
    assert!(table.is_none() && messages[0].contains("`outscale`"), "{messages:?}");
    // Fuses 1 to 4 are 1001, and 5 to 8 are 1010.
    let (table, messages) = run_beside(
        &[("a.jed", map)],
        "U1 PLANDC(2, 2) $G_DPWR $G_DGND a b y1 y0 fuses io FILE=a.jed\n\
         .model fuses upld(offset=1 compoffset=2 tplhty=2n tphlty=3n)\n\
         U2 STIM(2, 11) $G_DPWR $G_DGND a b io 0 00 100n 01 200n 10 300n 11\n.tran 1n 400n",
    );
    assert_eq!(messages, [""; 0]);
    let table = table.unwrap();
    // The first gate has the complement of a, and b; the second both complements.
    let word = |time| levels(&table, &["y1".to_owned(), "y0".to_owned()], time);
    assert_eq!([90.0, 190.0, 290.0, 390.0].map(word), ["01", "10", "00", "00"]);
    let (_, messages) = run_beside(
        &[("a.jed", map)],
        "U1 PLANDC(2, 2) $G_DPWR $G_DGND a b y1 y0 fuses io FILE=a.jed\n\
         .model fuses upld(offset=3)",
    );
    assert!(messages[0].contains("needs the fuse 9, but there are 9"), "{messages:?}");
}

/// The third example of the guide: two signals have the names of their nodes.
#[test]
fn a_file_plays_signals() {
    let file = "J K PRESET CLEAR CLOCK\n\n0 0 0 010\n10ns 0 0 111\n20ns 1 Z 011\n+5ns R X 110\n";
    let body = "U3 FSTIM(4) $G_DPWR $G_DGND\n+ CLK PRE J K\n+ io\n+ FILE = FLIPFLOP.STM\n\
                + SIGNAMES = CLOCK PRESET\n.tran 1n 40n";
    let (table, messages) = run_beside(&[("FLIPFLOP.STM", file)], body);
    assert_eq!(messages, [""; 0]);
    let table = table.unwrap();
    for (node, expected) in
        [("clk", "0 100:1 250:0"), ("pre", "0 100:1 200:0 250:1"), ("j", "0 200:1 250:X")]
    {
        assert_eq!(history(&table, &format!("v({node})")), expected, "{node}");
    }
    assert_eq!(history(&table, "v(k)"), "0 200:X");
    for (body, why) in [
        ("U1 FSTIM(1) p g a io", "needs `file=`"),
        ("U1 FSTIM(1) p g a io FILE=f.stm", "cannot read `f.stm`"),
        ("U1 FSTIM(1) p g a io FILE=FLIPFLOP.STM", "no signal `a`"),
        ("U1 FSTIM(1) p g a io FILE=FLIPFLOP.STM SIGNAMES=J K", "2 names of signals for 1"),
        ("U1 FSTIM(1) p g a io SIGNAMES=J FILE=FLIPFLOP.STM", "come last"),
        ("U1 FSTIM(2) p g a io FILE=FLIPFLOP.STM", "2 outputs"),
    ] {
        let (_, messages) = run_beside(&[("FLIPFLOP.STM", file)], body);
        assert!(messages[0].contains(why), "{body}: {messages:?}");
    }
}

#[test]
fn mistakes_in_data_are_reported() {
    for (data, why) in [
        ("DATA=B$ 01 02 $", "`2` is not a digit"),
        ("DATA=Q$ 01 $", "begin with `B$`, `O$` or `X$`"),
        ("DATA=B$ 01 10", "need a `$` at each end"),
        ("DATA=B$ 01 10 $1", "nothing can follow"),
        ("DATA=B$ 01 10 1 $", "more data than the 4 bits"),
        ("DATA=O$ 77 $", "more data than the 4 bits"),
        ("DATA=X$ {a} $", "consist of digits"),
        ("DAT=X$ F $", "no parameter `dat`"),
    ] {
        let deck = format!("U1 ROM(1, 2) $G_DPWR $G_DGND $D_HI $D_LO q1 q0 rom io {data}");
        let (_, messages) = run_beside(&[], &deck);
        assert!(messages[0].contains(why), "{data}: {messages:?}");
    }
    let (_, messages) = run_beside(&[], "U1 INV $G_DPWR $G_DGND $D_HI y t io DATA=B$ 1 $");
    assert!(messages[0].contains("no parameter `data`"), "{messages:?}");
    let (_, messages) =
        run_beside(&[], "U1 ROM(1, 2) $G_DPWR $G_DGND $D_HI $D_LO q1 q0 rom io DATA=O$ 74 $\n.op");
    assert_eq!(messages, [""; 0]);
}

/// Four memories of `XSPICE` fill the room for all of them.
#[test]
fn all_memories_share_their_room() {
    let address = "$D_LO ".repeat(24);
    let memories: String = (0..4)
        .map(|index| format!("A{index} [$D_LO] [q{index}] [{address}] $D_LO [$D_LO] big\n"))
        .collect();
    let deck = |more: &str| run_beside(&[], &format!("{memories}.model big d_ram\n{more}\n.op")).1;
    let messages = deck("U1 PLOR(1, 1) $G_DPWR $G_DGND $D_HI y pld io DATA=B$ 1 $");
    assert!(messages[0].contains("all memories and logic arrays together"), "{messages:?}");
    let messages = deck("U1 INV $G_DPWR $G_DGND $D_HI y t io");
    assert_eq!(messages, [""; 0]);
}
