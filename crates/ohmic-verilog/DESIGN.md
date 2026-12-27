# Digital Verilog in Ohmic

This note says what was chosen, and why. What users can write is in `docs/guide/verilog.md`.
Modules with analog and digital parts have a note of their own, `MIXED.md`.

## Sources

IEEE 1364-2005 for the language, chapter 11 for the order of events, and the Verilog-AMS Language
Reference Manual 2.4 for how digital ports meet analog nodes. Icarus Verilog was run as a program
to compare with. Nobody read the source of another compiler.

## The statement in the netlist

    .hdl "counter.v"
    N1 clk [q3 q2 q1 q0] counter width=4

These are the statements that Verilog-A already has, so there is one way to use a model from a
file. A module with analog and digital parts comes from the same `.hdl` and is placed by the
same `N`. The extension decides which compiler reads the file: `.v` is digital Verilog, `.vams` may
have both, and everything else is Verilog-A as before. The two languages differ in reserved words and in how numbers look
(`1n`, `4'b1x0z`), so guessing from the text would give poor messages.

`crates/ohmic-circuit/src/modules.rs` keeps the files, `element/verilog.rs` reads the element, and
`crates/ohmic-event/src/kernel/modules.rs` runs the machine as one more actor beside gates and
timers.

A vector port has one node for each bit, the highest first as Verilog writes it. Every pin is a
digital node. Where it meets an analog node, it gets the bridge that the devices of PSpice already
have, so there is one model of a digital pin in the program.

An `inout` on an analog node has two digital nodes, one for each bridge: `p$dtoa` and `p$atod`.
With one, the module would hear its own output as if somebody else drove the pin. What comes from
the analog node counts between `pull` and `strong`, so that a module sees a short circuit against
its pull-up, but keeps its own strong output. On a digital node the pin reads all drivers but its
own.

The event engine knows strengths as ranges of 64 steps, which come from the devices of PSpice.
`strong` and `supply` become its strongest, `pull` and `weak` two steps between. In the other
direction there are three classes. The eight strengths of the standard are kept inside a module.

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
signals that are not `x`: a clock that is high from the start gives a rising edge, and one that is
low a falling edge. Values in declarations of variables are no events.

## Two clocks

The netlist counts time in seconds, a module in ticks of its precision. An input between two ticks
counts at the tick before, as a module cannot name a later time. Everything a module does at one
time reaches the nodes together, 1 ps later. Without that delay, two modules that answer each other
without delays would never let time go on. The machine tells its next event, which bounds the
step of the analog side.

## Time steps that are taken back

The analog side may reject a step. The machine keeps a journal of the old values since the last
accepted step: limbs of the store, with a mark so that each is kept once, and the state of the
processes and lists. `rollback` plays it backwards. A copy of everything at each step would be
simpler, but costs too much with a memory.

## Bounds

A file may come from a stranger, so sizes are counted while the module is written out, and work
while it runs. A loop without delay ends with an error that names its place. A token for
cancellation is looked at in both phases. Expressions and calls have a greatest depth, because both
use the stack: a function can call itself about 70 deep. While a module is written out, one counter
of levels runs through statements, expressions and the routines that they use, for the same reason.
Events that wait for a later time have a bound of their own.

The bits and parts are counted over all modules of a netlist, since a file with one large memory
could be placed many times. What `$readmemh` reads counts with the files that models read again.

## Value change dumps

`$dumpvars` of IEEE 1364-2005, clause 18. The names of its signals are looked up once the design is
complete, since a module can name parts that come later in its text. While a file is on, the one
place that writes signals keeps the value before the first assignment of a time, and the end of the
time writes what is different. A glitch without duration is therefore not in the file, as in Icarus
Verilog. The text leaves the machine as a notice, so a step that is taken back takes its part of
the file back too. Who gets the notice decides whether there is a file: only the programs that
also run scripts write one, because the netlist chooses the name.

## What is left out

Everything that is missing is an error with its name. The guide has the list.
