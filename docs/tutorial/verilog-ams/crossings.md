# Events across the border

A clock edge is a moment that digital code waits for. A voltage that passes 1 V is a moment too, but no wire changes
its level there. After this lesson you can let digital code wait for a voltage and analog code for a clock, and you know
why a plain comparison comes too late.

## Late and exact

Two modules tell whether a voltage is above a level. The first one compares, the second one waits for events:

```verilog file=level.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module compares(in, high);
    input in;
    output high;
    electrical in;
    parameter real level = 1;                   // V

    assign high = V(in) > level;
endmodule

module waits(in, high);
    input in;
    output high;
    electrical in;
    reg high;
    parameter real level = 1;                   // V

    initial high = V(in) > level;
    always @(cross(V(in) - level, +1)) high = 1;
    always @(cross(V(in) - level, -1)) high = 0;
endmodule
```

`cross` is the event of the lesson on [events and waveforms](events.md), and here it stands behind `always`.

```spice deck
When does a sine pass one volt?
.hdl "level.vams"
Vin in 0 sin(0 2 1k)
N1 in high compares
.tran 50u 2m
.meas tran up   when v(high)=0.5 rise=1
.meas tran down when v(high)=0.5 fall=1
.print tran v(in) high
.end
```

**By hand:** 2 V · sin(2π · 1 kHz · t) is 1 V when the angle is 30°, a twelfth of a period: 83.3 us. It falls below 1 V
at 150°, after 416.7 us.

The module that compares says 91.2 us<!-- = up --> and 451.2 us<!-- = down -->. Now write `waits` in place of
`compares`: 83.3 us<!-- = up with N1 in high waits --> and 416.7 us<!-- = down with N1 in high waits -->.

The reason is the time step. A voltage in digital code has the value of the last point that was calculated, and `assign`
looks again when there is a new one. The crossing lies somewhere between two points, and nobody told the simulator
that it matters. `cross` tells it: the step that passes the level is taken back, and a point is put on the crossing.

Smaller steps make the comparison better, but never exact, and the whole simulation slower. So:

- **When the time matters, use an event.** `cross(x, +1)` waits for a rise through zero, `cross(x, -1)` for a fall, and
  `cross(x)` for both. `above(x)` also happens at the start, if `x` is above zero there already.
- **When only the value at a clock matters**, as in the sampler of the last lesson, read the voltage at the clock. No
  crossing is needed.

The inputs of digital modules in the netlist are exact by themselves. Their bridges do what `cross` does.

## The time between two events

Digital code can use the moment itself. This module measures the period of a sine and gives it out as a voltage:

```verilog file=period.vams
`include "disciplines.vams"
`timescale 1us / 1ps

module period_meter(in, out);
    input in;
    output out;
    electrical in, out;
    real last, period;

    initial begin
        last = -1;
        period = 0;
    end

    always @(cross(V(in), +1)) begin
        if (last >= 0)
            period = $realtime - last;
        last = $realtime;
    end

    analog
        V(out) <+ transition(period / 1000, 0, 1u);     // 1 V for each millisecond
endmodule
```

```spice deck
A period as a voltage
.hdl "period.vams"
Vin in 0 sin(0 2 800)
N1 in out period_meter
R1 out 0 10k
.tran 20u 4m
.meas tran after find v(out) at=3.5m
.print tran v(in) v(out)
.end
```

<!-- slide Frequency in Hz: Vin in 0 sin(0 2 [600 to 2k]) -->

800 Hz have a period of 1.25 ms, and the output shows 1.250 V<!-- = after --> once the second crossing has come.

`$realtime` is the time in the unit of `` `timescale ``, here microseconds. It is rounded to the second number, the
**precision**. Digital code runs in ticks of this length. With `1us / 1us` every time would be a whole microsecond, so
choose a precision well below the times that you want to measure. Analog code has `$abstime`, in seconds and without
ticks.

## The other way: analog code waits for a clock

`posedge` and `negedge` work in analog code as events. This is a **sample and hold**: it keeps the voltage that it saw
at the clock.

```verilog file=holder.vams
`include "disciplines.vams"

module holder(clk, in, out);
    input clk, in;
    output out;
    logic clk;
    electrical in, out;
    real held;

    analog begin
        @(posedge clk) held = V(in);
        V(out) <+ transition(held, 0, 100n);
    end
endmodule
```

```spice deck
Sample and hold
.hdl "holder.vams"
Vclk clk 0 pulse(0 5 5u 10n 10n 5u 50u)
Vin  in  0 sin(2.5 2 1k)
N1 clk in out holder
R1 out 0 10k
.tran 1u 1m
.meas tran held find v(out) at=130u
.print tran v(in) v(out)
.end
```

At the third clock, 105 us, the input has 3.73 V, as in the last lesson. The output still has
3.73 V<!-- = held --> at 130 us.

`held` is assigned in analog code, so it belongs to the analog half. The module has no digital half at all, only a
digital input. The sampler did the opposite: digital code read the voltage at the clock. Take the first way for a value
that stays analog, and the second one for a number to calculate with.

## Try it

- Make the step of the first circuit `.tran 5u 2m`. The comparison says 86.4 us<!-- = circuit 1: up with .tran 5u 2m -->, still
  3 us late.
- Let the period meter write its result: add `$display("%0.3f us", period);` as the last line behind `always`. The text
  shows below the circuit. The first line is 0, as one crossing does not make a period.
- Let the holder take the voltage at both edges, `@(posedge clk or negedge clk)`.
  <!-- try: circuit 3: in holder.vams: @(posedge clk) -> @(posedge clk or negedge clk) -->

## Question

A module has `always @(posedge clk) if (V(in) > 1) count = count + 1;`. Does the comparison without an event make it
wrong?

<details>
<summary>Answer</summary>

No. The clock is the event, and there is a point at its edge. `V(in)` is as exact there as any voltage. The comparison
is late only when it is itself what should wake the code, as in `assign` or `wait (V(in) > 1)`.

</details>
