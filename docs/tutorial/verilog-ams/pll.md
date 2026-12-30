# A loop that locks

A crystal gives an exact frequency, but only a low one. A **phase-locked loop**, or PLL, makes a high frequency from it that is just as exact.
Every processor and every radio has one. In this lesson you build its parts one by one in Verilog-AMS, close the loop, and
compare how it settles with the formulas.

## The idea

![The reference and the divided output go into a detector. Its outputs up and dn switch the currents of a charge pump, which feed a filter of R1, C1 and C2. The voltage of the filter controls an oscillator. A divider brings the output back to the detector.](../pll-blocks.svg)

- The **detector** compares two clocks: which of them has its edge first, and by how much?
- The **charge pump** turns the answer into a current, for as long as the two edges are apart.
- The **filter** collects that current in a capacitor.
- The **VCO**, a *voltage-controlled oscillator*, runs faster when its voltage is higher.
- The **divider** lets one of every `n` periods through.

If the divided clock comes late, the voltage rises, and the oscillator catches up. Only one state lasts: both clocks have their edges
at the same time. Then the output has exactly `n` times the frequency of the reference.

## The detector

```verilog file=detector.vams
`timescale 1ns / 1ps

module detector(first, second, up, dn);
    input first, second;
    output reg up, dn;
    parameter real delay = 20;                  // Of the reset, in ns
    wire clear;

    initial begin
        up = 0;
        dn = 0;
    end

    assign #(delay) clear = up & dn;

    always @(posedge first or posedge clear)
        if (clear) up <= 0; else up <= 1;
    always @(posedge second or posedge clear)
        if (clear) dn <= 0; else dn <= 1;
endmodule
```

Two flip-flops. An edge at `first` turns `up` on, one at `second` turns `dn` on. When both are on, both are turned off, after a short
`delay`. Here the second clock is 100 ns late:

```spice deck
Which edge comes first?
.hdl "detector.vams"
.param late=100n
Va a 0 pulse(0 5 200n 1n 1n 500n 1u)
Vb b 0 pulse(0 5 {200n+late} 1n 1n 500n 1u)
N1 a b up dn detector
R1 up 0 1meg
R2 dn 0 1meg
.tran 1n 2u
.meas tran up trig v(up) val=2.5 rise=1 targ v(up) val=2.5 fall=1
.meas tran dn trig v(dn) val=2.5 rise=1 targ v(dn) val=2.5 fall=1
.print tran v(a) v(b) v(up) v(dn)
.end
```

<!-- slide Lateness: .param late=[10n to 400n step 10n] -->

`up` lasts 120 ns<!-- = up --> and `dn` 20 ns<!-- = dn -->. The **difference** is the 100 ns by which the clocks are apart. If the other clock is late, `dn`
is the longer one: <!-- try: with .param late=-100n -->

This detector also sees which *frequency* is higher. The faster clock has more edges, and keeps its output on most of the time. So a loop with it finds its way
from any frequency that the oscillator can reach.

## The charge pump

```verilog file=pump.vams
`include "disciplines.vams"

module pump(up, dn, out);
    input up, dn;
    wire up, dn;
    inout out;
    electrical out;
    parameter real i     = 100u from (0:inf);   // A
    parameter real slope = 10n  from (0:inf);   // s, to switch on or off

    analog I(out) <+ transition(dn ? i : 0, 0, slope) - transition(up ? i : 0, 0, slope);
endmodule
```

`up` lets a current flow into the output, and `dn` takes the same current out. `transition` gives both a slope, as real
switches have. The ports `up` and `dn` are `wire`s, so they are digital, and the module may be analog otherwise. Now one comparison, with 4 ns between the edges,
charges a capacitor of 10 pF:

```spice deck
The charge of one comparison
.hdl "detector.vams"
.hdl "pump.vams"
.param late=4n delay=20
Va a 0 pulse(0 5 200n 1n 1n 500n 1u)
Vb b 0 pulse(0 5 {200n+late} 1n 1n 500n 1u)
N1 a b up dn detector delay={delay}
N2 up dn out pump
C1 out 0 10p
.ic v(out)=0
.tran 1n 900n uic
.meas tran change find v(out) at=800n
.print tran v(out)
.end
```

<!-- slide Lateness: .param late=[-20n to 20n step 1n] ? -->

The charge is 100 uA · 4 ns = 0.4 pC, which gives 40 mV<!-- = change -->.

**Why is there a delay?** For 4 ns `up` is on alone, and for 20 ns both are, when their currents cancel. That looks useless. Take the
delay away, and see what is left: 16 mV<!-- = change with .param late=4n delay=0 -->. With 1 ns it is only 1 mV<!-- = change with .param late=1n delay=0 --> in place
of 10 mV<!-- = change with .param late=1n delay=20 -->.

