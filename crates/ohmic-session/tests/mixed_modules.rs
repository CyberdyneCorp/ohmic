//! Modules with analog and digital parts in a netlist. The numbers follow by hand, from the
//! same circuit without such modules, or from Icarus Verilog.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]
#![allow(clippy::float_cmp, reason = "events have exact times")]

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, Diagnostic};
use ohmic_results::Table;
use ohmic_session::{
    AnalysisOutcome, BatchSettings, LoadContext, Loaded, NetlistFiles, PointOutcome, Session,
};

const PARTS: &str = include_str!("verilog/parts.vams");
const CONVERTER: &str = include_str!("../../../examples/mixed_converter.vams");
const CONVERTER_DECK: &str = include_str!("../../../examples/mixed_converter.cir");
const HEAD: &str = "`include \"disciplines.vams\"\n`timescale 1ns/1ps\n";

/// Files in memory.
#[derive(Debug)]
struct Memory(BTreeMap<PathBuf, String>);

impl NetlistFiles for Memory {
    fn locate(&self, path: &Path) -> io::Result<PathBuf> {
        let is_known = self.0.contains_key(path);
        is_known.then(|| path.to_owned()).ok_or_else(|| io::Error::from(ErrorKind::NotFound))
    }

    fn read(&self, identity: &Path) -> io::Result<Vec<u8>> {
        Ok(self.0[identity].clone().into_bytes())
    }
}

fn load(own: &str, text: String) -> (Option<Session>, Loaded) {
    let inverter = "`timescale 1ns/1ps\nmodule inv(input a, output y); assign #2 y = ~a; endmodule";
    let files = [
        ("parts.vams", PARTS.to_owned()),
        ("own.vams", format!("{HEAD}{own}")),
        ("mixed_converter.vams", CONVERTER.to_owned()),
        // The input of the comparator takes one part in 2500 from the capacitors.
        ("ideal.vams", CONVERTER.replace("c = 1f", "c = 0")),
        ("inv.v", inverter.to_owned()),
    ];
    let files = files.map(|(name, text)| (PathBuf::from(name), text));
    let context = LoadContext { files: Arc::new(Memory(files.into())), ..LoadContext::default() };
    Session::parse_in("deck.cir".into(), text, &[], context)
}

/// The message and place of every diagnostic.
fn problems_of(loaded: &Loaded) -> Vec<String> {
    let show = |found: &Diagnostic| {
        let source = &loaded.sources[found.span.source.0 as usize];
        let (line, column) = found.span.line_column(&source.text);
        format!("{} {}:{line}:{column}", found.message, source.path.display())
    };
    loaded.diagnostics.iter().map(show).collect()
}

/// What is wrong with a module `m` with the ports `a` and `d`.
fn problems(own: &str) -> Vec<String> {
    let deck = "test\n.hdl own.vams\nV1 a 0 1\nR1 d 0 1k\nN1 a d m\n.tran 1n 10n\n.end\n";
    problems_of(&load(own, deck.to_owned()).1)
}

fn points(own: &str, netlist: &str) -> Vec<PointOutcome> {
    let (session, loaded) = load(own, format!("test\n{netlist}\n.end\n"));
    let session = session.unwrap_or_else(|| panic!("{netlist}\n{:?}", problems_of(&loaded)));
    let cancel = CancelToken::default();
    session.run_all(&BatchSettings::new(&cancel)).unwrap()
}

/// Runs the only analysis of a netlist with one point, which may fail.
fn attempt(own: &str, netlist: &str) -> AnalysisOutcome {
    let mut point = points(own, netlist).remove(0);
    assert!(point.error.is_none(), "{:?}", point.error);
    point.analyses.remove(0)
}

fn run(own: &str, netlist: &str) -> AnalysisOutcome {
    let outcome = attempt(own, netlist);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome
}

/// The message of an analysis that fails.
fn failure(own: &str, netlist: &str) -> String {
    attempt(own, netlist).error.unwrap().to_string()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let names = || table.info.variables.iter().map(|variable| variable.name.as_str());
    let at = names().position(|known| known == name);
    let at = at.unwrap_or_else(|| panic!("no {name} in {:?}", names().collect::<Vec<_>>()));
    &table.columns[at]
}

fn last(outcome: &AnalysisOutcome, name: &str) -> f64 {
    *column(&outcome.tables[0], name).last().unwrap()
}

/// The value of a column at a time, on straight lines.
fn at(outcome: &AnalysisOutcome, name: &str, time: f64) -> f64 {
    let table = &outcome.tables[0];
    let (times, values) = (&table.columns[0], column(table, name));
    let after = times.partition_point(|known| *known < time).clamp(1, times.len() - 1);
    let share = (time - times[after - 1]) / (times[after] - times[after - 1]);
    values[after - 1] + (values[after] - values[after - 1]) * share
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    let is_close = (found - expected).abs() <= tolerance;
    assert!(is_close, "{found:e} is not {expected:e}");
}

const SAMPLER: &str = ".hdl parts.vams\nVin in 0 pwl(0 0 100n 1)\n\
    Vclk clk 0 pulse(0 5 10n 1p 1p 5n 10n)\n\
    N1 in clk out n3 n2 n1 n0 sampler gain=3\nR1 out 0 1k\n";

