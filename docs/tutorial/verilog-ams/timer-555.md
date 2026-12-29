# A timer 555 from its blocks

The 555 is a chip from 1972 that makes pulses, and it is still in every box of parts. In this lesson you write a model
of it in Verilog-A, build its two classic circuits, give it a digital latch in Verilog-AMS, and finally let a test bench
check it without you.

## What is inside

![Three equal resistors divide the supply. A comparator turns the latch off when thrs is above two thirds, another one turns it on when trig is below one third. The latch drives the output and a switch at disch.](../timer-blocks.svg)

- Three equal resistors divide the supply into thirds.
- One comparator sees when `thrs` is above 2/3, the other one when `trig` is below 1/3.
- A **latch** remembers which of them came last: *on* after the trigger, *off* after the threshold. `rst` turns it off
  whatever the others say.
- While the latch is off, the output is low, and a switch connects `disch` to ground.

Each of these is a few lines:

```verilog file=timer.va
`include "disciplines.vams"

module timer(gnd, trig, out, rst, cont, thrs, disch, vcc);
    inout gnd, trig, out, rst, cont, thrs, disch, vcc;
    electrical gnd, trig, out, rst, cont, thrs, disch, vcc;
    electrical third;                           // At 1/3 of the supply
    parameter real r_div = 5k   from (0:inf);   // Ohm
    parameter real r_on  = 10   from (0:inf);
    parameter real r_off = 10M  from (0:inf);
    parameter real r_out = 50   from (0:inf);
    parameter real v_rst = 0.7;                 // V
    parameter real delay = 100n from [0:inf);   // s
    parameter real slope = 100n from (0:inf);
    integer q;
    real level;

    analog begin
        // Divider
        I(vcc, cont)   <+ V(vcc, cont) / r_div;
        I(cont, third) <+ V(cont, third) / r_div;
        I(third, gnd)  <+ V(third, gnd) / r_div;

        @(initial_step) q = 0;

        // Comparators: a point of time where one switches
        @(cross(V(rst, gnd) - v_rst));
        @(cross(V(thrs, cont)));
        @(cross(V(trig, third)));

        // Latch
        if (V(rst, gnd) <= v_rst)    q = 0;
        else if (V(trig, third) < 0) q = 1;
        else if (V(thrs, cont) > 0)  q = 0;

        // Output and switch
        level = transition(q, delay, slope);
        I(out, gnd)   <+ (V(out, gnd) - level * V(vcc, gnd)) / r_out;
        I(disch, gnd) <+ V(disch, gnd) * (level / r_off + (1 - level) / r_on);
    end
