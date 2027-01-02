# Digital modules in Verilog

The digital part of a circuit can be written in Verilog, the language of IEEE 1364-2005. The netlist places a module
between SPICE elements, and both run in one simulation. Ohmic reads the source text and needs no other program. This works
on the command line, on the [server](server.md) and in the [browser](browser.md).

The newer words of [SystemVerilog](systemverilog.md) work in files that end in `.sv`. Modules with analog equations are written in [Verilog-A](verilog-a.md), and those with both kinds of statements in
[Verilog-AMS](verilog-ams.md), in files that end in `.vams`.

## Use

`counter.v` has a counter:

```verilog
`timescale 1ns / 1ps

module counter #(parameter width = 4) (
    input clk, reset,
    output reg [width-1:0] q
);
    always @(posedge clk or posedge reset)
        if (reset)
            q <= 0;
        else
            q <= #2 q + 1;

    always @(q)
        if (&q) $display("%0d ns: full", $time);
endmodule
```

A netlist beside it uses the module:

```spice
A counter that drives resistors
.hdl "counter.v"
Vclk  clk   0 pulse(0 5 10n 1n 1n 9n 20n)
Vrst  reset 0 pulse(5 0 5n 1n 1n 1)
N1 clk reset [q1 q0] counter width=2
R1 q1  sum 10k
R0 q0  sum 20k
R2 sum 0   20k
.tran 1n 200n
.meas tran two find v(sum) at=45n
.save v(clk) v(q1) v(q0) v(sum)
.end
```

`ohmic run` prints this:

```text
note: 53 ns: full
note: 133 ns: full
Transient: 518 points, time from 0 s to 200 ns
  value      minimum    maximum       last
  v(clk)         0 V        5 V        5 V
  v(q1)   249.688 nV  4.99376 V  4.98754 V
  v(q0)   249.844 nV  4.99687 V   6.223 mV
  v(sum)  187.305 nV   3.7461 V  2.49533 V
Measurements
  two  2.49533
```

- `.hdl file` reads all modules of a file. The ending `.v` says that it is digital Verilog, `.sv` that it is [SystemVerilog](systemverilog.md), and `.vams` that it may have
  [analog and digital parts](verilog-ams.md); every other file is read as Verilog-A. Relative paths, `.if` and `define=` work as for [Verilog-A](verilog-a.md#files-and-macros).
- `N1 nodes module [name=value ...]` places a module and sets its parameters. `.model name module name=value ...` gives a
  set of parameters a name, which can then stand in place of the module.
- There is one node for each bit, in the order of the ports. The highest bit of a vector comes first, as in Verilog.
  Square brackets around the bits of a port are not needed, but if they are there, their number is checked.
- Names of modules and parameters are not case-sensitive in the netlist. If two modules differ only in case, the
  netlist can use neither of them, and the same holds for parameters.
- A module sees the other modules of its file, and those that the file reads with `` `include ``. Other `.hdl` files are
  not visible to it.