#[test]
fn each_half_reads_the_other_one_at_its_events() {
    let outcome = run("", &format!("{SAMPLER}.tran 1n 100n"));
    // At the edge at 10 n k the input is k / 10, and an odd count adds 0.1.
    for (index, held) in [(1, 0.4), (2, 0.6), (3, 1.0), (9, 2.8)] {
        let time = f64::from(index) * 10e-9 + 5e-9;
        assert_close(at(&outcome, "v(out)", time), held, 1e-4);
    }
    let expected = [
        "timer 12 12",
        "held 0.3000 seen 0.3000 count 3",
        "cross 50.000 0.500000",
        "timer 52 52",
        "timer 92 92",
    ];
    // The clock crosses its threshold half a picosecond after it begins to rise.
    let seen: Vec<String> =
        outcome.texts.iter().map(|text| text.replace("0.30001", "0.3000")).collect();
    assert_eq!(seen, expected);
}

#[test]
fn a_change_shows_as_a_corner_at_the_time_of_the_event() {
    let own = "module m(a, d); inout a; output d; electrical a; reg d; initial d = 0;\n\
        always @(cross(V(a) - 0.25, 1)) d = 1;\n\
        electrical s; analog V(s) <+ d ? 1.0 : 0.0; endmodule";
    let outcome = run(own, ".hdl own.vams\nVa a 0 pwl(0 0 1u 1)\nN1 a d m\n.tran 100n 1u");
    let table = &outcome.tables[0];
    let (times, values) = (&table.columns[0], column(table, "v(n1#s)"));
    let first = values.iter().position(|value| *value > 0.5).unwrap();
    // Rows for the change of the node `d`, a picosecond after the event, lie on a line between.
    assert!(values[first - 1] < 1e-3 && values[first] == 1.0);
    assert_close(times[first - 1], 250e-9, 2e-12);
    assert_close(times[first], 252e-9, 1e-9);
}

#[test]
fn steps_that_are_tried_again_leave_no_trace() {
    // A hard diode circuit repeats many steps. Every period has two crossings and one tick.
    let own = "module m(a, d); inout a; output d; electrical a; reg d; integer ups, ticks, both;\n\
        initial begin d = 0; ups = 0; both = 0; end\n\
        always @(cross(V(a), 1)) begin ups = ups + 1; d = ~d; end\n\
        analog begin @(timer(0, 1u)) ticks = ticks + 1;\n\
        @(posedge d or negedge d) both = both + 1; end\n\
        initial #99999.5 $display(\"%0d %0d %0d\", ups, ticks, both); endmodule";
    let own = own.replace("both = 0; ", "");
    let deck = ".hdl own.vams\nVa a 0 sin(0 5 1meg 0 0 -90)\nRa a b 10\nD1 b c dx\nD2 c b dx\n\
        L1 c 0 10u\nC1 c 0 1n\n.model dx d(is=1f cjo=10p tt=5n)\nN1 a d m\n.tran 0.1u 101u";
    let outcome = run(&own, deck);
    // The first edge of `d` leads from unknown to 0, at the operating point.
    assert_eq!(outcome.texts, ["100 100 101"]);
}

#[test]
fn hidden_pins_give_what_pins_of_a_netlist_give() {
    let mixed = run(
        "",
        ".hdl parts.vams\nVin in 0 pulse(0 5 10n 1p 1p 20n 40n)\nN1 in out ain k chain\n\
         Rl out 0 1meg\n.tran 1n 60n",
    );
    let plain = run(
        "",
        ".hdl inv.v\nVin in 0 pulse(0 5 10n 1p 1p 20n 40n)\nN1 in m inv\nN2 in k inv\nN3 k out inv\n\
         E1 ain 0 m 0 0.5\nR1 ain 0 1k\nC1 ain 0 1p\nR2 k 0 10k\nC2 k 0 1p\nRl out 0 1meg\n\
         .tran 1n 60n",
    );
    for time in [5e-9, 12.3e-9, 13e-9, 20e-9, 25e-9, 32.5e-9, 45e-9] {
        for name in ["v(ain)", "v(k)", "v(out)"] {
            assert_close(at(&mixed, name, time), at(&plain, name, time), 2e-3);
        }
    }
    // 50 ohms drive 10 kilohms.
    assert_close(at(&mixed, "v(k)", 5e-9), 5.0 * 10.0 / 10.05, 1e-3);
}

#[test]
fn vectors_and_generated_parts() {
    let outcome = run(
        "",
        ".hdl parts.vams\nV3 a3 0 5\nV2 a2 0 0\nV1 a1 0 5\nV0 a0 0 5\nN1 [a3 a2 a1 a0] y z ladder\n.op",
    );
    assert_close(last(&outcome, "v(y)"), 10.0, 1e-9);
    // Bits 0, 1 and 3 count 1, 2 and 4.
    assert_close(last(&outcome, "v(z)"), 7.0, 1e-9);
}

#[test]
fn instances_do_not_share_the_branch_between_two_nodes() {
    // The flow of the second instance is its own, and does not end the first one's potential.
    let own = "module s(p); inout p; electrical p; analog V(p) <+ 3; endmodule\n\
        module r(p); inout p; electrical p; analog I(p) <+ V(p) / 1k; endmodule\n\
        module m(a, d); inout a; output d; electrical a; reg d; initial d = 0;\n\
        s s1(a); r r1(a), r2(a); endmodule";
    let outcome = run(own, ".hdl own.vams\nN1 a d m\nR1 a 0 1k\n.op");
    assert_close(last(&outcome, "v(a)"), 3.0, 1e-9);
    assert_close(last(&outcome, "i(n1#flow(a))"), -9e-3, 1e-9);
}

