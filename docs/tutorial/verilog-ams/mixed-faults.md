# When a mixed circuit fails

Each half has its own ways to fail, and the border adds some. After this lesson you know the usual faults, the messages
that go with them, and a fault that has no message.

## Unknown at the start

A `reg` is unknown until somebody sets it. In a [digital circuit](../digital.md#unknown-is-a-level) this spreads quietly.
Analog code cannot calculate with it:

```verilog file=blinker.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module blinker(clk, out);
    input clk;
    output out;
    logic clk;
    electrical out;
    reg on;

    always @(posedge clk) on <= !on;

    analog
        V(out) <+ transition(on ? 5 : 0, 0, 10n);
endmodule
```

```spice deck
A lamp that nobody has switched off
.hdl "blinker.vams"
Vclk clk 0 pulse(0 5 1u 10n 10n 1u 2u)
N1 clk out blinker
R1 out 0 1k
.tran 10n 10u
.end
```

```text output
error: tran: n1: blinker.vams:14:30: `on` has bits here that are `x` or `z`
```

The message names the line and the place in it. Two cures:

- **Give it a value**, with `initial on = 0;` or a reset. This is nearly always right.
- **Ask first**, with `on === 1'b1 ? 5 : 0`. `===` compares unknown bits as well, so it always has an answer. Use it
  where an unknown level may come from outside, as in a [connect module](bridges.md). Here it would hide the fault: the lamp
  stays dark for ever, because the inverse of unknown is unknown.
  <!-- try: circuit 1: in blinker.vams: always @(posedge clk) -> initial on = 0; always @(posedge clk) -->

## No operating point

An RC circuit and an inverter make an **oscillator**. This one switches off above 2.5 V and on below:

```verilog file=oscillator.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module inverter(sense, drive);
    input sense;
    output drive;
    electrical sense, drive;
    wire on;

    assign on = !(V(sense) > 2.5);

    analog
        V(drive) <+ transition(on ? 5 : 0, 0, 10n);
endmodule

module schmitt(sense, drive);
    input sense;
    output drive;
    electrical sense, drive;
    reg on;

    initial on = 1;
    always @(cross(V(sense) - 3, +1)) on = 0;
    always @(cross(V(sense) - 2, -1)) on = 1;

    analog
        V(drive) <+ transition(on ? 5 : 0, 0, 10n);
endmodule
```

```spice deck
An oscillator without a place to start
.hdl "oscillator.vams"
N1 cap drive inverter
R1 drive cap 10k
C1 cap 0 1n
.tran 10n 50u
.end
```

```text output
error: tran: no operating point was found: events such as `above` follow each other there without end
```

Before `.tran` begins, the simulator looks for a state in which everything rests. A capacitor carries no current then,
so `cap` would equal `drive`. If `drive` is 5 V the inverter wants 0 V, and if it is 0 V it wants 5 V. **There is no such
state**, and an oscillator should not have one. The message speaks of `above` as an example. Here it is the comparison
that never comes to an end.

`uic` tells `.tran` to skip the search and to begin with empty capacitors. But one threshold is not enough: the
inverter would switch back and forth within some nanoseconds. `schmitt` has two, and `uic` starts it:

```spice deck
An oscillator with two thresholds
.hdl "oscillator.vams"
N1 cap drive schmitt
R1 drive cap 10k
C1 cap 0 1n
.tran 10n 50u uic
.meas tran period trig v(drive) val=2.5 rise=2 targ v(drive) val=2.5 rise=3
.print tran v(cap) v(drive)
.end
```

<!-- slide: C1 cap 0 [200p to 3n] -->

Without `uic` there is no message, and no oscillation either: `on` begins with 1, `cap` rests at 5 V, and a voltage
that never moves crosses nothing. `v(cap)` stays at 5.0 V<!-- = low with .tran 10n 50u ; .meas tran low min v(cap) -->.

**By hand:** from 2 V to 3 V, with 5 V as the goal, it takes 10 us · ln(3 / 2) = 4.05 us, and as long from 3 V to 2 V.
Together 8.11 us, and each ramp of 10 ns adds a little: 8.13 us<!-- = period -->.

Use `uic` only where you need it. Everything that it skips has to be right without it.

## A loop without delay

This clock changes every 0.4 ns:

```verilog file=clock.v
`timescale 1ns / 1ps

module clock(q);
    output reg q;
    initial q = 0;
    always #0.4 q = !q;
endmodule
```

```spice deck
A fast clock
.hdl "clock.v"
N1 q clock
.tran 10p 10n
.meas tran period trig v(q) val=0.5 rise=1 targ v(q) val=0.5 rise=2
.print tran q
.end
```

Its period is 0.80 ns<!-- = period -->. Now change the first line to `` `timescale 1ns / 1ns `` and run it again. After a
moment on this page, or some seconds in the program on your computer, you read "the module does not come to rest at this
time; is there a loop without delay?".
<!-- try to fail: circuit 4: in clock.v: 1ns / 1ps -> 1ns / 1ns -->

There *is* a delay, 0.4 ns. But the precision is 1 ns now, so it is rounded to zero, and `q` changes endlessly at one
time. Choose the precision finer than every delay. The same message comes for `always` without any delay or event, and
for gates that drive each other in a circle.

## Steps that are too coarse

This fault has no message. The module should notice when a voltage passes 1 V:

```verilog file=peak.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module peak(in, seen);
    input in;
    output seen;
    electrical in;
    reg seen;

    initial seen = 0;
    always @(cross(V(in) - 1, +1)) seen = 1;
endmodule
```

```spice deck
A pulse that nobody saw
.hdl "peak.vams"
Bin in 0 v=2*exp(-((time-1.025m)/10u)^2)
N1 in seen peak
.tran 50u 3m
.meas tran result max v(seen)
.print tran v(in) seen
.end
```

`seen` stays 0<!-- = result -->, although a pulse of 2 V comes after 1.025 ms. It is above 1 V for only 17 us.
Steps of 50 us go from one side of it to the other. The voltage is nearly zero at both ends, so nothing seems to
happen. With `.tran 5u 3m` it is 1<!-- = result with .tran 5u 3m -->.

Ohmic finds some of these by itself. A wave whose top lies between two points shows by the way it bends, and an oscillator inside a module
[bounds the time step](../../guide/verilog-a.md#oscillators-and-the-time-step). A pulse that leaves no trace at any point cannot be found.
A source with `pulse` or `pwl` has no such trouble, since it announces its corners.

An event is exact when the simulator sees it. It sees it only if a step ends beyond the level. **Choose steps shorter
than the shortest thing that matters**, and run important simulations again with half the step. If something changes, the
step was too long.

## Messages

| Message | Look for |
| --- | --- |
| `has bits here that are x or z` | A missing `initial` or reset, or an open input |
| `no operating point was found` | A circle through both halves that has no rest |
| `does not come to rest at this time` | A loop or a clock without delay, or a precision that is too coarse |
| `keep waking each other at one time` | An event of each half that causes the other one, without a delay between |
| `is set here in the digital half and elsewhere in the analog one` | A variable with [two owners](mixed-modules.md#who-owns-a-variable) |
| `is not a digital signal; V(...) reads an analog net` | `V( )` forgotten around a net in digital code |

If there is no message, and the result is wrong all the same, let the modules talk: `$display` in digital code, `$strobe`
in analog code, each with the time and what it sees. Then find the first moment at which something is wrong, and on
which side of the border.

## What Ohmic does not have

- **Some analyses.** `.op`, `.dc` and `.tran` run both halves. `.ac` and `.noise` keep the digital half as the operating
  point left it. `.pss` and `.hb` refuse modules with both halves; `.tran` over many periods is the way there.
- **Parts of the language**, among them names inside other modules, such as `x1.gain`, in analog code. Digital code can use them.

This course left out one thing that works: nets that carry a [real number](../../guide/verilog-ams.md#nets-with-real-numbers)
in place of a level, declared as `wreal`. A part of an analog system described with them needs no matrix, so it runs faster.

The guides to [Verilog-AMS](../../guide/verilog-ams.md#what-does-not-work) and [Verilog](../../guide/verilog.md#what-does-not)
have the full lists. What Ohmic refuses is an error that names the place or the element, so nothing is left out in silence.

## Question

A colleague says: "My comparator with `assign d = V(a) > 1` gives different times whenever I change an unrelated part of
the circuit." What happens, and what do you tell him?

<details>
<summary>Answer</summary>

The comparison is late by up to one time step, and every part of the circuit has a say in where the steps end. So the
other part moved the points, and with them the time. `always @(cross(V(a) - 1))` puts a point on the crossing itself,
and the time no longer depends on the rest. The lesson about [events across the border](crossings.md) has the numbers.

</details>

You can now describe a part by its equations and logic by its behaviour, and let both work in one circuit. The next two lessons do so with
two chips that everybody knows, first the [timer 555](timer-555.md).