`examples/sar_converter.cir` with `examples/sar_converter.v` is a complete example: an analog-to-digital converter whose
logic is Verilog, with capacitors, switches and a comparator around it. In the
[simulator](https://cyberdynecorp.github.io/ohmic/#/simulator), drop the `.v` file into the page, beside the netlist that
names it. `examples/bit_errors.cir` with `examples/bit_errors.v` is a test bench around an analog circuit: it sends random bits
through a slow cable and counts those that arrive wrong.

## Where digital meets analog

A node with nothing but digital pins is digital. Its values are 0, 1 and 0.5 for `x` and `z`, and modules, the
[code models](mixed-signal.md) and the [digital devices of PSpice](pspice-digital.md) can share it. If any other element
is connected, the node is analog, and Ohmic puts a bridge between the pin and the node:

| Pin | On an analog node |
| --- | --- |
| Input | 1 above and 0 below the middle between the two levels |
| Output | The voltage of its level behind 50 Ω. `x` is the middle between the levels, `z` a leakage of 250 kΩ to each of them |
| `inout` | Both. The module sees the voltage of the node, against which its own weak outputs lose |

The levels are 0 V and 5 V. `vhigh=3.3` and `vlow=0` at the element or in `.model` change them for all pins of the module; the
values must be numbers of volts. If a module has a parameter called `vhigh` or `vlow` itself, the netlist cannot set that. In a netlist for
PSpice the levels are those of the nodes `$G_DPWR` and `$G_DGND`, as for `U` devices, unless `vhigh` or `vlow` is given.

Bridges take the usual time of a PSpice interface to change, and a module sees an input at the tick of its precision that is under
way. What it drives arrives 1 ps later. So the delays of the module itself should be larger than these if their order matters.

A digital node that only inputs are connected to is `z`, and gives a warning.

Digital strengths count between modules. Other digital devices know three of them: `strong` and `supply` are their strong one,
`pull` is a little stronger than `weak`, and `large`, `medium` and `small`, which only charges have, count as `weak`.

## Time

- Time starts at 0 in every `.tran`. An `.op`, and every point of a `.dc`, is time 0 of a new run: `initial` blocks run, and
  what has no delay settles. An output that waits for a delay is `x` there. `.ac` and `.noise` use the levels of that state.
- At time 0 each input changes from `x` to its first value. A clock that is high from the start gives `posedge`, and one that
  is low gives `negedge`. A reset that is active from the start therefore works.
- With `uic` in `.tran` nothing is solved before time 0. A node that a source of 5 V holds is still at 0 V there and rises
  just after, as in ngspice, so a module sees 0 first and then an edge.
- Events within one time follow the regions of chapter 11 of the standard: active, `#0`, non-blocking, and then `$strobe`. Where the
  standard leaves the order open, processes run in the order of the text.
- Texts of `$write` appear once their line has ended.
- Texts of `$display` belong to accepted time steps. A step that the analog part rejects is taken back in the module too.
- `$finish` and `$stop` end the analysis, and results up to then are kept.

## What works

| Subject | Supported |
| --- | --- |
| Data | `wire`, `tri`, `tri0`, `tri1`, `wand`, `wor`, `triand`, `trior`, `uwire`, `trireg` with three sizes of charge, `supply0`, `supply1`, `reg`, `integer`, `time`, `real`, `realtime`, `event`, [`wreal`](verilog-ams.md#nets-with-real-numbers); vectors, signed ones too; memories with several dimensions |
| Constants | `parameter`, `localparam`, `specparam`, `` `define ``; overriding by name, by order and with `defparam` |
| Expressions | All operators of the standard, with its rules for widths and signs; bit and part selects, also `[a +: 4]`; concatenation, `$signed`, `$unsigned`, `$time`, `$stime`, `$realtime`; `$clog2` of a constant; `$rtoi`, `$itor`, `$realtobits`, `$bitstoreal`, and the functions for real numbers from `$ln` to `$atanh`; `$port_connected` |
| Random numbers | `$random`, `$dist_uniform` and the other distributions, with the sequences that the standard prescribes |
| Drivers | `assign` and gates with strengths and delays: `and` `nand` `or` `nor` `xor` `xnor` `buf` `not` `bufif0` `bufif1` `notif0` `notif1` `pullup` `pulldown`; delays of nets, `wire #2 a` |
| Switches | `nmos` `pmos` `cmos` `rnmos` `rpmos` `rcmos`, and in both directions `tran` `tranif0` `tranif1` `rtran` `rtranif0` `rtranif1` |
| Primitives | `primitive` with a table, for logic and with a state, also with edges |
| Processes | `initial`, `always`, `begin`, `fork`, `if`, `case`, `casez`, `casex`, `for`, `while`, `repeat`, `forever`, `wait`, `->`, `disable` of any named block or task |
| Assignments | `=` and `<=`, with a delay or an event before and after the sign, also `repeat (2) @(posedge clk)`; `force`, `release`, `assign` and `deassign` in processes |
| Structure | Instances by name and by order, arrays of them, `generate` with `for`, `if` and `case`, functions and tasks, also `automatic`; ports that are expressions, `.x({a, b})` |
| Other scopes | `top.part.q`, `part[2].q` and `block.i`, to read, assign, call, trigger and disable, upwards too |
| Paths | `specify` with delays from inputs to outputs: `=>`, `*>`, edges, `if`, `ifnone`, and 1, 2, 3, 6 or 12 delays |
| Output | `$display`, `$write`, `$strobe`, `$monitor`, their forms with `b`, `o` and `h`, `$timeformat`, `$printtimescale`; all formats, `%v` for strengths and `%m` too, but not `%u` and `%z` |
| Files | `$fopen`, `$fclose`, `$fdisplay`, `$fwrite`, `$fstrobe`, `$fmonitor`, `$fgetc`, `$ungetc`, `$fgets`, `$fscanf`, `$sscanf`, `$fseek`, `$ftell`, `$rewind`, `$feof`, `$ferror`, `$readmemh`, `$readmemb`, `$writememh`, `$writememb` |
| Other system tasks | `$finish`, `$stop`, `$test$plusargs` and `$value$plusargs`, which find nothing, as there is no command line for them |
| Preprocessor | `` `timescale ``, `` `include ``, `` `define `` with arguments, `` `ifdef `` and its relatives, `` `default_nettype ``, `` `unconnected_drive `` |

A file for `$readmemh` is searched beside the Verilog file.

## What does not

These are errors that name the statement and its place:

- `config` and libraries, `$fread`, and the formats `%u` and `%z`, also `%v` and `%m` when reading.
- The modes `a` and `r+` of `$fopen` and their relatives, and reading a file whose name is not constant.
- The time after which a `trireg` loses its charge, and the delay of `tranif0`, `tranif1` and their weaker relatives.
- A delay of a net that is an `inout` pin in the netlist, that a switch in both directions touches, or that is part of another net.
- A part of a signal in the list of ports, `.x(a[0])`, and one signal in two ports.
- Braces around several nets at an `inout` port, `.pad({a, b})`, and `force` for an input of a module: use the net outside.
- Arrays of events.
- `tran` and its relatives between two nodes that are both analog. The voltage at one end could come from the other, so the
  switch would hold its level. Use an `S` element there.
- Names with a backslash and a point, such as `\a.q `, as a part of a longer name, or beside something else that is called `a.q`.
- Names in other modules, where a declaration gives a variable its first value.
- SystemVerilog, such as `logic` and `always_ff`. A file that ends in `.sv` [can have it](systemverilog.md).

These have no effect, which a warning says: checks of times such as `$setup`, `$hold` and `$width`, `pulsestyle_onevent` and its
relatives and `PATHPULSE$` in `specify`, and a `defparam` for a part that does not exist.

## Files that a module reads and writes

A file that a module opens to read is searched beside the Verilog file, as those of `$readmemh`. It is read when the netlist is
loaded, so its name is constant. A module can write files with `$fopen("name.txt", "w")` or `$fopen("name.txt")`. They are in the folder of the netlist or inside it, unless you pass
[`--allow-write`](command-line.md#who-may-write-files). As for the dumps below, only a transient analysis writes them, only `ohmic run` and scripts in the terminal interface do so, and never over a file with
the text of the netlist or of a module. A file with data, such as that of `$readmemh`, can be replaced. Elsewhere, in the
browser too, a warning says that the file is not written.

## Files with the signals of a module

`$dumpfile("name.vcd")` and `$dumpvars` write a value change dump (VCD), which waveform viewers such as GTKWave show. It has
all four states, vectors as vectors, real variables as numbers, instances and named blocks as scopes, and every change at its own time in the precision
of `` `timescale``. `$dumpvars` alone takes everything. `$dumpvars(1, part, clk)` begins with the number of levels, or 0 for
all, and goes on with instances, named blocks and signals of the module where it stands. `$dumpoff`, `$dumpon`, `$dumpall`,
`$dumpflush` and `$dumplimit` work as well.

- All `$dumpvars` have to come at one time, as the file begins with the names. A later one is a warning.
- Memories, events, parameters, and the variables of functions and tasks are not in the file. Naming a memory or a part
  of a signal is an error.
- Only a transient analysis writes the file. Another run or analysis begins it anew.
- `ohmic run`, and scripts in the terminal interface, write the file, relative to the present directory, but only [in the folder of the netlist](command-line.md#who-may-write-files). A file of the netlist
  is never overwritten, a second instance cannot take the file of the first, and only the first point of a sweep writes.
- `ohmic run --no-script`, the server, the browser, the Python package and the results in the terminal interface write no files that a netlist names.
  They say so in a warning.

For the nodes of the circuit, the simulator itself writes such a file: `ohmic run circuit.cir -o waves.vcd`. See
[the command line](command-line.md#value-change-dumps).

## Bounds

A module that never comes to rest at one time, such as `always` without a delay, ends the analysis with an error that names a
statement in it. Sizes are bounded as well, for all modules of a netlist together:

| Limit | On the command line | Server and browser |
| --- | --- | --- |
| Bits of signals and memories | 268 million | 67 million |
| Statements, operators and instances, with everything written out | 4 million | 500,000 |
| Calculations of a module at one time | 200 million | 20 million |

A vector has at most 65,536 bits, and 4096 in a product or quotient. Automatic functions can call themselves about 70 deep. A task that calls
itself is an error, since every call is written out. Nested statements and expressions, together with those of the functions and tasks
that they use, can have 700 levels. What waits for a later time in one module is bounded too: a million assignments, or fewer
if they are wide.

## Checked against Icarus Verilog

Icarus Verilog 12 served to compare, run as a program. `tools/compare_iverilog.py` writes random modules and compares what both print:

| Comparison | Result |
| --- | --- |
| 41 modules kept with the tests: counters, shift registers, a UART, a small processor, memories, races, nets with real numbers, processes, files, random numbers, primitives, switches, strengths, delays of paths, random ones | The same text |
| 2700 random modules with expressions of all operators, widths and signs, and small state machines | The same text for 2698 |

The two others shift: Icarus Verilog cuts an amount of more than 32 bits, and forgets an unknown bit above those that are shown.
Quotients of numbers with more than 64 bits, which Icarus Verilog also gets wrong at times, were compared with Python: 400 of 400 agree.

Other differences, where Ohmic follows the standard: `repeat` with an unknown count does nothing, `c ? a : z` with an unknown `c`
combines both values bit by bit. A `wire` between two `wreal` ports carries the number, as the manual of Verilog-AMS says; Icarus
Verilog keeps one bit of it. `always @(a)` with a `wreal` that begins with 0 does not run at time 0, and in Icarus Verilog it sometimes does. Unknown digits in hexadecimal are `x` if the whole digit is unknown, else `X`.

### Strengths, step by step

`tools/compare_iverilog.py --random` and a check of its own against the rules of clause 7.10 served for nets with strengths. Ohmic keeps the rules in 3000 random
networks of gates, `pullup`, switches and `tran`. Icarus Verilog 12 breaks them in 60 of the first 1000. These are the rules, and where it does:

1. The stronger of two drivers wins, and equal strengths with different values give `x` (7.10.1).
2. An `x` or an unknown control is no single strength but a range: a `bufif1` whose control is `x` gives something between its level and `z` (tables 7-5 to 7-8).
   Behind such a switch, Icarus Verilog gives one level instead of the range, or the other way round (8 networks).
3. Two equal drivers of 0 and 1 leave the whole range between them possible, and a third, weaker one cannot take a part of it away. `Pu0`, `Pu1` and a `StL`,
   which is anything from `z` to a strong 0, together give `65X`; Icarus Verilog says `650`, as if the pulled 1 were gone (20 networks).
4. When a range meets one strength, the levels of the range that are weaker than it vanish, on both sides of `z`, and stronger ones stay (7.10.2 a and b).
   Icarus Verilog sometimes keeps what is beaten (10 networks).
5. A range that goes through a `tran` stays a range, with its weak end. Icarus Verilog loses that end, or again keeps what is beaten (22 networks).

The standard does not say what a `tran` between a `wire` and a `wand` or `wor` does. Ohmic lets each net join the drivers by its own rule; Icarus Verilog
gives `x` on both.

A primitive whose table has two rows for the same inputs with different outputs is wrong by 8.1.4. The first row counts, and a warning names the other one.

### Other points

In these points Icarus Verilog 12 leaves the standard, and Ohmic follows it:

| Subject | Icarus Verilog 12 |
| --- | --- |
| `rnmos`, `rpmos`, `rcmos` | Do not make the strength less |
| Strengths of `wand` and `wor`, and the ranges of strength behind `cmos` | Are lost |
| `` `unconnected_drive ``, ports without a signal, delays of some nets | Have no effect or are refused |
| Primitives with strengths, or with `output reg q = 0` in the list of ports | Are refused |
| `force a = b` | Takes the value of `b` once. By the standard `a` follows `b` |
| Delays of paths to a vector | End the program with an error of its own in some cases |

One thing is simpler here than in the standard: an expression at an input port is calculated with at least the width of the port, so a
carry that the expression alone would lose arrives.

Interpreting costs time. Best of three runs without analog parts on one core of a shared desktop computer:

| Module | Ohmic | Icarus Verilog 12 |
| --- | --- | --- |
| Counter, a million cycles | 0.44 s | 0.33 s |
| Adders made of single gates | 0.90 s | 3.53 s |
| Small processor | 0.25 s | 0.37 s |

In a circuit, every edge at a bridge also needs time steps of the analog side. `examples/sar_converter.cir` has 500 clock periods,
and takes 31,849 time points and about 0.25 s.
