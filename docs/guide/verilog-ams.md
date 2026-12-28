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

`examples/mixed_converter.cir` with `examples/mixed_converter.vams` is a larger example: a converter with 8 bits, made of a comparator with both
halves, digital logic and an analog output, around a capacitor array of SPICE elements. The
[second half of the course on Verilog-AMS](../tutorial/verilog-ams/mixed-simulation.md) teaches all this step by step.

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
| `@(cross(...))`, `@(above(...))`, `@(timer(...))` | `@(posedge d)`, `@(negedge d)`, `@(d)` |
| `$abstime`, `$temperature`, `$vt` | `$realtime` |

Bits that are `x` or `z` have no analog value. An analog statement that reads one ends the analysis with an error. `d === 1'bx` and
`d !== 1'b1` are always allowed, so a statement can ask first. An operand of `===` that is calculated needs parentheses there: `(a + b) === 3`.

The digital half works out `~b`, `|b` and `{a, b}` for analog code, with the width of the operands. So `~b` with four bits lies between 0
and 15, also where digital code would widen `b` to an integer first.

What analog code sets is 0 before the first operating point. `always @(x)` therefore runs at time 0 if `x` has another value there.

## Time

- An `always @(cross(...))` runs at the time of the crossing, as exactly as [in Verilog-A](verilog-a.md#events-and-waveforms).
- A probe without such an event has the value of the last point that was calculated. `assign d = V(a) > 1` and `wait (V(a) > 1)` therefore notice
  a crossing at the next point after it, up to one time step late. Use `cross` or `above` where the time matters.
- Digital changes reach the analog half at a corner of the solution. A jump takes the shortest time step; `transition` gives it a slope.
- `$abstime` is the time of the point. Digital code runs in ticks of `` `timescale ``, so `$realtime` there is the last tick before it. A fine
  precision keeps the two close.
- A time step that is taken back leaves no trace in either half.
- Halves that wake each other without an end at one time stop the analysis with an error.

An operating point alternates between the halves until neither changes the other. If that never happens, as with
`assign d = ~(V(a) > 1)` and `V(a) <+ d ? 2 : 0`, the analysis ends and says so. In each round the digital half begins anew, so a chain of
events that goes back and forth at time 0 counts with its result only.

| Analysis | With mixed modules |
| --- | --- |
| `.op`, `.dc`, `.tran` | Both halves run |
| `.ac`, `.noise`, `.tf`, `.disto`, `.sp`, `.pz` | Small signals of the analog half, with the digital one as the operating point left it |
| `.sens` | Error if a variable is kept for an event or for the other half |
| `.pss`, `.pnoise`, `.hb` | Error |

## Hierarchy

Modules place each other in any direction, analog ones in digital ones and the reverse, with ports and parameters by name or by order,
and in `generate` loops. The whole hierarchy becomes one device: nets that are connected are one node.

A net without a discipline that only connects instances gets that of the ports at it, and is analog as soon as one of them is. Other
disciplines than `electrical` and `logic` can be declared. Continuous ones need one discipline on both sides of a port, or a rule for it.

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

- The first rule fits whose directions and disciplines are those of the place. If none does, that is an error. A rule can give other disciplines:
  `connect to_analog input logic18, output electrical;`.
- `merged`, which is the default, places one module for all digital ports of one kind at a net. `split` places one for each. Here two inputs at a net load
  it once with `merged`. A net that is driven from both sides always gets one module for each port.
- `connect a, b resolveto c;` chooses the discipline of a net where several meet, and `resolveto exclude` forbids it. If several rules fit, the first
  counts, without a warning.
- The rules hold inside the module that the netlist places. Its own digital ports keep the bridges of the netlist, as SPICE nodes have no discipline.

## What does not work

These are errors with the place, besides what [Verilog-A](verilog-a.md) and [digital Verilog](verilog.md#what-does-not) leave out:

- `wreal`, and other nets with real numbers.
- `paramset`, `aliasparam` and parameters that are strings, in files with digital parts.
- Names inside other modules, such as `x1.gain`, and the flow through a port, `I(<p>)`, of an instance inside.
- A digital function in analog code; write `analog function`. A digital array with several analog indices, and `&`, `|`, `^` and `~` that mix values of both halves.
- `$port_connected`, and the events `absdelta`, and `initial_step` and `final_step` in digital code.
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
