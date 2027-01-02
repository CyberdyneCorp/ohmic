# Modules with analog and digital parts

One module can have both halves: `analog` blocks as in [Verilog-A](verilog-a.md), and `assign`, `always` and `initial` as in
[digital Verilog](verilog.md). The language is that of the Verilog-AMS Language Reference Manual 2.4. Files of this kind end in `.vams`.
They work on the command line, on the [server](server.md) and in the [browser](browser.md).

## Use

`charger.vams` switches a current on with a clock, and off when a voltage is reached:

```verilog
`include "disciplines.vams"
`timescale 1us / 1ns

module charger(clk, out, busy);
    input clk;
    inout out;
    output busy;
    electrical out;
    reg busy;
    integer pulses;
    parameter real full = 4.0;
    parameter real current = 1m from (0:inf);

    initial begin busy = 0; pulses = 0; end

    always @(posedge clk)
        if (V(out) < full) busy <= 1;

    always @(cross(V(out) - full, +1)) begin
        busy <= 0;
        pulses = pulses + 1;
        $display("full at %0.3f us, pulse %0d", $realtime, pulses);
    end

    analog begin
        I(out) <+ -current * transition(busy, 0, 100n);
        @(posedge busy) $strobe("charging from %.3f V", V(out));
    end
endmodule
```

The netlist places it like every other module:

```spice
A charger that stops at 4 V
.hdl "charger.vams"
Vclk clk 0 pulse(0 5 5u 10n 10n 5u 40u)
N1   clk cell busy charger current=2m
C1   cell 0 10n
R1   cell 0 10k
.tran 0.1u 100u
.meas tran top max v(cell)
.save v(cell) v(busy)
.end
```

`ohmic run` prints this:

```text
note: charging from 0.000 V
note: full at 27.369 us, pulse 1
note: charging from 3.362 V
note: full at 48.977 us, pulse 2
note: charging from 2.797 V
note: full at 92.313 us, pulse 3
Transient: 1220 points, time from 0 s to 100 µs
  value    minimum    maximum       last
  v(cell)      0 V  4.00628 V  3.71332 V
  v(busy)        0          1          0
Measurements
  top  4.00628
```

By hand: 2 mA into 10 kΩ and 10 nF head for 20 V with 100 µs. From 0 V, 4 V are reached after 100 µs · ln(20 / 16) = 22.314 µs. The current
begins 55 ns after 5 µs, as the clock needs 5 ns to its middle and the ramp has its middle after 50 ns.

- `N1 nodes module [name=value ...]` names the module directly, or a `.model` of it. A digital port takes one node for each bit, the
  highest first, and an analog port one for each element.
- A `.vams` file with nothing but analog modules is read as Verilog-A, whose modules need a `.model`. Analog code that waits for
  `posedge` or `negedge`, or a port of `logic` or another discrete discipline, is enough to make a module mixed.
