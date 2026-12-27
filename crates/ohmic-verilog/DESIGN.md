# Digital Verilog in Ohmic

This note says what was chosen, and why. What users can write is in `docs/guide/verilog.md`.

## Sources

IEEE 1364-2005 for the language, chapter 11 for the order of events, and the Verilog-AMS Language
Reference Manual 2.4 for how digital ports meet analog nodes. Icarus Verilog was run as a program
to compare with. Nobody read the source of another compiler.

## The statement in the netlist

    .hdl "counter.v"
    N1 clk [q3 q2 q1 q0] counter width=4

These are the statements that Verilog-A already has, so there is one way to use a model from a
file. A later module with analog and digital parts comes from the same `.hdl` and is placed by the
same `N`. The extension decides which compiler reads the file: `.v` is digital Verilog, everything
else is Verilog-A as before. The two languages differ in reserved words and in how numbers look
(`1n`, `4'b1x0z`), so guessing from the text would give poor messages.

A vector port has one node for each bit, the highest first as Verilog writes it. Every pin is a
digital node. Where it meets an analog node, it gets the bridge that the devices of PSpice already
have, so there is one model of a digital pin in the program.

## A crate of its own

`ohmic-verilog` knows nothing of circuits. It turns text into a `Design` and runs it in a `Machine`
that has whole steps of time. It can so be compared with Icarus Verilog alone. The preprocessor
and the lexer are those of `ohmic-veriloga`.

1. `parse` reads the text into a tree without looking at meaning.
2. `elaborate` writes the hierarchy out for one instance: parameters get values, generated blocks
   and tasks are copied, names become numbers. Widths and signs are fixed here, by the rules of
   chapter 5, so that nothing of them is left when the model runs.
3. `machine` interprets the result: lists of steps for procedures, trees for expressions.

There is no machine code, because the program must run in a browser and stay without `unsafe`.

## Order of events

The regions of chapter 11 are lists: active, inactive (`#0`), non-blocking and postponed
(`$strobe`). An entry of a later one runs only when the earlier ones are empty. Active events run in
the order in which they came up. The standard leaves that order open; processes start in the order
of the text, as in Icarus Verilog.

Time zero is special, as the netlist has no moment before it. Inputs, values in declarations and
continuous assignments settle first. Then the processes start, and afterwards they are told of all
signals that are not `x`: a clock that is high from the start gives a rising edge.

## Time steps that are taken back

The analog side may reject a step. The machine keeps a journal of the old values since the last
accepted step: limbs of the store, with a mark so that each is kept once, and the state of the
processes and lists. `rollback` plays it backwards. A copy of everything at each step would be
simpler, but costs too much with a memory.

## Bounds

A file may come from a stranger, so sizes are counted while the module is written out, and work
while it runs. A loop without delay ends with an error that names its place. A token for
cancellation is looked at in both phases. Expressions and calls have a greatest depth, because both
use the stack.

## What is left out

Everything that is missing is an error with its name. The guide has the list.