endmodule
```

Read the latch from top to bottom, and you have the rank of the inputs: reset wins over trigger, and trigger over
threshold. If none of the three conditions holds, nothing sets `q`, and it **keeps its value**. The line with
`@(initial_step)` says where it begins, and that this variable has a memory.

`transition` stands around `q`, which jumps, and not around the output voltage. So the output follows the supply at
once, and only its switching takes time.

## An oscillator

Connect both comparators to a capacitor, and the timer switches itself on and off for ever. This circuit is called
**astable**: it has no state in which it stays.

![The timer with the capacitor at trig and thrs. Ra leads from the supply to disch, Rb from disch to the capacitor.](../timer.svg)

```spice deck
A timer 555 as an oscillator
.hdl "timer.va"
.model m555 timer
Vcc   vcc   0     pwl(0 0 1u 5)
Ra    vcc   disch 10k
Rb    disch cap   10k
Ctime cap   0     100n
Ccont cont  0     10n
*  gnd trig out rst cont thrs disch vcc
N1 0   cap  out vcc cont cap  disch vcc m555
.tran 10u 10m
.meas tran period trig v(out) val=2.5 rise=2 targ v(out) val=2.5 rise=3
.meas tran high   trig v(out) val=2.5 rise=2 targ v(out) val=2.5 fall=2
.meas tran duty   param='high/period'
.meas tran lowest  min v(cap) from=4m
.meas tran highest max v(cap) from=4m
.print tran v(cap) v(out)
.end
```

<!-- slide: Ra vcc disch [1k to 100k] -->
<!-- slide: Rb disch cap [2k to 40k] -->
<!-- slide: Ctime cap 0 [20n to 200n] -->

The supply rises from 0 V within 1 us, as on a real board. If it had its 5 V from the beginning, the simulator would first look for a state
in which everything rests. An oscillator [has none](mixed-faults.md#no-operating-point), and you would get an error.
<!-- try to fail: circuit 1: with Vcc vcc 0 5 -->

### By hand

While the output is high, the switch is open, and the capacitor charges through `Ra` and `Rb` towards 5 V. It goes from
1/3 to 2/3 of the supply. At the beginning 2/3 of the supply are missing, at the end 1/3, half as much. So it takes
ln 2 time constants:

- high: ln 2 · (`Ra` + `Rb`) · `C` = 0.693 · 20 kΩ · 100 nF = 1.386 ms
- low, through `Rb` alone into the switch: ln 2 · `Rb` · `C` = 0.693 ms
- **period: ln 2 · (`Ra` + 2 `Rb`) · `C` = 2.079 ms**
- **duty cycle**, the share of the time for which the output is high: (`Ra` + `Rb`) / (`Ra` + 2 `Rb`) = 0.667

The simulation has a period of 2.084 ms<!-- = period -->, a duty cycle of 0.666<!-- = duty -->, and a capacitor between
1.67 V<!-- = lowest --> and 3.33 V<!-- = highest -->. The period is a little longer because the switch has 10 Ω when it is
closed and 10 MΩ when it is open. The supply is in none of the formulas: if it doubles, the thresholds double too.

## Why the latch looks at levels

Many would write the latch as three events: "*when* `trig` falls below 1/3, set `q`". That sounds right and has a
trap. An event such as `cross` needs a **crossing**. At the start the capacitor is empty: `trig` is below its threshold
and has never been above. Nothing crosses, so nobody turns the timer on, and it waits for ever.

Try it: take away the semicolon behind the last `cross`. The statement that follows, the whole latch, then runs only at that event.
The output stays at 0 V, and the measurements find no edge.
<!-- try: in timer.va: @(cross(V(trig, third))); -> @(cross(V(trig, third))) -->

The same happens after a reset. If `rst` goes high again while `trig` is still low, the output of a real 555 rises.
There is no edge at `trig` that could tell a latch of events. A latch that asks *how things are* cannot miss anything.

Then why are the three `cross` there? They make the simulator put a point of time where a comparator switches.
Without them `q` is still right, but it changes at the next point that comes along, up to a time step late.

## One pulse at a time

In the second circuit the capacitor is connected to `disch` and `thrs`, and the trigger comes from outside. It is
**monostable**, a *one-shot*: it rests with the output low, and each trigger gives one pulse.

```spice deck
A timer 555 makes one pulse for each trigger
.hdl "timer.va"
.model m555 timer
Vcc   vcc  0   5
Vtrig trig 0   pulse(5 0 1m 1u 1u 50u 20m)
R1    vcc  cap 10k
Ctime cap  0   100n
Ccont cont 0   10n
N1 0  trig out vcc cont cap cap vcc m555
.tran 10u 4m
.meas tran width trig v(out) val=2.5 rise=1 targ v(out) val=2.5 fall=1
.print tran v(trig) v(cap) v(out)
.end
```

<!-- slide: R1 vcc cap [2k to 20k] -->
<!-- slide Length of the trigger in s: Vtrig trig 0 pulse(5 0 1m 1u 1u [20u to 2m] 20m) -->

The capacitor begins at 0 V and ends at 2/3 of the supply, when a third is missing. That takes ln 3 time constants: 1.0986 ·
10 kΩ · 100 nF = 1.099 ms, and the simulation has 1.099 ms<!-- = width -->.

Move the slider of the trigger beyond the length of the pulse. The capacitor is far above 2/3 then, but the output stays
high: the trigger wins over the threshold. Data sheets warn of it.

## A digital latch

A latch is logic, so its natural language is Verilog. In Verilog-AMS the divider, the output and the switch stay
analog, and the rest becomes the digital half of the same module:

```verilog file=timer_ams.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module timer_ams(gnd, trig, out, rst, cont, thrs, disch, vcc);
    inout gnd, trig, out, rst, cont, thrs, disch, vcc;
    electrical gnd, trig, out, rst, cont, thrs, disch, vcc;
    electrical third;
    parameter real r_div = 5k   from (0:inf);
    parameter real r_on  = 10   from (0:inf);
    parameter real r_off = 10M  from (0:inf);
    parameter real r_out = 50   from (0:inf);
    parameter real v_rst = 0.7;
    parameter real delay = 100n from [0:inf);
    parameter real slope = 100n from (0:inf);
    reg is_low, is_high, reset, q;
    real level;

    initial begin
        is_low  = 0;
        is_high = 0;
        reset   = 1;
        q       = 0;
    end

    // Comparators
    always @(above(V(third, trig)))        is_low  = 1;
    always @(above(V(trig, third)))        is_low  = 0;
    always @(above(V(thrs, cont)))         is_high = 1;
    always @(above(V(cont, thrs)))         is_high = 0;
    always @(above(v_rst - V(rst, gnd)))   reset   = 1;
    always @(above(V(rst, gnd) - v_rst))   reset   = 0;

    // Latch
    always @(reset or is_low or is_high)
        if (reset)        q = 0;
        else if (is_low)  q = 1;
        else if (is_high) q = 0;

    analog begin
        I(vcc, cont)   <+ V(vcc, cont) / r_div;
        I(cont, third) <+ V(cont, third) / r_div;
        I(third, gnd)  <+ V(third, gnd) / r_div;
        level = transition(q, delay, slope);
        I(out, gnd)   <+ (V(out, gnd) - level * V(vcc, gnd)) / r_out;
        I(disch, gnd) <+ V(disch, gnd) * (level / r_off + (1 - level) / r_on);
    end