![The charge over the time between the edges. With a delay it is a straight line. Without one the line is flat around zero.](../dead-zone.svg)

The pump needs 10 ns to switch on. Without the delay a short pulse ends before the current has come up. Around zero the pump then
hardly reacts: this is the **dead zone**. Within it the loop is open, and the output wanders. The delay must be longer than
the pump needs to switch on. Then both currents reach their full size in every comparison, and even the smallest difference counts.

## The oscillator

```verilog file=vco.vams
`include "constants.vams"
`include "disciplines.vams"
`timescale 1ns / 1ps

module vco(control, out);
    input control;
    electrical control;
    output reg out;
    parameter real f0   = 1M from [0:inf);      // Hz at 0 V
    parameter real gain = 2M from (0:inf);      // Hz/V
    real phase;

    initial out = 0;

    analog phase = idtmod(f0 + gain * max(V(control), 0), 0, 1);

    always @(cross(sin(2 * `M_PI * phase), +1)) out = 1;
    always @(cross(sin(2 * `M_PI * phase), -1)) out = 0;
endmodule
```

`idtmod` integrates the frequency and wraps around at 1. So `phase` says which part of a period has passed, and it never jumps when the
frequency changes. The sine passes zero twice in each period, and `cross` makes the edges of the clock from that.

### Why the time step matters

A simulator calculates points in time and knows nothing about what lies between them. This module counts how often a sine passes zero, and the
sine comes from outside:

```verilog file=count.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module count(in);
    input in;
    electrical in;
    integer n;

    initial begin
        n = 0;
        #100_000 $display("%0d periods", n);
    end
    always @(cross(V(in), +1)) n = n + 1;
endmodule
```

```spice deck
Who counts the periods?
.hdl "count.vams"
.param step=1u
V1 a 0 sin(0 1 4meg)
N1 a count
.tran 1u 101u 0 {step}
.print tran v(a)
.end
```

```text output
note: 5 periods
```

<!-- slide Longest step: .param step=[25n to 1u] -->

There are 400 periods in 100 us, and the module sees 5. The steps are up to 1 us long, which is four periods, and a sine that comes back to the same value
looks as if it had stood still. With steps of 50 ns, a fifth of a period, none is missing but the first, which begins at zero and does not pass it:
<!-- try: with .param step=50n -->

In a PLL such an error is worse than a wrong picture. For the divider the oscillator is slow whenever a period is missing, so the loop makes it faster,
and settles at a wrong frequency, or never.

Inside a model, Ohmic sees that something goes round. `idtmod` and a sine beside a `cross` [bound the time step](../../guide/verilog-a.md#oscillators-and-the-time-step) to a
tenth of a period, so the oscillator above needs no help. Other simulators need the line `$bound_step(0.1 / frequency);` in the analog
block, and a model that you want to share should have it.

## The divider

```verilog file=divider.vams
`timescale 1ns / 1ps

module divider(in, out);
    input in;
    output reg out;
    parameter integer n = 4 from [2:inf);
    integer count;

    initial begin
        count = 0;
        out   = 0;
    end

    always @(posedge in) begin
        count <= (count == n - 1) ? 0 : count + 1;
        out   <= count < n / 2;
    end
endmodule
```

It counts from 0 to `n - 1`, and its output is on for half of that time.

## The loop

One part is missing, a reference that changes its frequency by 5 % after 250 us, so that you can see how the loop follows:

```verilog file=clock.vams
`timescale 1ns / 1ps

module clock(out);
    output reg out;
    parameter real f    = 1M from (0:inf);      // Hz
    parameter real step = 1.05;                 // The factor by which f changes
    parameter real at   = 250u;                 // s
    real half;

    initial begin
        out  = 0;
        half = 0.5e9 / f;
        forever #(half) out = !out;
    end
    initial #(at * 1e9) half = half / step;
