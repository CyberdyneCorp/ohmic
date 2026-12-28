# Events and waveforms

Some things happen at a moment: a comparator switches, a period begins. After this lesson you can write modules that
wait for such moments, remember what happened, and make clean edges.

## A comparator that remembers

A comparator with **hysteresis** has two thresholds. It switches on above the higher and off below the lower one.
Between them it keeps its state, so that noise cannot make it flutter.

```verilog file=comparator.va
`include "disciplines.vams"

module comparator(in, out);
    input in;
    output out;
    electrical in, out;
    parameter real low    = 1;                  // V
    parameter real high   = 2;                  // V
    parameter real supply = 5;                  // V
    parameter real edge   = 100n from (0:inf);  // s
    integer up;

    analog begin
        @(above(V(in) - high))
            up = 1;
        @(cross(V(in) - low, -1))
            up = 0;
        V(out) <+ transition(up ? supply : 0, 0, edge);
    end
endmodule
```

- `@( ... )` is an **event**. The statement behind it runs only at the moment when the event happens.
- `cross(x, -1)` happens when `x` passes through zero downwards, with `+1` upwards. `above(x)` happens when `x` rises
  above zero, and also at the very beginning if it is already there.
- `up` is set only by events, so it **keeps its value** between them. An `integer` is a whole number.
- `transition(x, delay, edge)` turns a value that jumps into straight edges, here without a delay and 100 ns long.

The simulator chooses its time steps so that one of them ends on the crossing. Without the event, it would step across
it and notice later.

```spice deck
A noisy sine and a comparator with hysteresis
.hdl "comparator.va"
.model schmitt comparator low=1 high=2
.model plain   comparator low=1.5 high=1.5
V1 clean 0     sin(1.5 1 1k)
V2 in    clean sin(0 0.4 20k)
N1 in    out     schmitt
N2 in    flutter plain
R1 out     0 10k
R2 flutter 0 10k
.tran 1u 3m 0 1u
.meas tran on     when v(out)=2.5 rise=1
.meas tran period trig v(out)     val=2.5 rise=1 targ v(out)     val=2.5 rise=2
.meas tran false  trig v(flutter) val=2.5 rise=1 targ v(flutter) val=2.5 rise=2
.print tran v(in) v(out) v(flutter)
.end
```

<!-- slide Disturbance in V: V2 in clean sin(0 [0.1 to 1 step 0.05] 20k) -->

A second sine of 20 kHz stands for the disturbance. `out` switches once in each period: from one rising edge to the
next it takes 1.00 ms<!-- = period -->. The comparator with one threshold flutters: its first two rising edges are
only 44 us<!-- = false --> apart.

## A pulse width modulator

A **pulse width modulator** turns a voltage into the width of pulses. Switching converters and the dimmers of lamps
use it. Here a control voltage of 0.3 V means: on for 30 % of each period.

```verilog file=modulator.va
`include "disciplines.vams"

module modulator(control, gate);
    input control;
    output gate;
    electrical control, gate;
    parameter real period = 10u from (0:inf);   // s
    parameter real edge   = 50n from (0:inf);   // s
    parameter real supply = 5;                  // V
    real begins;
    integer on;

    analog begin
        @(timer(0, period)) begin
            begins = $abstime;
            on = 1;
        end
        @(cross(($abstime - begins) / period - V(control), +1))
            on = 0;
        V(gate) <+ transition(on ? supply : 0, 0, edge);
    end
endmodule
```

- `timer(0, period)` happens at time 0 and then after every period. `$abstime` is the present time.
- (`$abstime` − `begins`) / `period` rises from 0 to 1 in every period. Where it crosses the control voltage, the
  pulse ends.

```spice deck
Pulses whose mean follows a voltage
.hdl "modulator.va"
.model pwm modulator period=10u
V1 control 0 pwl(0 0.3 2m 0.3 2.01m 0.7)
N1 control gate pwm
R1 gate out 1k
C1 out  0   100n
.tran 0.2u 4m 0 0.2u
.meas tran width  trig v(gate) val=2.5 rise=10 targ v(gate) val=2.5 fall=11
.meas tran mean   avg v(out) from=1.5m to=2m
.meas tran ripple pp  v(out) from=1.5m to=2m
.meas tran later  avg v(out) from=3.5m to=4m
.print tran v(control) v(out)
.end
```

<!-- slide: C1 out 0 [20n to 500n] -->

### By hand

The pulses are 3 us wide (simulated 3.00 us<!-- = width -->), so the filter behind them sees 0.3 · 5 V = 1.5 V on
average: 1.50 V<!-- = mean -->. With 0.7 it is 3.50 V<!-- = later -->. During a pulse, (5 − 1.5) V / 1 kΩ = 3.5 mA
charge 100 nF for 3 us, which is 105 mV. The ripple is 104 mV<!-- = ripple -->.

## Two rules

- **Never let an output jump.** `V(gate) <+ on ? supply : 0;` would change in no time, which no simulator can follow
  well. Put `transition` around values that jump. For a voltage that is smooth but too fast, there is
  `slew(x, up, down)`, which limits the speed.
- **Set in events what must be remembered.** A variable that no event sets starts anew at every point.

Modules with events do not work in every analysis. The [guide](../../guide/verilog-a.md#events-and-waveforms) has a
table.

## Try it

- Raise the disturbance `V2` in steps of 0.1 V. Its peaks go up and down by twice its amplitude. Once this is more
  than the hysteresis of 1 V, `out` flutters too.
  <!-- try: circuit 1: with V2 in clean sin(0 0.6 20k) -->
- Make `C1` of the modulator twice as large. The ripple halves to 54 mV<!-- = circuit 2: ripple with C1 out 0 200n -->, but the output follows the control more
  slowly. With ten times as much it never arrives before the control changes, and `ripple` measures the way there.
  <!-- try: circuit 2: with C1 out 0 1u -->
- Set the control voltage to 1.2. What does the gate do, and why?
  <!-- try: circuit 2: with V1 control 0 1.2 -->

## Question

Could the comparator use `@(cross(V(in) - high, +1))` in place of `above`?

<details>
<summary>Answer</summary>

Yes, except for the start. If the input is already above `high` when the simulation begins, it never *crosses* the
threshold, and the output would wrongly be low. `above` also happens at the beginning. That is why it exists.

</details>

Logic with many states is easier to write in [digital Verilog](../verilog.md), the sister of this language. One module can
have [both](mixed-modules.md), as the second half of this course shows.