endmodule
```

**Who owns `q`?** It is a `reg`, and a `reg` always belongs to the digital half. Analog code may read it, as
`transition` does here, but only `initial` and `always` may set it. So the comparators cannot be `if` statements in the
`analog` block that set `is_low`. They are `always` blocks that wait for an analog event. The lesson on
[modules with both halves](mixed-modules.md#who-owns-a-variable) has the rule for other variables.

**The level again.** `above` happens when its argument becomes positive, and also at the very start if it is positive already.
With `cross` in its place this latch would have the fault from before. The three `reg` hold the levels, so the
`always` block of the latch sees all of them whenever one changes.

The lines of the netlist are the same but for two:

```spice deck
A timer 555 with a digital latch
.hdl "timer_ams.vams"
Vcc   vcc   0     pwl(0 0 1u 5)
Ra    vcc   disch 10k
Rb    disch cap   10k
Ctime cap   0     100n
Ccont cont  0     10n
N1 0 cap out vcc cont cap disch vcc timer_ams
.tran 10u 10m
.meas tran period trig v(out) val=2.5 rise=2 targ v(out) val=2.5 rise=3
.print tran v(cap) v(out)
.end
```

Its period is 2.084 ms<!-- = period -->, as before.

## A test bench that checks itself

So far you read the numbers and compare them. After the next change of the model you would have to do it again. A
**test bench** does it for you. It is a module that holds the circuit, knows what should come out, and says whether it does.
Nothing leads out of it, so it has no ports:

```verilog file=bench.vams
`include "disciplines.vams"
`timescale 1ns / 1ps
`include "timer_ams.vams"

module bench;
    electrical gnd, vcc, out, cap, cont, disch;
    ground gnd;
    parameter real supply = 5;
    parameter real ra = 10k;
    parameter real rb = 10k;
    parameter real c  = 100n;
    integer rises, faults;
    real rise, fall, period, duty;

    timer_ams dut(.gnd(gnd), .trig(cap), .out(out), .rst(vcc), .cont(cont),
        .thrs(cap), .disch(disch), .vcc(vcc));

    analog begin
        @(timer(1u)) ;
        V(vcc, gnd)   <+ supply * min($abstime / 1u, 1);
        I(vcc, disch) <+ V(vcc, disch) / ra;
        I(disch, cap) <+ V(disch, cap) / rb;
        I(cap, gnd)   <+ c * ddt(V(cap, gnd));
        I(cont, gnd)  <+ 10n * ddt(V(cont, gnd));
    end

    always @(cross(V(out, gnd) - supply / 2, -1)) fall = $abstime;

    always @(cross(V(out, gnd) - supply / 2, +1)) begin
        rises = rises + 1;
        if (rises > 2) begin                    // The first cycle starts at 0 V and is longer
            period = $abstime - rise;
            duty   = (fall - rise) / period;
            if (abs(period / (ln(2) * (ra + 2 * rb) * c) - 1) > 0.01) faults = faults + 1;
            if (abs(duty - (ra + rb) / (ra + 2 * rb)) > 0.01) faults = faults + 1;
        end
        rise = $abstime;
    end

    initial begin
        rises  = 0;
        faults = 0;
        #10_000_000;                            // 10 ms
        if (rises < 4 || faults > 0) $error("%0d faults in %0d cycles", faults, rises);
        else $display("PASS: %0d cycles of %.3f ms", rises, period * 1e3);
        $finish;
    end
endmodule
```

