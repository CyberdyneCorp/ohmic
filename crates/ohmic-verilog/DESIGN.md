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
direction there are three classes. The strengths of the standard are kept inside a module.

## A crate of its own

`ohmic-verilog` knows nothing of circuits. It turns text into a `Design` and runs it in a `Machine`
that has whole steps of time. It can so be compared with Icarus Verilog alone. The preprocessor
and the lexer are those of `ohmic-veriloga`.

1. `parse` reads the text into a tree without looking at meaning.
2. `elaborate` writes the hierarchy out for one instance: parameters get values, generated blocks
   and tasks are copied, names become numbers. Widths and signs are fixed here, by the rules of
   chapter 5, so that nothing of them is left when the model runs.
3. `machine` interprets the result: lists of steps for procedures, trees for expressions.

The parts of a module that assign or run are written out only when all modules are known, since a
name such as `top.part.q` can lead to any of them. `defparam` has to come before that: its values are
found while the hierarchy grows, from the top.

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

## Strengths

A level is a range on a scale from the strongest 0 over `z` to the strongest 1, as clause 7.10 of the
standard draws it. `x` reaches over the middle, and a `bufif1` with an unknown control gives a range
from `z` to its level. Two drivers join by the rules of 7.10.2 for such ranges. Most nets need none of
this, so 64 bits at a time are joined with one strength for each driver. The bits for which that is not
exact are marked, and only they are joined as ranges.

A switch passes the range of its input, and so has a driver for every strength that can come
through. Nets that `tran` connects are solved together. Each gets what comes from the
others without its own part, so that a level cannot keep itself up in a loop. A `trireg` is a
driver of its own charge, which is weaker than all others.

## Processes

Each `initial`, `always` and branch of a `fork` is one entry in a list with a fixed length. A block
with a name knows which entries belong to it, so `disable` stops them from anywhere. Every stop
raises the number of the turn; an event from before then finds another number and does
nothing.

A signal that `force` or `assign` can hold has a second place for what lies beneath. Only
such signals pay for it. The value under a net is that of its drivers, so `release` shows it again at once.

## Paths

An output with delays in `specify` has two signals: one inside, which the module drives, and one
outside, which follows bit by bit. Each input of a path keeps the time of its last change. The delay
is the shortest among the paths whose inputs changed last, by 14.3 of the standard.

## Files

What a module reads is loaded with the netlist, since a browser has no files later. What it writes
leaves the machine as notices, like a dump, so a step that is taken back takes its text back.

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

## SystemVerilog

The source is IEEE 1800-2017. The ending `.sv` switches it on, for the same reason as `.vams`: its words are names in Verilog.
There is one parser and one elaborator. What only the new language has stands in files of its own: `parse/types.rs`,
`parse/value.rs` and `parse/system.rs`, and `elaborate/data.rs`, `typed.rs`, `select.rs`, `control.rs`, `comb.rs` and `package.rs`.
Its older parts take the paths that they always took, so that a `.v` file cannot behave differently.

- **Types.** A type is a tree (`Data`), which exists only while a module is written out. Every variable becomes one signal with all
  its bits in a row, and a member or an element a range of them. The machine knows nothing of structures, and saving, taking
  back and dumping work as before.
- **Two states.** A value that goes into a `bit` or `int` passes an operator that turns `x` and `z` into 0. The variable itself starts at 0.
  By 7.2.1 a packed structure has four states as soon as one member has them, so its other members are turned when they are read.
- **Packages** and what stands outside of modules are modules without ports that exist once. An import is a second place to look for a name.
- **Interfaces** are instances too. Other instances can name them, so they are written out before those. A port of an interface is a name for its scope,
  and a `modport` a list of what may be seen through that name. No signal is copied.
- **`always_comb`** gets its list of signals from the finished steps, with those that its functions read, and without what it writes first. It is waiting from the start, and
  runs once at time zero behind all `initial` blocks (9.2.2.2).
- **Latches.** The same steps are followed from the start to the end, with the bits that have a value on every way. What is written and not
  among them at the end keeps its value somewhere. A `case` that names every value of its subject is complete.
- **One writer.** Each process notes the bits that it writes. A bit that two of them write is an error if one is an `always_ff` or its relatives, or an `assign`.
- **`unique` and `priority`** do not report at once. An `always_comb` can run several times at one time, with values that do not count. The report belongs to
  the process and is dropped when it runs again, so only the last one of a time is shown (12.4.2.1).
- **`final`** runs at `$finish` or when the engine says that a transient analysis is over. That step is never taken back.
- **Strings, lists and maps** are numbers in their signals. The number leads to a value in a pool of the machine. Values never change:
  who writes an element gets a new list that shares nearly all of the old one, a balanced tree. So assigning a list costs nothing, and
  saving and taking back a step work as before. When the pool has grown enough, all that no signal names any more goes.
- **Processes of a loose `fork`.** The text of each part exists once. A part that several processes run at once has a *frame*: the list of
  signals that each of them needs for itself, with those that the elaborator made. The signals hold the values of the process
  that ran last. When another one goes on, its values are exchanged with theirs (`machine/lives.rs`). A design without such
  a `fork` has no frames and pays nothing.
- Because of that, nothing outside of the process may look at a signal of a frame: events, `<=`, `force` and `$strobe` are errors,
  found when all frames are known. `wait` looks again itself.
- **Objects.** A mailbox, a semaphore or a process is a number too, which leads to a list in the machine (`machine/object.rs`). A message has the
  number of its type. `get` runs a second time when its message has come, so only one place writes to its target. For
  `wait (box.num() > 0)` there is one signal that changes with every object.
- **Regions.** After the regions of Verilog come those of chapter 4 of IEEE 1800: *observed*, where clocks take their samples
  (`machine/clock.rs`), and the *reactive* ones for programs. Each is looked at only when nothing is left before it, so a design without them
  runs the same steps as before.
- **Values from before the present time.** Each signal that a sample reads has a shadow. When time goes on, the shadows get the
  values of the time that ends. To calculate a sample the machine puts the old values into the signals for a moment. So any expression can be
  sampled, and only signals that are asked for cost something.
- **Assertions over time.** The parser keeps the text of a `sequence` or `property` and reads it again at each use with the arguments in place
  (`parse/property.rs`). A sequence becomes a graph whose points stand for one event each, with the conditions that have to be true there
  (`rule.rs`, `elaborate/property.rs`). `##0` joins two points into one. Points that lead to no end are cut off, so an attempt fails at the first event after which nothing
  can be found any more. The machine follows each attempt with the set of points it can be at (`machine/rule.rs`), and saves attempts with
  the rest of its state. `tools/check_properties.py` calculates the same by brute force from annex F of the standard.

## What is left out

Everything that is missing is an error with its name. The guide has the list.
