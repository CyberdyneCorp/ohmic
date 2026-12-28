//! What the standard says and Icarus Verilog 12 does otherwise or not at all. The expected texts
//! are worked out by hand.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_verilog::{Bit, Library, Limits, Machine, Notice, Output, Strength};
use ohmic_veriloga::{NoFiles, Options};

/// What the first module of a text writes in steps of 1 ns, each of them taken twice.
#[track_caller]
fn writes(text: &str, expected: &[&str]) {
    let text = format!("`timescale 1ns/1ns\n{text}");
    let library = Library::parse("m.v", &text, &NoFiles, &Options::default())
        .unwrap_or_else(|failure| panic!("{failure}"));
    let module = library.modules().next().unwrap().to_owned();
    let built = library.build(&module, &[], &NoFiles, Limits::default(), &CancelToken::default());
    let (design, _) = built.unwrap_or_else(|problems| {
        panic!("{}", problems.iter().map(|p| p.render(&library.sources)).collect::<String>())
    });
    let mut machine = Machine::new(Arc::new(design));
    let mut found = Vec::new();
    machine.start(&[]);
    loop {
        for notice in machine.take_notices() {
            match notice {
                Notice::Text(text) | Notice::Warning(text) | Notice::Failure(text) => {
                    found.push(text)
                }
                Notice::Fault(message, _) => panic!("{message}"),
                Notice::File(_) | Notice::Finish => {}
            }
        }
        let Some(tick) = machine.next() else { break };
        machine.run(tick, &[]);
        machine.rollback();
        machine.run(tick, &[]);
        machine.commit();
    }
    assert_eq!(found, expected);
}