endmodule
```

```spice deck
A phase-locked loop
.hdl "clock.vams"
.hdl "detector.vams"
.hdl "pump.vams"
.hdl "vco.vams"
.hdl "divider.vams"
N1 ref clock
N2 ref fb up dn detector
N3 up dn ctl pump
R1 ctl c 4k
C1 c   0 5n
C2 ctl 0 250p
N4 ctl out vco
N5 out fb divider n=4
R2 ref 0 1meg
R3 fb  0 1meg
.tran 100n 400u uic
.meas tran before  find v(c) at=249u
.meas tran after   find v(c) at=399u
.meas tran highest max v(c) from=250u to=400u
.meas tran beyond  param='(highest-after)/(after-before)'
.meas tran error   trig v(ref) val=2.5 rise=1 td=240u targ v(fb) val=2.5 rise=1 td=240u
.meas tran low     min v(ctl) from=240u to=249u
.meas tran high    max v(ctl) from=240u to=249u
.meas tran ripple  param='high-low'
.print tran v(ctl) v(c)
.end
```

<!-- slide: R1 ctl c [1k to 10k] --> <!-- slide: C2 ctl 0 [50p to 1n] -->

The oscillator starts at 1 MHz and has to reach 4 · 1 MHz. Look at `v(ctl)`:

1. **It climbs.** The divided clock is too slow, so `up` is on most of the time.
2. **It settles** at 1.50 V<!-- = before -->, where 1 MHz + 1.5 V · 2 MHz/V is 4 MHz.
3. **It follows.** The reference becomes 5 % faster, and so the voltage goes to 1.60 V<!-- = after -->: 200 kHz more at 2 MHz/V.

At the end the two clocks agree to much less than a nanosecond.

## Why the filter needs a resistor

C1 alone seems enough to collect the charge. Take away nearly all of R1, and the loop swings and does not come to rest:
<!-- try: with R1 ctl c 10 -->

The loop integrates twice. The pump makes the voltage grow for as long as the phase is wrong, and the oscillator makes the phase
grow for as long as the voltage is wrong. When the phase is right at last, the voltage is still too high, and the oscillator
runs on, like a pendulum through its lowest point. The resistor adds a part to the voltage that is there only while the current flows. It
corrects the phase *now*, and not only later.

Two formulas describe this, as for a [resonant circuit](../rc-and-rlc.md). With the current I, the gain K of the oscillator in Hz/V, and the divider n:

- **Natural frequency**: ω = √(I · K / (n · C1)) = √(100 uA · 2 MHz/V / (4 · 5 nF)) = 100 000 rad/s, or 15.9 kHz
- **Damping**: ζ = ω · R1 · C1 / 2 = 1

With ζ = 1 or more, the voltage of C1 goes to its new value without passing it. With 2 kΩ the damping is 0.5, and a formula for such loops says that it goes
e^(-πζ/√(1-ζ²)) = 16 % too far. Here it is 18 %<!-- = beyond with R1 ctl c 2k -->, as the formula does not know about C2.

**And C2?** The current flows through R1 in short pulses, and each makes a step of 100 uA · 4 kΩ = 0.4 V at the oscillator. C2 makes
it smooth. It works against the resistor, so it must stay small: a tenth of C1 or less is common. With 2 nF the voltage swings again:
<!-- try: with C2 ctl 0 2n -->

### How far the formulas reach

They describe a loop that corrects all the time. This one corrects once in each period of the reference, so it must not
be too fast. The natural frequency here is a 63rd of the reference. F. M. Gardner calculated in 1980 where such a loop breaks up, although the formulas still
call it stable. For this filter without C2 that is at about a 20th. A common rule asks for a bandwidth of a tenth of the reference at most.

## Try it

- Divide by 2 in place of 4. The output halves, and as n is smaller the loop is faster: ω grows by √2.
  <!-- try: circuit 4: with N5 out fb divider n=2 -->
- Start at the right voltage. The first part of the picture is gone, and the step stays.
  <!-- try: circuit 4: adding .ic v(ctl)=1.5 v(c)=1.5 -->
- Double the current of the pump. ω grows by √2 and so does ζ.
  <!-- try: circuit 4: with N3 up dn ctl pump i=200u -->

The [examples](https://cyberdynecorp.github.io/ohmic/#/simulator?example=pll_cp_intn) have a PLL for 100 MHz in one module, whose pump also keeps the voltage
within its range. Its test bench waits until the loop has locked, changes the reference, and checks frequency, voltage and phase. The
[front page](https://cyberdynecorp.github.io/ohmic/#pll) has one with knobs.

## Question

Every capacitor leaks a little. Put 1 MΩ from `ctl` to ground, which takes 1.5 uA away at 1.5 V. The loop still locks, but the divided clock now comes late, by the same time in every
period. By how much?

<!-- ask Time in s within 5 %: circuit 4: error adding Rleak ctl 0 1meg -->

<details>
<summary>Answer</summary>

In each period of 1 us the leakage takes 1.5 uA · 1 us = 1.5 pC, and the pump has to put it back. With 100 uA it needs 15 ns for that, and
it only works while the edges are apart: 15.0 ns<!-- = circuit 4: error adding Rleak ctl 0 1meg -->. The pulses also show at the oscillator, as a ripple of
5.8 mV<!-- = circuit 4: ripple adding Rleak ctl 0 1meg -->.

</details>

This is the end of the course. The [examples](https://cyberdynecorp.github.io/ohmic/#/simulator) of the simulator are a good place to
go on: take one, and change it.