/// Two dividers of 1 to 3 and 2 to 6 kilohms, the first one two levels down.
const NESTED: &str = "module low(a, b); inout a, b; electrical a, b, mid; electrical [1:0] part;
    parameter real r = 1k;
    analog begin
        I(a, mid) <+ V(a, mid) / r;
        I(mid, b) <+ V(mid, b) / (3 * r);
        V(part[0]) <+ 0.5 * V(mid);
        V(part[1]) <+ 0.25 * V(mid);
    end
endmodule
module middle(a); inout a; electrical a, g; ground g; low x(.a(a), .b(g)); endmodule
";

/// A probe with the name of a node inside adds no branch, so the voltages are those by hand.
#[test]
fn digital_code_reads_voltages_inside_of_other_modules() {
    let own = format!(
        "{NESTED}module m(a, o); inout a, o; electrical a, o;
            middle m1(a);
            low #(.r(2k)) m2(.a(a), .b(o));
            integer rises;
            initial begin
                rises = 0;
                #100 $display(\"%.6f %.6f %.6f %.6f %0d\", V(m1.x.mid), V(m1.x.part[1]),
                    V(m2.mid, m1.x.mid), V(m2.a), rises);
            end
            always @(cross(V(m1.x.mid) - 1.5, +1)) rises = rises + 1;
        endmodule"
    );
    let netlist = ".hdl own.vams\nV1 a 0 pwl(0 0 50n 4)\nN1 a o m\nV2 o 0 1\n.tran 1n 200n";
    let outcome = run(&own, netlist);
    // 3 V and 0.75 V, and 1 V + 3 V * 3 / 4 = 3.25 V in the other divider.
    assert_eq!(outcome.texts, ["3.000000 0.750000 0.250000 4.000000 1"]);
}

#[test]
fn digital_code_reads_voltages_in_arrays_of_modules_and_in_generated_blocks() {
    let own = format!(
        "{NESTED}module m(a); inout a; electrical a, g; ground g;
            parameter integer LAST = 1;
            low x[1:0](.a(a), .b(g));
            genvar i;
            generate for (i = 0; i < 2; i = i + 1) begin : s
                electrical own;
                analog V(own) <+ i + 1;
                low #(.r(1k * (i + 1))) x(.a(own), .b(g));
            end endgenerate
            initial #100 $display(\"%.3f %.3f %.3f %.3f\", V(x[0].mid), V(x[LAST].part[1]),
                V(s[LAST].own), V(s[LAST - 1].x.mid, s[1].x.mid));
        endmodule"
    );
    let outcome = run(&own, ".hdl own.vams\nV1 a 0 4\nN1 a m\n.tran 1n 200n");
    assert_eq!(outcome.texts, ["3.000 0.750 2.000 -0.750"]);
}

/// A flow would need the branch of the other module: one between the same two nodes here is a short circuit.
#[test]
fn other_names_inside_of_other_modules_are_errors() {
    let head = format!("{NESTED}module m(a); inout a; electrical a; real v; middle m1(a);\n");
    let line = 3 + head.lines().count();
    for (body, column) in [
        ("always #1 v = I(m1.x.a, m1.x.mid);", 17),
        ("always #1 v = V(m1.x.r);", 17),
        ("always #1 v = V(m1.x.nothing);", 17),
        ("analog I(a) <+ V(m1.x.mid);", 18),
    ] {
        let found = problems(&format!("{head}{body}\nendmodule"));
        let place = format!("own.vams:{line}:{column}");
        assert_eq!(found, [format!("a name inside of another module is not supported {place}")]);
    }
}

const RULES: &str = include_str!("verilog/rules.vams");

/// The rules without the lines that `load` adds.
fn rules() -> String {
    RULES.replacen(HEAD, "", 1)
}

#[test]
fn connect_modules_are_merged_or_split() {
    let deck = ".hdl own.vams\nVin in 0 pulse(0 5 10n 1p 1p 20n 40n)\nN1 in o1 o0 k m\n\
        Rl k 0 1meg\n.tran 1n 60n";
    // The load of one receiver or of two, beside 1 megohm, behind 1 kilohm.
    for (mode, count) in [("merged", 1.0), ("split", 2.0)] {
        let outcome = run(&rules().replace("a2d merged", &format!("a2d {mode}")), deck);
        let load = 1.0 / (count / 10e3 + 1e-6);
        assert_close(at(&outcome, "v(k)", 9e-9), 1.2 * load / (1e3 + load), 1e-6);
        assert_close(at(&outcome, "v(k)", 25e-9), 0.0, 1e-9);
        for bit in ["v(o0)", "v(o1)"] {
            assert_eq!((at(&outcome, bit, 9e-9), at(&outcome, bit, 25e-9)), (0.0, 1.0));
        }
    }
}

#[test]
fn rules_that_do_not_fit() {
    let rules = rules().replace("module m(in, out, k)", "module old(in, out, k)");
    let own = |rest: &str| {
        format!(
            "{}\nmodule m(a, d); inout a; output d; electrical a;\n{rest}\nendmodule",
            rules.trim_end()
        )
    };
    let both = "module both(p); inout p; wire p; assign p = 1; endmodule";
    let found = problems(&format!("{both}\n{}", own("reg d; initial d = 0; both b(a);")));
    let message = "no `connect` in the `connectrules` joins `logic` and `electrical` at `b.p` in both \
                   directions own.vams:3:13";
    assert_eq!(found, [message]);
    let missing = own("inv i(a, d);").replace("connect a2d", "connect a3d");
    assert_eq!(problems(&missing), ["there is no `connectmodule a3d` own.vams:22:13"]);
}