/// 9.3: a held signal follows the value on the right side.
#[test]
fn held_signals_follow_their_values() {
    writes(
        "module m;
            reg [3:0] a = 1, b = 2, v = 0; wire [3:0] sum = a + b;
            initial $monitor(\"%0t %0d %0d\", $time, sum, v);
            initial begin
                #1 force sum = a - b; assign v = a + b;
                #1 a = 7; b = 3;
                #1 force v = a;
                #1 a = 8; v = 1;
                #1 release v; release sum;
                #1 b = 1;
                #1 deassign v; b = 2;
                #1 force {sum[1:0], v} = {a, 2'b10};
                #1 a = 6;
                #1 release sum[0]; release v;
            end
        endmodule",
        &[
            "0 3 0", "1 15 3", "2 4 10", "3 4 7", "4 5 8", "5 11 11", "6 9 9", "7 10 9", "8 10 2",
            "9 9 10", "10 8 10",
        ],
    );
}

/// Icarus Verilog reads neither strengths of primitives nor a first state in the list of ports.
#[test]
fn primitives_have_strengths_and_ports_with_types() {
    writes(
        "module m;
            reg d = 1, c = 0; wire q, w;
            flip (q, d, c);
            flip (weak0, weak1) (w, ~d, c);
            assign w = d ? 1'bz : 1'b1;
            initial $monitor(\"%0t %b %b\", $time, q, w);
            initial begin #1 c = 1; #1 c = 0; d = 0; #1 c = 1; end
        endmodule
        primitive flip(output reg q = 1'b0, input d, c);
            table 0 r : ? : 0; 1 r : ? : 1; ? n : ? : -; * ? : ? : -; endtable
        endprimitive",
        &["0 0 0", "1 1 0", "2 1 1", "3 0 1"],
    );
}

/// An output of the module that `force` holds has that level, whatever drives it.
#[test]
fn a_held_output_is_strong() {
    let text = "module m(output w); pullup (w); \
                initial begin #1 force w = 0; #1 release w; end endmodule";
    let library = Library::parse("m.v", text, &NoFiles, &Options::default()).unwrap();
    let built = library.build("m", &[], &NoFiles, Limits::default(), &CancelToken::default());
    let mut machine = Machine::new(Arc::new(built.unwrap().0));
    let mut found = Vec::new();
    machine.start(&[]);
    loop {
        let mut outputs = Vec::new();
        machine.outputs(&mut outputs);
        found.push(outputs[0]);
        let Some(tick) = machine.next() else { break };
        machine.run(tick, &[]);
    }
    let level = |bit, strength| Output::Level { bit, strength };
    let pulled = level(Bit::One, Strength::Pull);
    assert_eq!(found, [pulled, level(Bit::Zero, Strength::Strong), pulled]);
}

/// Icarus Verilog gives nothing to an input that nothing is connected to.
#[test]
fn directives_pull_inputs_without_a_connection() {
    writes(
        "module m; high h(, 2'b0z); high i(); low l(); none n(); endmodule
        `unconnected_drive pull1
        module high(input a, input [1:0] b); initial #1 $display(\"%m %b %b\", a, b); endmodule
        `unconnected_drive pull0
        module low(input a); initial #1 $display(\"%m %b\", a); endmodule
        `nounconnected_drive
        module none(input a); initial #1 $display(\"%m %b\", a); endmodule",
        &["m.h 1 0z", "m.i 1 11", "m.l 0", "m.n z"],
    );
}

/// A `specify` block checks no times, and a warning says so.
#[test]
fn checks_of_times_are_named_in_a_warning() {
    let text = "module m(input a, c, output b); assign b = a;
        specify
            specparam PATHPULSE$ = (1, 9), t = 3, PATHPULSE$a$b = 2;
            $setup(a, posedge c, 5); (a => b) = t; $width(posedge c &&& a, 2);
        endspecify endmodule";
    let library = Library::parse("m.v", text, &NoFiles, &Options::default()).unwrap();
    let warning = &library.warnings[0].message;
    assert!(warning.contains("`$setup`, `$width`, `PATHPULSE$` do nothing"), "{warning}");
}

/// Table 14-1 for vectors, where Icarus Verilog fails with an error of its own.
#[test]
fn every_bit_of_an_output_has_its_own_path_delay() {
    writes(
        "`timescale 1ns/1ns
        module m; reg [1:0] v = 0; reg en = 0; wire [1:0] t; part p(v, en, t);
            initial $monitor(\"%0t %b\", $time, t);
            initial begin
                #20 en = 1; #20 v = 2; #20 v = 1; #20 en = 0; #20 v = 2'bxx; en = 1;
                #20 v = 3; en = 1'bx; #20 en = 1; #20 en = 0;
            end
        endmodule
        module part(input [1:0] a, input en, output [1:0] y);
            bufif1 (y[0], a[0], en), (y[1], a[1], en);
            specify (a => y) = (2, 3); (en *> y) = (4, 5, 6); endspecify
        endmodule",
        &[
            "0 xx", "3 zz", "25 00", "42 10", "62 11", "63 01", "86 zz", "102 xx", "144 11",
            "166 zz",
        ],
    );
}

/// The outputs of the module that a netlist places have path delays too.
#[test]
fn pins_have_path_delays() {
    let text = "`timescale 1ns/1ns\nmodule m(output reg q = 0); reg a = 0; wire b = a; \
                initial #5 q = 1; specify (q => q) = 7; endspecify endmodule";
    let library = Library::parse("m.v", text, &NoFiles, &Options::default()).unwrap();
    let built = library.build("m", &[], &NoFiles, Limits::default(), &CancelToken::default());
    let mut machine = Machine::new(Arc::new(built.unwrap().0));
    machine.start(&[]);
    let mut found = Vec::new();
    while let Some(tick) = machine.next() {
        machine.run(tick, &[]);
        let mut outputs = Vec::new();
        machine.outputs(&mut outputs);
        found.push((tick, outputs[0]));
    }
    let level = |bit| Output::Level { bit, strength: Strength::Strong };
    let expected = [(5, level(Bit::Unknown)), (7, level(Bit::Unknown)), (12, level(Bit::One))];
    assert_eq!(found, expected);
}

/// 7.13 of the standard: resistive switches weaken a level each time. Icarus Verilog does so for
/// `rtran`, but not for `rnmos` and its relatives.
#[test]
fn resistive_switches_weaken_levels() {
    writes(
        "module m; reg a = 1, on = 1; supply0 gnd; wire b, c, d, e, f;
            rnmos (b, a, on); rpmos (c, b, 1'b0); rcmos (d, c, on, ~on); rnmos (e, d, on);
            rnmos (f, gnd, on);
            initial begin
                #1 $display(\"%v %v %v %v %v\", b, c, d, e, f);
                on = 1'bx;
                #1 $display(\"%v %v %v %v %v\", b, c, d, e, f);
            end
        endmodule",
        &["Pu1 We1 Me1 Sm1 Pu0", "PuH WeH MeH SmH PuL"],
    );
}

/// The strengths of `wand` and `wor`, by 7.10: only levels of the same strength are combined.
/// Icarus Verilog forgets the strengths there.
#[test]
fn wired_logic_has_strengths() {
    writes(
        "module m; reg a = 0, b = 1; wand p, q, r; wor s, t;
            assign (weak0, strong1) p = a; assign (pull0, pull1) p = b;
            assign q = a; assign q = b;
            assign (pull0, pull1) r = 1'bx; assign (pull0, weak1) r = a;
            assign (supply0, strong1) s = a; assign s = b;
            assign (pull0, pull1) t = a; assign (pull0, pull1) t = b;
            initial #1 $display(\"%v %v %v %v %v\", p, q, r, s, t);
        endmodule",
        &["Pu1 St0 Pu0 Su0 Pu1"],
    );
}

/// 4.4 of the standard. Icarus Verilog has no `trireg`.
#[test]
fn charges_stay_and_are_shared() {
    writes(
        "module m; reg a = 1, load = 0, share = 0; trireg (large) big; trireg some; trireg (small) least;
            wire seen;
            nmos (big, a, load); tranif1 (big, some, share); nmos (least, some, share);
            buf (seen, some);
            task show; #1 $display(\"%v %v %v %b\", big, some, least, seen); endtask
            initial begin
                show;
                load = 1; show;
                load = 0; show;
                share = 1; show;
                share = 0; a = 0; load = 1; show;
                load = 0; show;
                share = 1; show;
            end
        endmodule",
        &[
            "LaX MeX SmX x",
            "St1 MeX SmX x",
            "La1 MeX SmX x",
            "La1 La1 La1 1",
            "St0 Me1 Sm1 1",
            "La0 Me1 Sm1 1",
            "La0 La0 La0 0",
        ],
    );
}

/// 7.14: the delay of a net counts for all of its drivers together. Icarus Verilog has none.
#[test]
fn nets_have_delays() {
    writes(
        "module m; reg a = 0, b = 0, on = 1;
            wire #3 w; assign w = a; assign (pull0, pull1) w = b;
            tri0 #(2, 4) t; bufif1 #1 (t, a, on);
            wire [1:0] #1 v; assign v[0] = a; assign v[1] = ~a;
            wand #2 n; assign n = a, n = b;
            initial $monitor(\"%0t %b %b %b %b\", $time, w, t, v, n);
            initial begin #10 a = 1; #10 b = 1; #10 on = 0; #10 a = 0; #1 a = 1; end
        endmodule",
        &[
            "0 x x xx x",
            "1 x x 10 x",
            "2 x x 10 0",
            "3 0 x 10 0",
            "5 0 0 10 0",
            "11 0 0 01 0",
            "13 1 1 01 0",
            "22 1 1 01 1",
            "35 1 0 01 1",
            "41 1 0 10 1",
            "42 1 0 01 1",
        ],
    );
}

/// 12.3.2 of the standard. Icarus Verilog reads no port without a signal.
#[test]
fn ports_can_have_no_signal() {
    writes(
        "module m; wire y, z; reg a = 1; n one(a, a, y, a); n two(.in(~a), .out(z), .none(a)); \
             initial #1 $display(\"%b %b\", y, z); endmodule \
         module n(.in(a), , .out(b), .none()); input a; output b; assign b = a; endmodule",
        &["1 0"],
    );
}

/// `$printtimescale` takes the name of an instance here or in another module, as Icarus Verilog
/// does.
#[test]
fn time_scales_of_other_modules_are_shown() {
    writes(
        "`timescale 10ns/1ns
        module m; part p();
            initial begin $printtimescale; $printtimescale(p); $printtimescale(m.p); end
        endmodule
        `timescale 1us/10ns
        module part; initial #1 $printtimescale(m); endmodule",
        &[
            "Time scale of (m) is 10ns / 1ns",
            "Time scale of (m.p) is 1us / 10ns",
            "Time scale of (m.p) is 1us / 10ns",
            "Time scale of (m) is 10ns / 1ns",
        ],
    );
}

/// `$monitor` watches the strengths that `%v` shows, also when the level stays the same.
#[test]
fn monitors_watch_strengths() {
    writes(
        "module m; reg a = 0, b = 0; wire w; assign (weak0, strong1) w = a; assign (pull0, pull1) w = b;
            initial $monitor(\"%0t %v\", $time, w);
            initial begin #1 a = 1; #1 b = 1; #1 b = 1'bz; #1 a = 0; #1 b = 0; end endmodule",
        &["0 Pu0", "1 St1", "4 We0", "5 Pu0"],
    );
}

/// 17.2.4.3: `%t` reads a time in the unit of `$timeformat`. Icarus Verilog does the same.
#[test]
fn times_are_read_in_the_unit_of_timeformat() {
    writes(
        "module m; reg [63:0] t; real r; integer n;
            initial begin
                n = $sscanf(\"10.4\", \"%t\", t); $display(\"%0d %0d\", n, t);
                $timeformat(-6, 2, \" us\", 10);
                n = $sscanf(\"10.345\", \"%t\", t); n = $sscanf(\"0.0005\", \"%t\", r);
                $display(\"%0d %g\", t, r);
            end endmodule",
        &["1 10", "10345 0.5"],
    );
}

/// 12.5: the index of a generated block in a name is a constant expression.
#[test]
fn names_of_generated_blocks_have_calculated_indices() {
    writes(
        "module m; genvar i;
            for (i = 0; i < 4; i = i + 1) begin : g
                reg [3:0] r = i; wire [3:0] next = g[(i + 3) % (2 * 2)].r;
            end
            initial #1 $display(\"%0d %0d %0d\", g[0].next, g[1].next, g[((3))].next);
        endmodule",
        &["3 0 2"],
    );
}
