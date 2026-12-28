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
                Notice::Text(text) | Notice::Warning(text) => found.push(text),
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

/// A `specify` block is read, and a warning says that it changes nothing.
#[test]
fn specify_blocks_are_named_in_a_warning() {
    let text = "module m(input a, c, output b); assign b = a;
        specify
            specparam delay = 3; (a => b) = (delay, 4); if (c) (a *> b) = 2;
            $setup(a, posedge c, 5);
        endspecify endmodule";
    let library = Library::parse("m.v", text, &NoFiles, &Options::default()).unwrap();
    let warning = &library.warnings[0].message;
    assert!(warning.contains("no effect: delays of paths, `$setup`"), "{warning}");
}