/// Rules are checked even if no place needs them.
#[test]
fn rules_that_are_wrong_and_not_in_use() {
    let rules =
        |line: &str| rules().replace("endconnectrules", &format!("{line}\nendconnectrules"));
    let cases = [
        ("connect a3d;", "there is no `connectmodule a3d`"),
        ("connect electrical, foo resolveto electrical;", "there is no discipline `foo`"),
        (
            "connect electrical, logic resolveto electrical;",
            "`resolveto` takes disciplines that are all continuous or all discrete",
        ),
    ];
    for (line, expected) in cases {
        let deck = "t\n.hdl own.vams\nN1 in o1 o0 k m\n.op\n.end\n";
        let found = problems_of(&load(&rules(line), deck.to_owned()).1);
        assert!(found.len() == 1 && found[0].starts_with(expected), "{line}: {found:?}");
    }
}

/// A rule for ports in both directions, one with other disciplines than its module, and one that
/// chooses the discipline of a net.
#[test]
fn rules_choose_by_direction_and_discipline() {
    let own = "\
discipline low domain discrete; enddiscipline
discipline high domain discrete; enddiscipline
discipline volts potential Voltage; flow Current; enddiscipline
connectmodule drive(d, a); input d; output a; logic d; electrical a;
    parameter real v = 5;
    analog V(a) <+ d ? v : 0;
endmodule
connectmodule pair(d, a); inout d; inout a; logic d; electrical a; reg d;
    parameter real r = 1k;
    initial d = V(a) > 1;
    analog I(a) <+ V(a) / r;
endmodule
connectrules rules;
    connect drive #(1) input low, output electrical;
    connect drive split #(.v(3)) input high, output electrical;
    connect pair;
    connect electrical, volts resolveto electrical;
endconnectrules
module one(output y); wire y; LOW y; assign y = 1; endmodule
module two(output y); wire y; high y; assign y = 1; endmodule
module both(inout p, output seen); wire p, seen; logic p; assign seen = p; endmodule
module r1(inout x); electrical x; analog I(x) <+ V(x) / 1k; endmodule
module r2(inout x); volts x; analog I(x) <+ V(x) / 1k; endmodule
module m(a, d, seen); inout a, d; output seen; electrical a, d; wire middle;
    one i1(.y(a)); two i2(.y(d));
    both i3(a, seen);
    r1 i4(middle); r2 i5(middle);
    analog I(a, middle) <+ V(a, middle) / 1k;
endmodule";
    let deck = ".hdl own.vams\nV1 a 0 0\nR1 d 0 1k\nN1 b d s m\nR2 b 0 1k\n.op";
    let outcome = run(&own.replace("LOW", "low"), deck);
    let volts = ["v(b)", "v(d)"].map(|name| last(&outcome, name));
    assert_eq!(volts, [1.0, 3.0]);
    // Two loads of 1 kilohm at one net, behind 1 kilohm.
    let wrong = own
        .replace("LOW", "low")
        .replace(", volts resolveto electrical", " volts resolveto exclude");
    let found = problems_of(&load(&wrong, format!("t\n{deck}\n.end\n")).1);
    assert!(found[0].contains("`electrical` and `volts` meet at `middle`"), "{found:?}");
    // A later rule for the same place gets a warning, unless it has the same module.
    let twice = |module: &str| {
        let rule = format!(
            "connect drive #(1) input low, output electrical;\n    connect {module} input low, output electrical;"
        );
        let again = "connectmodule again(d, a); input d; output a; logic d; electrical a;\n    analog V(a) <+ 0;\nendmodule\nconnectrules";
        let files = own
            .replace("LOW", "low")
            .replace("connect drive #(1) input low, output electrical;", &rule)
            .replacen("connectrules", again, 1);
        problems_of(&load(&files, format!("t\n{deck}\n.end\n")).1)
    };
    assert!(twice("drive").is_empty());
    let found = twice("again");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("the rules for `drive` and `again` both fit at `i1.y`"), "{found:?}");
    // Without a second rule that says something else, nothing is ambiguous.
    let right = own.replace("LOW", "low");
    let warnings = |rule: &str| {
        let more =
            format!("volts resolveto electrical;\n    connect electrical, volts resolveto {rule};");
        let files = right.replace("volts resolveto electrical;", &more);
        problems_of(&load(&files, format!("t\n{deck}\n.end\n")).1)
    };
    assert!(warnings("electrical").is_empty());
    let found = warnings("volts");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("several rules resolve `electrical` and `volts`"), "{found:?}");
    let none = own.replace("LOW", "logic");
    let found = problems_of(&load(&none, format!("t\n{deck}\n.end\n")).1);
    assert!(found[0].contains("joins `logic` and `electrical` at `i1.y`"), "{found:?}");
}

#[test]
fn a_variable_belongs_to_one_half() {
    let own = "module m(a, d); inout a; output d; electrical a; reg d; real x;\n\
        always @(posedge d) x = 1;\ninitial d = 0;\n\
        analog begin x = V(a); I(a) <+ x; end\nendmodule";
    let expected = [
        "`x` is set here in the digital half and elsewhere in the analog one own.vams:4:21",
        "`x` is set here in the analog half and elsewhere in the digital one own.vams:6:14",
    ];
    assert_eq!(problems(own), expected);
}