- `m` other than 1 is an error for these modules. Place several.
- A module without ports takes no nodes: `N1 testbench`. `.print`, `.save` and `.meas` name its nodes `v(n1#node)`.
- `$info`, `$warning`, `$error` and `$fatal` work in both halves. After an `$error` the run has failed, and `ohmic run` ends with exit code 1, as
  [in SystemVerilog](systemverilog.md#test-benches). So a test bench can report its result to a script.

`examples/mixed_converter.cir` with `examples/mixed_converter.vams` is a larger example: a converter with 8 bits, made of a comparator with both
halves, digital logic and an analog output, around a capacitor array of SPICE elements. The
[second half of the course on Verilog-AMS](../tutorial/verilog-ams/mixed-simulation.md) teaches all this step by step.
The lesson on the [timer 555](../tutorial/verilog-ams/timer-555.md) gives a model in Verilog-A a digital latch, and a test bench without ports that
checks it. `examples/timer555_bench.cir` runs the full one.
The lesson on [how good a converter is](../tutorial/verilog-ams/sar-adc.md) has a model with ten bits and random errors, and benches that calculate its
nonlinearity and effective bits. `examples/sar_adc_10b.cir` runs the full one, and `examples/sar_adc_analysis.py` reads the file that it writes.
The lesson on [a loop that locks](../tutorial/verilog-ams/pll.md) builds a PLL from a detector, a charge pump, a filter, an oscillator and a divider.
`examples/pll_cp_intn.cir` has one for 100 MHz, whose bench fails if the loop does not lock.
The lesson on [a converter that regulates its output](../tutorial/verilog-ams/buck-converter.md) gives a buck converter dead time, a digital PID controller
and an averaged model for `.ac`. `examples/buck_sync_digital.cir` runs the full one with its bench, `examples/buck_averaged.cir` calculates its phase margin,
and `examples/buck_loop.cir` measures it in the switching converter.

The timer 555, the op-amp 741, the converter, the PLL and the buck converter belong together: each has a model and a bench or netlists in `examples`, a lesson,
and a place with knobs on the [front page](https://cyberdynecorp.github.io/ohmic/#chips).

A digital event ends a time step, and a few short steps follow it. So a PWM that counts a clock of 10 MHz costs much more time than one that waits
from edge to edge with `#(duty * step)`: `examples/buck_fast.cir` is the buck converter in this form.

## Which half owns what

| Object | Belongs to |
| --- | --- |
| Net of `electrical` or another continuous discipline | The analog half |
| `reg`, and nets of `logic` or without a discipline that digital code uses | The digital half |
| `integer` and `real` | The half that assigns them |

A variable that both halves assign is an error, which names it at both places. Reading works across the border:

| In digital code | In analog code |
| --- | --- |
| `V(a)`, `V(a, b)`, `I(a, b)` and other access functions | Nets, `reg`, `integer` and `real`, with bit and part selects |
| `integer` and `real` that analog code sets | Digital expressions such as `!d`, `count + 1` and `bus[2:1]` |
| `@(cross(...))`, `@(above(...))`, `@(timer(...))`, `@(absdelta(...))` | `@(posedge d)`, `@(negedge d)`, `@(d)` |
| `$abstime`, `$temperature`, `$vt` | `$realtime` |

Bits that are `x` or `z` have no analog value. An analog statement that reads one ends the analysis with an error. `d === 1'bx` and
`d !== 1'b1` are always allowed, so a statement can ask first. An operand of `===` that is calculated needs parentheses there: `(a + b) === 3`.

The digital half works out `~b`, `|b` and `{a, b}` for analog code, with the width of the operands. So `~b` with four bits lies between 0
and 15, also where digital code would widen `b` to an integer first.

What analog code sets is 0 before the first operating point. `always @(x)` therefore runs at time 0 if `x` has another value there.

## Time

- An `always @(cross(...))` runs at the time of the crossing, as exactly as [in Verilog-A](verilog-a.md#events-and-waveforms).
- An oscillator such as `always @(cross(sin(2.0 * 3.14159265 * phase), +1))` with `phase = idtmod(f, 0, 1)` in the analog half loses no period, however long the
  steps of `.tran` are. The guide of Verilog-A says [what bounds the step](verilog-a.md#oscillators-and-the-time-step), and where it cannot.
- A probe without such an event has the value of the last point that was calculated. `assign d = V(a) > 1` and `wait (V(a) > 1)` therefore notice
  a crossing at the next point after it, up to one time step late. Use `cross` or `above` where the time matters.
- `always @(absdelta(V(a), 0.1))` runs at the first point where `V(a)` is more than 0.1 V from its value at the last such event. It makes no
  points of its own, as the manual says. The optional arguments are the least time between two events, the least change after which a turn of the
  curve counts as well, and what enables it. Without the second of them a turn does not count.
- Digital changes reach the analog half at a corner of the solution. A jump takes the shortest time step; `transition` gives it a slope.
- `$abstime` is the time of the point. Digital code runs in ticks of `` `timescale ``, so `$realtime` there is the last tick before it. A fine
  precision keeps the two close.
- A time step that is taken back leaves no trace in either half.
- Halves that wake each other without an end at one time stop the analysis with an error.

An operating point alternates between the halves until neither changes the other. If that never happens, as with
`assign d = ~(V(a) > 1)` and `V(a) <+ d ? 2 : 0`, the analysis ends and says so. In each round the digital half begins anew, and the
events that the analog half has found so far happen in their order. So a chain of events that goes back and forth at time 0 counts with its result only.

| Analysis | With mixed modules |
| --- | --- |
| `.op`, `.tran` | Both halves run |
| `.dc` | Both halves run. The digital one begins anew at each point, so it does not know the points before |
| `.ac`, `.noise`, `.tf`, `.disto`, `.sp`, `.pz` | Small signals of the analog half, with the digital one as the operating point left it |
| `.sens` | Error if a variable is kept for an event or for the other half |
| `.pss`, `.pnoise`, `.hb` | Error if there is a digital half. Without one, as [in Verilog-A](verilog-a.md#modules-inside-modules) |

## Hierarchy

Modules place each other in any direction, analog ones in digital ones and the reverse, with ports and parameters by name or by order,
and in `generate` loops. The whole hierarchy becomes one device: nets that are connected are one node.

A net without a discipline that only connects instances gets that of the ports at it, and is analog as soon as one of them is. Other
disciplines than `electrical` and `logic` can be declared. Continuous ones need one discipline on both sides of a port, or a rule for it.

If nothing in the hierarchy is digital, the element is an ordinary analog device, and periodic analyses work. In a `.va` file the same modules can also be
[placed with a `.model`](verilog-a.md#modules-inside-modules), and `.step`, `.sens` and `alter` reach their parameters. Two ports of an instance may be at one
node there, and `aliasparam` works.

## Where a digital port meets an analog net

Without `connectrules`, each digital port gets the bridge that the [pins of a digital module](verilog.md#where-digital-meets-analog)
have in the netlist, at the outside and inside the hierarchy. `vhigh` and `vlow` at the element set the levels.

`connectrules` choose modules of your own for the places inside the hierarchy:

```verilog
connectmodule to_analog(d, a);
    input d;  output a;
    logic d;  electrical a;
    parameter real high = 5, rise = 1n, ohms = 50;
    electrical source;
    analog begin
        V(source) <+ transition(d === 1'b1 ? high : 0, 0, rise);
        I(source, a) <+ V(source, a) / ohms;
    end
endmodule

connectmodule to_digital(a, d);
    input a;  output d;
    electrical a;  logic d;  reg d;
    parameter real threshold = 2.5;
    initial d = V(a) > threshold;
    always @(cross(V(a) - threshold, +1)) d = 1;
    always @(cross(V(a) - threshold, -1)) d = 0;
endmodule

connectrules low_voltage;
    connect to_analog  #(.high(1.2), .ohms(1k));
    connect to_digital split #(.threshold(0.6));
endconnectrules
```

- The first rule fits whose directions and disciplines are those of the place. If none does, that is an error, and if a later one with another module does as well, a warning. A rule can give other disciplines:
  `connect to_analog input logic18, output electrical;`.
- `merged`, which is the default, places one module for all digital ports of one kind at a net. `split` places one for each. Here two inputs at a net load
  it once with `merged`. A net that is driven from both sides always gets one module for each port.
- `connect a, b resolveto c;` chooses the discipline of a net where several meet, and `resolveto exclude` forbids it. If several rules fit, the first
  counts, with a warning if they say different things.
- The rules hold inside the module that the netlist places. Its own digital ports keep the bridges of the netlist, as SPICE nodes have no discipline.

## Nets with real numbers

A net of the kind `wreal` carries a real number in place of a level. A part of an analog system described with them needs no matrix, and
its numbers change only at events:

```verilog
module modulator(input clk, input wreal x, output wreal level, output wreal y);
    parameter real gain = 0.5;
    real s;
    initial s = 0;
    assign level = s;
    assign y = s > 0 ? 1.0 : -1.0;
    always @(posedge clk) s = s + gain * (x - y);
endmodule
```

`examples/sigma_delta.cir` has this modulator beside the same one with an operational amplifier, a capacitor and a latch. Each one alone, over 20 ms
with 20,000 clocks, took 0.3 s with numbers and 2.3 s as a circuit (CPU time, the least of several runs on one core of a shared
desktop computer).

`.v` files can have such nets as well.

| Subject | Rule |
| --- | --- |
| Declaration | `wreal a;`, `wreal a = 2 * b;`, `input wreal a`, `output wreal a`. `wire real a` and ports that are `real` mean the same |
| Several numbers | `wreal [1:0] a;` and `wreal a [0:1];` are both arrays of numbers. A port is written the first way, and takes one node for each number, the left one first |
| Value | 0 until a driver gives another one. `always @(a)` waits for a change; `posedge` is an error |
| Drivers | One: `assign`, with one delay at most, or an output. A second one is an error, as in the manual (6.5.3) |
| `wire` | A `wire` at a `wreal` port becomes a `wreal`, through any number of modules (3.7). Other kinds of nets, and levels at such a port, are errors |
| Bits | `$realtobits` and `$bitstoreal` carry a number over 64 wires. `$itor(q)` makes a number of a level or a vector |
| `nettype real name;` | A name for `wreal`, from SystemVerilog |
| Analog code | Reads the net like a `real`, for example in `transition(a, 0, 1n)` |

`` `wrealZState `` and `` `wrealXState `` are in no manual, but in many models. Here they mean:

- `` `wrealZState `` is no number: the driver leaves the net to others. A module that uses it may give a net several drivers. One number
  counts, and none leaves the net at `` `wrealZState ``. Two numbers at the end of a point of time, even equal ones, end the analysis with an error, because no
  public document says what the result is.
- `` `wrealXState `` is a value that is not known. A calculation with either of them has it as its result.
- `===` and `!==` ask for them. `==` with one of them is an error, as nothing is equal to them. `$display` writes `z` and `x`.
- Results show 0 at a node without a number, and there is one warning for each node. An analog node cannot be without a number, so that ends the analysis.

### In the netlist

A node with nothing but `wreal` pins has a number. `v(a)` shows it in `.print`, `.meas`, `.save`, plots and all files; a VCD file has
it as a `real`. The [code models for real numbers](mixed-signal.md) can share the node. A node cannot have levels and a number, and it has one driver.

Any other element at the node makes it analog, and Ohmic puts a bridge between the two:

| Port | On an analog node |
| --- | --- |
| `input wreal` | The voltage to ground. The module gets a new number at the first point of the solution where the voltage has moved by more than `vdelta`, which is 1 mV. Whenever the module runs for another reason, such as a clock, it reads the exact voltage of that time |
| `output wreal` | A voltage source without resistance. It goes to a new number in 0.1 ns |
| `inout wreal` | Error, as a net has one driver |

`vdelta=10m` at the element or in `.model` sets the distance, and 0 sends the voltage of every point. Each number that leads to an analog node is a corner of
the solution. A module that only calculates `y = 2 * a` between two analog nodes is therefore slow: use a larger `vdelta`, or a
controlled source. Clocked modules cost a few points for each clock.

The same holds for a number that follows a voltage inside the module, as in `assign w = 2.0 * V(a);`. If `transition(w, 0, 1n)` leads it back to the analog half, each
point starts a new slope, and a run can come to no end. Let the number change in steps, with `always @(absdelta(V(a), 10m))`.

What a module gives arrives 1 ps later, as levels do. At an operating point the numbers and the voltages are calculated in turn until they
stay. A loop with a gain of up to about 0.9 comes to rest that way. One with more
ends with an error, and can start with `uic`.

Inside a module the same bridges stand where such a port meets an `electrical` net. With `connectrules`, a rule fits if its digital port is a `wreal`
as well:

```verilog
connectmodule to_number(input electrical a, output wreal r);
    parameter real step = 0.01;
    real s;
    assign r = s;
    always @(absdelta(V(a), step)) s = V(a);
endmodule
```

## What does not work

These are errors with the place, besides what [Verilog-A](verilog-a.md) and [digital Verilog](verilog.md#what-does-not) leave out:

- `nettype` with a function of its own (`with`) or of another type than `real`, and `interconnect`.
- Parts of a `wreal` array at a port, unless they are one name with an index or a range, and numbers in `{a, b}`.
- `paramset`, `aliasparam` and parameters that are strings, in files with digital parts.
- Names inside other modules, such as `x1.gain`, in analog code. Digital code can use them, and read voltages there with `V(x1.out)`, but no flows.
- The flow through a port, `I(<p>)`, of an instance inside.
- A digital function in analog code; write `analog function`. A digital array with several analog indices, and `&`, `|`, `^` and `~` that mix values of both halves.
- `initial_step` and `final_step` in digital code, where the manual does not allow them. Use `initial`.
- Braces around analog and digital nets together at a port, and vectors as ports of a `connectmodule`.
- A second `connectrules` in a file, and what looks at drivers, such as `driver_update` and `$driver_count`.

## Bounds

The [bounds](verilog.md#bounds) of digital modules hold for both halves together, and the ones of
[Verilog-A](verilog-a.md) for the analog half.

## What was checked

- The converter gives all 256 codes, each from a voltage in the middle of its step, in the program and in the WebAssembly module of the browser, which ran under Node.js. With an ideal comparator
  input the codes change within a hundredth of a step of the ideal edges. The 1 fF of the example takes one part in 2500 from the capacitors, a tenth of a step.
- The digital half of a module gives the same text as Icarus Verilog 12, which got the voltages as a stimulus.
- Bridges inside the hierarchy give the same numbers as the same circuit written as a netlist.
- Other numbers follow by hand. No other simulator with Verilog-AMS was at hand to compare with.