- `dut` is the usual name for the **device under test**.
- The bench measures every cycle at the crossings of the output and compares with the formulas, to 1 %.
- `rises < 4` matters: a timer that does nothing makes no wrong cycle.
- After an `$error` the run has failed. `ohmic run` then ends with exit code 1, so that a script or a build server notices.

The netlist only places it:

```spice deck
A test bench checks the timer
.hdl "bench.vams"
N1 bench
.tran 10u 11m
.print tran v(n1#cap) v(n1#out)
.end
```

```text output
note: PASS: 5 cycles of 2.084 ms
```

A test that never fails proves nothing. Damage the timer, with one resistor of the divider at 0.7 of its value, and look at what the
bench says:
<!-- try to fail: in timer_ams.vams: V(vcc, cont) / r_div -> V(vcc, cont) / (0.7 * r_div) -->

## Try it

- Let the threshold win: add `&& V(thrs, cont) < 0` to the condition of the trigger in `timer.va`, and give the one-shot a trigger of 2 ms.
  What does the output do?
  <!-- try: circuit 2: in timer.va: V(trig, third) < 0 -> V(trig, third) < 0 && V(thrs, cont) < 0 and with Vtrig trig 0 pulse(5 0 1m 1u 1u 2m 20m) -->
- Hold `cont` at 2 V with a source: `Vcont cont 0 2` in place of `Ccont`. Both thresholds move, and with them the frequency.
  That is how a 555 becomes an oscillator that follows a voltage.
  <!-- try: circuit 1: with Ccont cont 0 10n and adding Vcont cont 0 2 -->
- Make `Ra` small. The duty cycle comes close to 0.5 and never below. Why not?
  <!-- try: circuit 1: with Ra vcc disch 1k -->

The [examples](https://cyberdynecorp.github.io/ohmic/#/simulator?example=timer555_astable) have the full models, with netlists for the reset and for the
priority of the inputs. The [front page](https://cyberdynecorp.github.io/ohmic/#chips) has the same timer with knobs.

## Question

You need a pulse of 1.5 ms from the one-shot, and have only capacitors of 100 nF. Which resistor do you take?

<!-- ask R1 in Ω within 2 %: circuit 2: width is 1.5ms with R1 vcc cap [13.65k] -->

<details>
<summary>Answer</summary>

1.5 ms / (ln 3 · 100 nF) = 13.7 kΩ. With 13.7k the pulse is 1.506 ms<!-- = circuit 2: width with R1 vcc cap 13.7k --> long.

</details>

The next lesson does the same with a chip that has no logic at all: [the op-amp 741](opamp-741.md).