/// A test bench has no ports, and an ordinary module may have none either.
#[test]
fn a_module_without_ports_can_be_placed() {
    let bench = "module bench; electrical a; ground g; electrical g; reg d; real seen;
        analog begin V(a, g) <+ transition(d, 0, 1n); end
        initial begin d = 0; #100 d = 1; #100 seen = V(a, g);
            if (seen != 1) $error(\"%g\", seen); $warning(\"checked\"); $info(\"done\"); $finish; end
        endmodule";
    let found = run(bench, ".hdl own.vams\nN1 bench\n.tran 10n 1u");
    let texts: Vec<_> = found.warnings.iter().map(ToString::to_string).collect();
    assert!(texts.len() == 1 && texts[0].contains("checked"), "{texts:?}");
    assert_close(last(&found, "v(n1#a)"), 1.0, 1e-9);
    assert_eq!(*found.tables[0].columns[0].last().unwrap(), 200e-9);
    let found = run(&bench.replace("d = 1", "d = 0"), ".hdl own.vams\nN1 bench\n.tran 10n 1u");
    assert!(found.warnings[0].is_failure(), "{:?}", found.warnings);

    let analog = "module alone; electrical a; ground g; electrical g;
        analog V(a, g) <+ 2; endmodule";
    assert_eq!(last(&run(analog, ".hdl own.vams\n.model m alone\nN1 m\n.op"), "v(n1#a)"), 2.0);
    // Terminals of others may be left out, but not all of them.
    let open = analog.replace("alone;", "alone(b); inout b; electrical b;");
    let deck = |nodes: &str| {
        format!("test\n.hdl own.vams\n.model m alone\nR1 a 0 1k\nN1 {nodes} m\n.op\n.end\n")
    };
    // Both have a warning about the `timescale of the head.
    assert_eq!(problems_of(&load(&open, deck("a")).1).len(), 1);
    assert_eq!(problems_of(&load(&open, deck("")).1).len(), 2);
}

#[test]
fn wrong_modules_have_messages_with_a_place() {
    let head = "module m(a, d); inout a; output d; electrical a; reg d; initial d = 0;\n";
    let cases = [
        (
            "wreal w; analog w = 1;",
            "analog code sets `w`, and only a `real` or an `integer` can be set there own.vams:4:7",
        ),
        (
            "always #1 d = a;",
            "`a` is not a digital signal; `V(...)` reads an analog net own.vams:4:15",
        ),
        ("analog I(a) <+ V(d);", "`d` is a variable, but this must be a node own.vams:4:18"),
        (
            "analog d = 1;",
            "`d` belongs to the digital half, and analog code cannot set it own.vams:4:8",
        ),
        (
            "reg q; analog q = 1;",
            "analog code sets `q`, and only a `real` or an `integer` can be set there own.vams:4:5",
        ),
        (
            "reg [3:0] c; analog I(a) <+ 2'b0x;",
            "bits that are `x` or `z` can only be compared with `===` or `!==` here own.vams:4:29",
        ),
        (
            "reg [3:0] c; analog I(a) <+ 1 + c === 3;",
            "an operand of `===` or `!==` that is calculated needs parentheses here own.vams:4:33",
        ),
        (
            "reg c; analog I(a) <+ !c === 1;",
            "an operand of `===` or `!==` that is calculated needs parentheses here own.vams:4:24",
        ),
        ("other o(a);", "there is no module `other` in this file own.vams:4:1"),
        (
            "electrical [1:0] v; analog I(v) <+ 1;",
            "`v` is a vector; analog code uses one element of it own.vams:4:30",
        ),
        (
            "parameter real g = 3 from (0:2); analog I(a) <+ g;",
            "N1: `g` is out of its range (own.vams:4:16) deck.cir:5:1",
        ),
    ];
    for (body, expected) in cases {
        let found = problems(&format!("{head}{body}\nendmodule"));
        assert_eq!(found, [expected.replace("N1", "n1")], "{body}");
    }
}

#[test]
fn unknown_bits_and_endless_changes_end_the_simulation() {
    let deck = ".hdl own.vams\nVa a 0 1\nN1 a d m\n.tran 1n 10n";
    let head = "module m(a, d); inout a; output d; electrical a; reg d, q; integer n;\n";
    let unknown = format!("{head}initial begin d = 0; end analog I(a) <+ q; endmodule");
    assert!(
        failure(&unknown, deck).contains("own.vams:4:41: `q` has bits here that are `x` or `z`")
    );
    let endless = format!(
        "{head}initial begin d = 0; #1 d = ~d; end always @(n) d = ~d;\n\
         analog @(posedge d or negedge d) n = n + 1; endmodule"
    );
    assert_eq!(
        failure(&endless, deck),
        "n1: the analog and the digital half of a module keep waking each other at one time"
    );
    let restless = "module m(a, d); inout a; output d; electrical a; wire d;\n\
        assign d = ~(V(a) > 1.0); analog V(a) <+ d ? 2 : 0; endmodule";
    let found = failure(restless, ".hdl own.vams\nR1 a 0 1k\nN1 a d m\n.op");
    assert!(found.contains("no operating point was found"), "{found}");
}

/// Only the element that is read has to be known.
#[test]
fn elements_with_an_analog_index() {
    let own = |index: u32| {
        format!(
            "module m(a, d); inout a; output d; electrical a; reg d; reg [7:0] list [0:3];\n\
             integer k; initial begin d = 0; list[1] = 5; end\n\
             analog begin k = {index}; V(a) <+ list[k]; end endmodule"
        )
    };
    let deck = ".hdl own.vams\nRa a 0 1k\nN1 a d m\n.op";
    assert_close(last(&run(&own(1), deck), "v(a)"), 5.0, 1e-9);
    assert!(failure(&own(2), deck).contains("`list` has bits here that are `x` or `z`"));
}

#[test]
fn a_name_with_signs_is_not_a_calculation() {
    let own = "module m(a, b); inout a, b; electrical a, b; reg d, \\~d ;\n\
        initial begin d = 0; \\~d = 0; end\n\
        analog begin V(a) <+ ~d; V(b) <+ \\~d ; end endmodule";
    let outcome = run(own, ".hdl own.vams\nRa a 0 1k\nRb b 0 1k\nN1 a b m\n.op");
    assert_eq!(["v(a)", "v(b)"].map(|name| last(&outcome, name)), [1.0, 0.0]);
}

/// Ports of different disciplines on one digital net are two nodes, each with its own bridge.
#[test]
fn a_digital_net_drives_ports_of_two_disciplines() {
    let own = "module e(p); input p; electrical p; analog I(p) <+ V(p) / 50; endmodule\n\
        module h(p); input p; thermal p; analog Pwr(p) <+ Temp(p) / 150; endmodule\n\
        module m(a, d); inout a; output d; electrical a; reg d; wire w; assign w = 1;\n\
        initial d = 0; e e1(w); h h1(w); analog I(a) <+ V(a) / 1k; endmodule";
    let outcome = run(own, ".hdl own.vams\nVa a 0 1\nN1 a d m\n.op");
    // 5 V behind 50 ohms, loaded with 50 and with 150 ohms.
    assert_close(last(&outcome, "v(n1#e1.p)"), 2.5, 1e-6);
    assert_close(last(&outcome, "v(n1#h1.p)"), 3.75, 1e-6);
}

/// `b` is high at first and falls when the first module switches. What happens last counts, wherever
/// it stands in the text.
#[test]
fn events_at_an_operating_point_follow_each_other() {
    let module = |events: &str| {
        format!(
            "module m(a, d); inout a, d; electrical a, d; reg q;\ninitial q = 0;\n{events}\n\
             analog V(d) <+ transition(q, 0, 1n);\nendmodule"
        )
    };
    let rise = "always @(above(V(a) - 0.5)) q = 1;";
    let fall = "always @(above(0.5 - V(a))) q = 0;";
    let circle = ".hdl own.vams\nN1 a x m\nB1 a 0 v=1-v(x)\n.op";
    for own in [module(&format!("{rise}\n{fall}")), module(&format!("{fall}\n{rise}"))] {
        let deck = ".hdl own.vams\nV1 in 0 1\nN1 in x m\nB1 b 0 v=1-v(x)\nN2 b y m\n.op";
        let found = run(&own, deck);
        assert_eq!([last(&found, "v(b)"), last(&found, "v(y)")], [0.0, 0.0], "{own}");
        assert!(failure(&own, circle).contains("no operating point"), "{own}");
    }
    // An event stays, although its effect takes away the cause.
    assert_eq!(last(&run(&module(rise), circle), "v(x)"), 1.0);
}

#[test]
fn both_halves_come_to_rest_at_an_operating_point() {
    let own = "module m(a, d); inout a; output d; electrical a; wire d;\n\
        assign d = V(a) < 2.5; analog I(a) <+ (V(a) - (d ? 2.0 : 0.0)) / 1k; endmodule";
    let outcome = run(own, ".hdl own.vams\nR1 a 0 1k\nN1 a d m\n.op");
    assert_close(last(&outcome, "v(a)"), 1.0, 1e-9);
    // The digital half follows a sweep, and the small-signal analyses keep it as it is.
    let own = &own.replace("< 2.5", "> 1.2");
    let sweep = run(own, ".hdl own.vams\nVa b 0 0\nR1 a b 1k\nN1 a d m\n.dc Va 0 8 2");
    let values = column(&sweep.tables[0], "v(a)");
    assert_eq!(values.len(), 5);
    for (value, expected) in values.iter().zip([0.0, 1.0, 3.0, 4.0, 5.0]) {
        assert_close(*value, expected, 1e-9);
    }
    let ac = run(own, ".hdl own.vams\nVa b 0 0 ac 1\nR1 a b 1k\nN1 a d m\n.ac lin 1 1k 1k");
    assert_close(column(&ac.tables[0], "v(a)")[0], 0.5, 1e-9);
}

/// Digital code begins anew at each point of a sweep, and hears what is so there and not what was
/// so at the point before.
#[test]
fn a_sweep_has_the_events_of_each_point() {
    let own = "module m(a, y); inout a, y; electrical a, y; reg is_high; integer n;
        initial is_high = 0;
        always @(above(2.5 - V(a))) is_high = 0;
        always @(above(V(a) - 2.5)) is_high = 1;
        analog begin @(initial_step) n = 0; @(above(V(a) - 2.5)) n = n + 1;
            V(y) <+ transition(is_high, 0, 1n) + 10 * n; end
        endmodule";
    // Analog code goes on from the point before: its event happens once in each way up.
    let deck = |sweep: &str| format!(".hdl own.vams\nVa a 0 0\nN1 a y m\n.dc Va {sweep}");
    for own in
        [own.to_owned(), own.replace("2.5 - V(a))) is_high = 0", "2.5 - V(a))) is_high <= 0")]
    {
        let up = run(&own, &deck("0 4 1"));
        assert_eq!(column(&up.tables[0], "v(y)"), [0.0, 0.0, 0.0, 11.0, 11.0]);
        let down = run(&own, &deck("4 0 -1"));
        assert_eq!(column(&down.tables[0], "v(y)"), [11.0, 11.0, 10.0, 10.0, 10.0]);
    }
}

/// Analog code that reads a digital port makes a module mixed, even if it has no digital code.
#[test]
fn analog_code_alone_can_read_digital_ports() {
    let own = "module m(a, d); inout a; input d; electrical a; DECLARED\n\
        real seen; analog begin CODE V(a) <+ seen; end endmodule";
    let deck =
        ".hdl own.vams\nVd d 0 pulse(0 5 10n 1p 1p 20n 40n)\nRa a 0 1k\nN1 a d m\n.tran 1n 20n";
    let edge = own.replace("DECLARED", "").replace("CODE", "@(posedge d) seen = seen + 3;");
    let level = own.replace("DECLARED", "logic d;").replace("CODE", "seen = d ? 3 : 0;");
    let named = level.replace("logic d", "ddiscrete d");
    let new = level.replace("logic d", "logic18 d");
    let new = format!("discipline logic18 domain discrete; enddiscipline {new}");
    for own in [edge, level, named, new] {
        let outcome = run(&own, deck);
        assert_close(at(&outcome, "v(a)", 5e-9), 0.0, 1e-9);
        assert_close(at(&outcome, "v(a)", 15e-9), 3.0, 1e-9);
    }
}

/// `logic` is no reserved word, so a variable of this name leaves a file to Verilog-A.
#[test]
fn a_variable_named_like_a_discipline_does_not_make_a_module_mixed() {
    let own = "module m(a); inout a; electrical a; parameter string kind = \"x\";\n\
        real logic, ddiscrete[0:1]; analog begin logic = 2; ddiscrete[0] = 1;\n\
        V(a) <+ logic + ddiscrete[0]; end endmodule";
    let deck = ".hdl own.vams\nRa a 0 1k\nN1 a mine\n.model mine m\n.tran 1n 20n";
    assert_close(at(&run(own, deck), "v(a)", 5e-9), 3.0, 1e-9);
}

/// The other half sees a change from zero to the operating point, and none if it is zero.
#[test]
fn what_analog_code_sets_begins_with_zero() {
    let own = "module m(a, d); inout a; output d; electrical a; reg d; integer n; real x;\n\
        initial begin d = 0; #1 d = 1; end\n\
        always @(n) begin $display(\"n %0d at %0t\", n, $time); d = 0; end\n\
        always @(V(a)) $display(\"a %g\", V(a));\nalways @(x) $display(\"x %g\", x);\n\
        analog begin @(posedge d) n = n + 1; x = 2 * V(a); end endmodule";
    let deck = ".hdl own.vams\nVa a 0 VOLTS\nN1 a d m\n.tran 1n 10n";
    assert_eq!(run(own, &deck.replace("VOLTS", "0")).texts, ["n 1 at 1000"]);
    let found = run(own, &deck.replace("VOLTS", "3")).texts;
    assert_eq!(found, ["a 3", "x 6", "n 1 at 1000"]);
}

/// 1 mA/V^2 behind 1 kilohm at 1 V: v = (sqrt(5) - 1) / 2, and 1 / sqrt(5) for small signals.
#[test]
fn small_signal_analyses_take_the_analog_half() {
    let own = "module m(a, d); inout a; output d; electrical a; reg d; initial d = 0;\n\
        always @(cross(V(a) - 10)) d = 1;\n\
        analog I(a) <+ 1m * V(a) * V(a) + ddt(1n * V(a)) + 1m * d; endmodule";
    let run = |lines: &str| {
        let deck = format!(".hdl own.vams\nR1 a b 1k\nN1 a d m\nVb b 0 1 ac 1 distof1 1\n{lines}");
        run(own, &deck)
    };
    let small = 1.0 / 5_f64.sqrt();
    assert_close(last(&run(".op"), "v(a)"), (5_f64.sqrt() - 1.0) / 2.0, 1e-9);
    assert_close(last(&run(".tf v(a) vb"), "transfer_function"), small, 1e-6);
    // At 1 mHz the capacitor does nothing. The curvature gives g v^2 / (2 * 5^0.5 mS).
    let distortion = run(".disto lin 1 1m 1m");
    assert_close(column(&distortion.tables[0], "v(a)")[0].abs(), small.powi(3) / 2.0, 1e-6);
    // Behind 50 ohms: 50 ohms times the conductance are sqrt(1.2) - 1.
    let port = ".hdl own.vams\nV1 a 0 1 portnum 1 z0 50\nN1 a d m\n.sp lin 1 1m 1m";
    let reflected = self::run(own, port);
    let root = 1.2_f64.sqrt();
    assert_close(column(&reflected.tables[0], "s_1_1")[0], (2.0 - root) / root, 1e-6);
    let poles = run(".pz b 0 a 0 vol pol");
    let pole = column(&poles.tables[0], "pole(1)")[0];
    assert!((pole / -(5_f64.sqrt() * 1e6) - 1.0).abs() < 1e-6, "{pole}");
}

/// The noise of 1 kilohm from analog code behind another one: 4 k T times 500 ohms.
#[test]
fn noise_comes_from_the_analog_half() {
    let own = "module m(a, d); inout a; output d; electrical a; reg d; initial d = V(a) > 0.2;\n\
        analog if (d) I(a) <+ V(a) / 1k + white_noise(4 * 1.380649e-23 * $temperature / 1k);\n\
        endmodule";
    let deck = ".hdl own.vams\nVa b 0 1 ac 1\nR1 a b 1k\nN1 a d m\n.noise v(a) Va lin 1 1k 1k";
    let outcome = run(own, deck);
    let density = (4.0 * 1.380649e-23 * 300.15 * 500.0_f64).sqrt();
    let found = column(&outcome.tables[0], "onoise_spectrum")[0];
    assert!((found / density - 1.0).abs() < 1e-5, "{found:e} is not {density:e}");
}

#[test]
fn analyses_that_cannot_take_events_say_so() {
    let own = "module m(a, d); inout a; output d; electrical a; reg d; initial d = 0;\n\
        real x; always @(V(a)) d = x > 1; analog begin x = V(a); I(a) <+ x / 1k; end endmodule";
    for analysis in [".sens v(a)", ".pss 1meg 10u a 32 5", ".hb 1meg 5"] {
        let netlist = format!(".hdl own.vams\nVa b 0 1\nR1 a b 1k\nN1 a d m\n{analysis}");
        let found = failure(own, &netlist);
        assert!(found.contains("`n1`"), "{analysis}: {found}");
    }
}

/// Converts what `source` gives for some microseconds from `first`, and returns the codes.
fn codes(file: &str, source: &str, count: usize) -> Vec<u32> {
    let deck = CONVERTER_DECK.replace("Vin  in  0 sin(2.5 2 20k)", source);
    let deck = deck.replace(".hdl \"mixed_converter.vams\"", &format!(".hdl {file}"));
    let deck = deck.replace(".tran 10n 50u", &format!(".tran 10n {count}u"));
    let deck: String = deck
        .lines()
        .filter(|line| !line.starts_with(".meas"))
        .fold(String::new(), |text, line| text + line + "\n");
    let (session, loaded) = load("", deck);
    let session = session.unwrap_or_else(|| panic!("{:?}", problems_of(&loaded)));
    let cancel = CancelToken::default();
    let point = session.run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
    let outcome = &point.analyses[0];
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.texts.iter().map(|text| text.rsplit(' ').next().unwrap().parse().unwrap()).collect()
}

/// The converter gives every code in the middle of its step.
fn convert_all(first: u32) {
    let source = format!("Bin in 0 v=5*({first}+floor(time/1u)+0.5)/256");
    assert_eq!(
        codes("mixed_converter.vams", &source, 32),
        (first..first + 32).collect::<Vec<u32>>()
    );
}

macro_rules! ranges {
    ($($name:ident $first:literal)*) => { $(#[test] fn $name() { convert_all($first); })* };
}

ranges! {
    codes_from_0 0
    codes_from_32 32
    codes_from_64 64
    codes_from_96 96
    codes_from_128 128
    codes_from_160 160
    codes_from_192 192
    codes_from_224 224
}

#[test]
fn codes_change_where_they_should() {
    // A hundredth of a step below and above some edges, and beyond both ends.
    let edges = [1_u32, 2, 64, 127, 128, 129, 254, 255];
    let mut source = String::from("Vin in 0 pwl(0 -1 0.999u -1 1u 6 1.999u 6");
    let mut expected = vec![0, 255];
    for edge in edges {
        for (offset, code) in [(-0.01, edge - 1), (0.01, edge)] {
            let start = expected.len() as f64;
            let volts = 5.0 * (f64::from(edge) + offset) / 256.0;
            source += &format!(" {start}u {volts} {}u {volts}", start + 0.999);
            expected.push(code);
        }
    }
    assert_eq!(codes("ideal.vams", &(source + ")"), expected.len()), expected);
}

/// Runs the digital half of a module that Icarus Verilog has run with a stimulus, here with a
/// node that has the same values.
#[test]
fn the_digital_half_does_what_icarus_verilog_says() {
    let module = include_str!("../../ohmic-verilog/tests/modules/mixed_logic.v");
    let expected = include_str!("../../ohmic-verilog/tests/modules/mixed_logic.out");
    let (before, rest) = module.split_once("// STIMULUS").unwrap();
    let after = rest.split_once("// END").unwrap().1;
    let own = format!("{before}electrical in; analog V(in) <+ V(a);\n{after}")
        .replace("output reg flag", "output reg flag, input a")
        .replace("real level, ", "electrical a; real ")
        .replace("logic_half", "m")
        .replace("level", "V(in)");
    let own = own.split("module top").next().unwrap();
    let mut source = String::from("Va a 0 pwl(0 0");
    let mut last = 0.0;
    for step in 0..40 {
        let time = f64::from(step + 1) * 2.5 + 0.3;
        let value = f64::from(step * 7 % 11) * 0.25 - 1.0;
        source += &format!(" {time}n {last} {}n {value}", time + 1e-3);
        last = value;
    }
    let deck = format!(".hdl own.vams\n{source})\nN1 s7 s6 s5 s4 s3 s2 s1 s0 f a m\n.tran 1n 101n");
    let outcome = run(own, &deck);
    assert_eq!(outcome.texts, expected.lines().collect::<Vec<_>>());
}
