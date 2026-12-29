# Digital modules in SystemVerilog

A file that ends in `.sv` is read as SystemVerilog, the language of IEEE 1800-2017: the part of it in which designs are
written, and the one for [test benches](#test-benches) without classes. All that [Verilog](verilog.md) has works in it too.
In a file that ends in `.v`, the new words stay plain names, so older designs that call a signal `logic` or `do` still work.

The program needs no other one, and `.sv` files work on the command line, on the [server](server.md), in Python and in the
[browser](browser.md). The [tutorial](../tutorial/systemverilog.md) has a lesson about them, and the
[reference](https://cyberdynecorp.github.io/ohmic/docs/reference/systemverilog/) lists every word in short.

## Use

`traffic.sv` has a small state machine:

```verilog
`timescale 1ns / 1ps

package lights;
    typedef enum logic [1:0] {RED, GREEN, AMBER} light_t;
endpackage

module traffic import lights::*; #(parameter int LONG = 3) (
    input  logic clk,
    output light_t light = RED
);
    int count = 0;
    always_ff @(posedge clk)
        if (light != AMBER && count < LONG - 1) count <= count + 1;
        else begin
            count <= 0;
            light <= light.next();
            $display("%0d ns: %s", $time, light.name());
        end
    final $display("the end: %s", light.name());
endmodule
```

The netlist places the module as one in Verilog, with `.hdl` and an `N` element:

```spice
Lights
.hdl "traffic.sv"
Vclk clk 0 pulse(0 5 5n 0.1n 0.1n 4.9n 10n)
N1 clk [s1 s0] traffic LONG=2
R1 s1 0 1k
R0 s0 0 1k
.tran 1n 60n
.save v(clk) v(s1) v(s0)
.end
```

`ohmic run` prints:

```text
note: 15 ns: RED
note: 35 ns: GREEN
note: 45 ns: AMBER
note: the end: RED
Transient: 256 points, time from 0 s to 60 ns
  value      minimum   maximum        last
  v(clk)         0 V       5 V         5 V
  v(s1)   238.095 nV  4.7619 V  238.095 nV
  v(s0)   238.095 nV  4.7619 V  238.095 nV
```

`examples/dual_slope.cir` with `examples/dual_slope.sv` is a complete example: a voltmeter whose integrator, switches and
comparator are SPICE elements, and whose counter, states and digits are SystemVerilog. `examples/converter_bench.cir` with
`examples/converter_bench.sv` is a test bench: it sends bytes over a bus, checks the rules of the bus, and compares the voltage of a
ladder of resistors with what it has sent.

## In a netlist

What the guide to Verilog says about [bridges and levels](verilog.md#where-digital-meets-analog), [time](verilog.md#time),
[files](verilog.md#files-that-a-module-reads-and-writes) and [bounds](verilog.md#bounds) holds here too. These points are new:

- **Ports.** A port of any type with a fixed number of bits has one node for each bit, the highest first: packed arrays,
  packed structures, enumerations and `int` with its 32 bits. The first member of a packed structure has the highest bits.
- A port of type `real` has one node, whose voltage is the number, as a [`wreal`](verilog-ams.md#nets-with-real-numbers) port has.
- An input with two states, such as `input bit a`, reads an unknown level as 0.
- An unpacked array has one list of nodes for each element, the leftmost first: `N1 [a1 a0] [b1 b0] part` for `input logic [1:0] x [0:1]`. An array of
  real numbers has one list with a node for each.
- An interface cannot be a port of the module that the netlist places, only of modules inside.
- A parameter that is a type keeps its default, as the netlist can only give numbers.
- `.hdl` files do not see each other. A package comes with `` `include `` into the file that needs it; such files often end in `.svh`, and
  the page takes them as tabs too.
- `final` runs when a transient analysis has ended, at its last time point or at `$finish`. It does not run after `.op`, `.dc` and the other analyses.
- `unique`, `unique0` and `priority` give a warning with the time in the netlist, once a time step is accepted.

Modules in `.sv`, `.v`, `.vams` and `.va` files can stand in one netlist and share its nodes. One file has one language: a `.vams` file does
not have the new words, and a `.sv` file has no analog blocks.

## What works

| Subject | Supported |
| --- | --- |
| Types | `logic`, `reg`, `bit`, `byte`, `shortint`, `int`, `longint`, `integer`, `time`, `real`, `realtime`, `event`, `signed` and `unsigned`; `var`; nets of a type, `wire state_t s`; `nettype` of real numbers |
| New types | `typedef`, `enum` with ranges such as `A[4]` and with `first`, `last`, `next`, `prev`, `num`, `name`; `struct` and `union`, packed and unpacked, nested; `type(expression)` |
| Arrays | Several packed and unpacked dimensions, `[8]` for `[0:7]`; slices; assigning and comparing whole arrays and structures; `$bits`, `$size`, `$left`, `$right`, `$low`, `$high`, `$increment`, `$dimensions`, `$unpacked_dimensions` |
| Values | `'0` `'1` `'x` `'z`; patterns `'{1, 2}`, `'{a: 1, default: 0}`, `'{4{0}}`; times, `10ns`; casts to a type, a size or a sign, `state_t'(2)`, `5'(x)`, `signed'(x)`; streams `{<<8{x}}` and `{>>{x}}` |
| Processes | `always_ff`, `always_comb`, `always_latch`, `final`, `@(posedge clk iff ready)`, `@(edge clk)` |
| Statements | `unique`, `unique0` and `priority` for `if` and `case`; `case ... inside`; `for` with variables of its own; `foreach`; `do while`; `break`, `continue`, `return`; variables in every block; names behind `end` |
| Operators | `++`, `--`, `+=` and the others as statements; `==?` and `!=?`; `inside` with ranges; `->` and `<->` |
| Functions | `void`, defaults, arguments by name, `input`, `output`, `inout`, `ref`, `automatic` and `static` variables; functions for constants; `$clog2`, `$countones`, `$onehot`, `$onehot0`, `$isunknown` |
| Packages | `package`, `import p::x` and `import p::*`, also in the head of a module, `p::x`; declarations outside of modules, `$unit::x` |
| Interfaces | With ports, parameters, functions, tasks and processes; `modport`; arrays of them; as ports of modules inside, one element of an array too |
| Structure | `.name` and `.*` for ports; `parameter type`; parameters without the word `parameter`, and without a default; `localparam` arrays; arrays of instances, `k x [4]`; arrays as ports; `generate` without the word |
| Preprocessor | Defaults of macro arguments, two accents grave that join words, `` `__FILE__ ``, `` `__LINE__ ``, `` `undefineall `` |

## Test benches

A test bench drives a design and says by itself whether it is right. A run with a failed test is a failed run:

```verilog
module bench;
    logic clk = 0;
    logic [3:0] count = 0;
    always #5 clk = ~clk;
    always_ff @(posedge clk) count <= count + 1;

    initial begin
        #23 two: assert (count == 2) else $error("count is %0d", count);
        $finish;
    end
endmodule
```

### Assertions and messages

`assert`, `assume` and `cover` check a condition where they stand. Behind the condition comes what happens if it is true, and behind `else` what
happens if it is 0, `x` or `z`. Without an `else` a failure is an error with the name, the place and the time.
`assert #0` counts only when all signals have settled at this time, and `assert final` at the end of the time. So neither sees the short wrong values
that logic has while it settles. Their actions can only be `$display`, `$info`, `$warning`, `$error` and `$fatal`, and show the
values from the moment of the check. An assertion can also stand outside of procedures; it then looks whenever something in it changes.

| Task | Effect |
| --- | --- |
| `$info` | A text with place and time |
| `$warning` | A warning; the run is good |
| `$error` | An error; the simulation goes on, and the run has failed |
| `$fatal` | An error that also ends the simulation, like `$finish`. The first argument may be 0, 1 or 2, and changes nothing |

Outside of procedures these four speak while the netlist is loaded, for example about parameters that do not fit. `$error` and `$fatal` are
then mistakes of the netlist. At the end of the simulation a line for each `cover` says how often it was true.

Who asks learns of a failed test:

| Interface | Failed test |
| --- | --- |
| Command line | A message `error:`, and exit code 1. The results are there all the same |
| `--json` | `"status": "failed"`, and an entry in `warnings` with `"severity": "error"` |
| Script (`.control`) | An error; the script goes on, and the exit code is 1 |
| Server | An entry in `warnings` with `"severity": "error"`. The job is `done` |
| Python | The warning `FailedTestWarning`, and `failures` of the analysis |
| Rust | `SimWarning::Failure`, for which `is_failure()` is true |
| Page | An error among the messages |

An analysis shows at most 1000 failed tests and 1000 warnings.

### Strings, lists and maps

| Subject | Supported |
| --- | --- |
| `string` | Assigning, joining, repeating, comparing, `s[i]`, `s.len()`; `getc`, `putc`, `substr`, `toupper`, `tolower`, `compare`, `icompare`, `atoi`, `atohex`, `atooct`, `atobin`, `atoreal`, `itoa`, `hextoa`, `octtoa`, `bintoa`, `realtoa`; `$sformatf`, `$sformat` |
| Dynamic arrays | `int d[]`, `new[n]`, `new[n](old)`, `size`, `delete` |
| Queues | `int q[$]`, `int q[$:7]`; `q[$]`, `q[1:$]`, `{q, x}`; `push_back`, `push_front`, `pop_back`, `pop_front`, `insert`, `delete`, `size` |
| Associative arrays | `int m[string]`, `int m[int]` or another type of integers, but not `[*]`; `num`, `size`, `exists`, `delete`, `first`, `last`, `next`, `prev`; patterns with `default` |
| Methods of all of them | `find`, `find_index`, `find_first`, `find_last` and their `_index`, `min`, `max`, `unique`, `unique_index`, `sort`, `rsort`, `reverse`, `shuffle`, `sum`, `product`, `and`, `or`, `xor`, with `with (item > 3)` |
| Loops | `foreach` over each of them, also nested |
| `%p` | Shows a value of any type as a pattern: `'{1, 2}`, `'{"a":5}`, `'{a:0, b:-3}` |

They can be elements and members of each other, and arguments of functions and tasks. Reading an element that is not there gives the
usual value of its type, writing one beyond the end of a queue changes nothing. Neither gives a warning.
`wait (q.size() > 0)` waits for a list. An event such as `@(q)` cannot, and neither can they be a port of the module that the netlist places.
One list has at most 4194304 elements.

### Processes

| Subject | Supported |
| --- | --- |
| `fork` | `join`, `join_any`, `join_none`; `wait fork`, `disable fork`, `disable` of a named `fork` |
| `mailbox`, `mailbox #(type)` | `new(size)`, `put`, `get`, `peek`, `try_put`, `try_get`, `try_peek`, `num` |
| `semaphore` | `new(keys)`, `put`, `get`, `try_get` |
| `process` | `process::self()`, `status`, `kill`, `await`, `suspend`, `resume` |
| Random numbers | `$urandom`, `$urandom(seed)`, `$urandom_range(most, least)`, and those of [Verilog](verilog.md) |

What a `join_none` starts runs when the process that started it waits or ends, not before. Each copy of a process has its own
`automatic` variables, so a loop hands its number over like this:

```verilog
for (int i = 0; i < 3; i++) begin
    automatic int k = i;
    fork
        #(k + 1) $display("part %0d", k);
    join_none
end
wait fork;
```

- An `automatic` variable that several processes have can stand in `wait (...)`, but not in an event `@(...)`, on the left of `<=`, in `force`, `$strobe`
  or `$monitor`. These are errors. A `static` variable, or one of the module, can do all that.
- `disable` of a block or task ends all that run in it, with what a `fork` in it has started.
- A process that `suspend` holds misses events. After `resume` it waits for the next one, while a condition or a delay that has come true lets it go on at once.
- `join_any` and `join_none` cannot use a `ref` argument of the task around them, as the standard says.
- `get` of a mailbox without a type ends the run with an error if the message has another type. Numbers of the same width fit each other.
- A semaphore serves its processes in the order in which they came. One that wants many keys is not passed by one that wants few.
- At most 65536 copies of processes run at once, and a run makes at most 1048576 objects.
- Each run of a netlist has the same random numbers. `$urandom(seed)` begins the row that belongs to this seed. The numbers are not those of other simulators.

### Programs and clocking blocks

A clocking block says when a test bench looks at signals and when it drives them, so that it does not run into the design:

```verilog
default clocking bus @(posedge clk);
    default input #1step output #2ns;
    input  ready, back;
    output data, valid;
endclocking

initial begin
    ##1 bus.valid <= 1;
    bus.data <= 8'h21;
    @(bus) $display("%h", bus.back);
end
```

| Subject | Supported |
| --- | --- |
| Clocking block | `input`, `output` and `inout`, also with `= expression`; skews `#1step`, `#0` and constant times; `default input ... output ...`; in modules, programs and interfaces; `clocking name` in a `modport` |
| Its event | `@(bus)`; also in lists of events |
| Drives | `bus.data <= x`, `bus.data <= ##2 x`, also for nets, elements and members |
| Default | `default clocking`, and with it `##n` and `##0` in front of a statement |
| `program` | Ports, variables, functions, tasks, `initial`, `final`, clocking blocks; `$exit` |

- `#1step` gives an input the value from before the present time, `#0` the one when all signals have settled, and `#3ns` that of 3 ns before.
- A drive at the time of the event happens at this time plus the skew. At any other time it waits for the next event.
- The processes of a program run when the modules have settled, so `@(posedge clk)` in a program sees what the edge has changed.
- The simulation ends when every `initial` of every program has ended. What they have started with `fork` ends with them.
- Modules cannot read what is in a program. A program has no `always`, no instances, and here also no `assign`.
- A clocking block with an edge as its skew, `input posedge #1 x`, and `global clocking` are errors.

### Assertions over time

`assert property` checks something at every event of a clock, beside all processes:

```verilog
default clocking @(posedge clk); endclocking
default disable iff (reset);

property answered(most);
    request && !grant |-> ##[1:most] grant;
endproperty

in_time: assert property (answered(3)) else $error("no grant for %0d", $sampled(id));
stays:   assert property (valid && !ready |=> valid && $stable(data));
cover property (request ##1 request);
```

| Subject | Supported |
| --- | --- |
| Statements | `assert property`, `assume property` (checked like `assert`) and `cover property`, with a name and actions, in modules, interfaces, programs and `generate` |
| Clock | One event at the start, `@(posedge clk)` or a clocking block, or the `default clocking` |
| Turned off by | `disable iff (condition)`, `default disable iff` |
| Properties | A sequence, `a \|-> p`, `a \|=> p`, `not` in front of a sequence, `p and q`, `if (c) p else q`, `weak(...)` |
| Sequences | A condition, `##n`, `##[m:n]`, `##[m:$]`, `##[*]`, `##[+]`, `[*n]`, `[*m:n]`, `[*m:$]`, `[*]`, `[+]`, `[->n]`, `[=n]` also with ranges, `c throughout s`, `s or t` |
| Names | `sequence` and `property` with arguments, declared before their use in the same module |
| Values from before | `$past(x)`, `$past(x, n)`, `$past(x, n, condition)`, `$rose`, `$fell`, `$stable`, `$changed`, `$sampled` |

- Conditions see the values from just before the clock's event, except that inputs of the clocking block that is the clock have their sampled values.
  An action runs after the design has settled and sees present values. `$sampled(x)` gives there what the assertion has seen.
- An action cannot wait. `$rose` and its relatives work only in assertions and their actions.
- `disable iff` looks at present values, also between two events. What it turns off neither holds nor fails, so no action runs.
- An implication whose left side is not found holds. For `assert` its first action runs then too, and `cover` does not count it.
- A sequence that waits for ever, as in `##[1:$] ready`, does not fail at the end of the simulation. `strong` and `s_eventually`, which would, are errors.
- One sequence can have 4096 events, and one assertion can follow 65536 starts at once. More is an error.

## Checks that Verilog does not have

These are errors:

- Two processes that set one variable, if one of them is an `always_ff`, `always_comb` or `always_latch`. The declaration can give the first value.
- A variable that `assign` or an output drives, and that something else sets too.
- A delay, an event or a `fork` in `always_comb`, `always_latch`, `final` or a function.
- A number for an enumeration without a cast, and a structure or array of another type.
- A name of an enumeration whose value does not fit into its bits, or is that of another name.
- Setting an input of a `modport`, or naming what it does not list, also a function or task.

These are warnings:

- An `always_comb` that lets a variable keep its value in some branch, which would be a latch, and an `always_latch` that never does.
- A `unique` or `priority` statement whose branches do not fit as it says, while the simulation runs.
- A variable in a block that gets its value once, before the simulation, although it looks as if each round set it: `int x = 5;` in a module's `initial` block, without `automatic`.
- A result of a function that nobody uses, without `void'(...)`.

## What does not

These are errors that name the statement and its place:

- What test benches need: classes, `covergroup`,
  `->>`, `rand`, `$cast`, and functions of other languages by `import "DPI-C"`.
- In assertions: `intersect`, `within`, `first_match`, `until`, `nexttime`, `always`, `s_eventually`, `strong`, `implies`, `iff`, `case`, `accept_on` and their
  relatives; variables and statements in a sequence; a second clock; `or` and `not` for what is no plain sequence; a sequence that can be found without any
  event, `a[*0:2]`; `assert property` inside a procedure, `expect`, `restrict`, `cover sequence`; `triggered` and `matched`; sequences and properties in packages.
- Associative arrays with keys of any type, `[*]`; `srandom`, `get_randstate` and `set_randstate` of a process.
- `chandle`, `shortreal`, `tagged` unions, `let`, `bind`, `export`, `alias`, `checker`, and `extern`.
- `++` and `--` inside expressions, and assignments there: write them as statements.
- A `typedef` before the type is known, and `$` in a range of `inside`.
- Real numbers as members of structures.
- Patterns for unions, and patterns as the target of an assignment.
- Slices of unpacked arrays that begin at a place which is not constant, `a[i+:2]`; unpacked arrays and structures in a stream that is assigned to; and `{a, b}` for an unpacked array: write `'{a, b}`.
- `next` and `prev` with a number of steps that is not constant, and members or methods of what a function returns, `f(x).name()`: use a variable in between.
- `$countbits`, `$typename`, and `triggered` of an event.
- `virtual` interfaces, names for expressions and lists of arguments in a `modport` (`import read` works, `import task read(...)` does not), arrays of interfaces as one port, and unpacked arrays as ports of arrays of instances.
- Modules inside modules.
- Parameters that are unpacked arrays. A `localparam` can be one, but only the running simulation reads it, not a width or a `generate`.
- Texts made from the arguments of a macro, `` `"x`" ``.
- Functions with `output`, `inout` or `ref` arguments inside expressions, `ref` for an element whose number is not constant, tasks that call themselves, and functions that do so and give something back by their arguments.
- What [Verilog](verilog.md#what-does-not) does not have either.

An `interface` or a package that is in none of the files is an error too, of course: Ohmic does not search folders.

## Checked against Icarus Verilog and Verilator

Icarus Verilog 12 and Verilator 5.020 served to compare, run as programs. Icarus Verilog knows only a part of the language, and Verilator
only 0 and 1. So each comparison is with those that know what a module uses. `tools/compare_systemverilog.py` makes them:

| Comparison | Result |
| --- | --- |
| 51 modules kept with the tests, each for a part of the language | 2 like both programs, 5 like Icarus Verilog, 26 like Verilator, 18 calculated by hand or, for `properties_random.sv`, by a script |
| Random modules with integers, structures, arrays, enumerations, functions and state machines, 840 beside Verilator | The same text for 837. In the other three, Verilator loses bits in a cast of a shifted part: `20'(p >> 1)` for `48'h4ff98f3b8f3b` is `dc79d`, and it gives `5c79d`; `byte'(p[0] >>> 12)` for `16'hb5b0` is 11, and it gives 0 |
| 200 random modules with queues, arrays and strings, beside Verilator | The same text for 196. Verilator stops with an internal error at the other four, where two equal texts are joined, `{"k0", "k0"}` |
| 200 random modules with forks, beside Verilator | The same lines at each time for all |
| 6000 random properties, beside their definition in annex F of the standard, calculated by `tools/check_properties.py` | The same 134421 results, of which 50774 are failures |

The first lines of each module say with which programs it agrees, and why not with the others. Where the programs differ, the text of the
standard decided:

| Subject | Ohmic and the standard | The other program |
| --- | --- | --- |
| A change of one member or element, `s.a = 1` or `m[2] = 1`, that `always_comb` or `assign` reads | Runs it again (9.2.2.2.1) | Verilator 5.020 misses some of these changes |
| A stream that is shorter than its target, `x = {<<8{a}}` | Stands at the left end, with zeros at the right (11.4.14.3) | Verilator puts it at the right end |
| `{<<3{x}} = y`, where the last slice is shorter | Reverses the reading, so that `{<<3{x}}` is `y` afterwards (11.4.14.3) | Verilator cuts the slices of `y` from its right end |
| `enum logic signed [2:0] {A = -1, B}` | `B` is 0 (6.19) | Verilator calls it an overflow |
| `$time` between two ticks | Rounds (20.3.1) | Verilator cuts |
| The delay in `y <= #2ns 1` | Counts (9.4.5) | Verilator ignores it |
| A member with two states in a packed structure that also has four-state members | Reads as 0 where it was never set (7.2.1) | Icarus Verilog gives `x` |
| Keys of a map with a sign, and `sort` of negative numbers | In the order of the numbers (7.8, 7.12.2) | Verilator takes them as numbers without a sign |
| Parts of a `join_none` | Begin when the parent waits or ends (9.3.2) | Verilator starts them at once |
| A process that `fork` starts in a loop, with an `automatic` variable of the block | Has the variable of its own round (6.21) | Verilator shares one among all |
| Two processes that wait for the only key of a `semaphore` | One gets it (15.3) | Verilator gives it to both |
| Two `automatic` functions that call each other | Each call has its own variables (13.4.2) | Verilator mixes them up |
| `program` | Runs behind the design, and ends the simulation (24) | Verilator takes it as a module |
| `disable iff` | No action runs for what is turned off (16.12) | Verilator runs the one for success |
| `5 + 4'b10xz` in an `int` | All bits unknown, so 0 (11.4.3) | Icarus Verilog keeps the known upper bits |

Things that only follow from the text of the standard, such as `x` and `z` in nets of a type of one's own, were calculated by hand.
