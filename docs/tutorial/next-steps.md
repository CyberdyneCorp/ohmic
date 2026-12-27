# Where to go next

You know the tools that solve most problems. This last lesson shows four that you may need one day, each with one
circuit, and where to read on.

## A steady state without the wait

A slow filter after a fast switch needs thousands of periods until it has settled. `.pss` looks for the **periodic
steady state** directly: the state that comes back after one period.

```spice deck
A steady state without the wait
V1 in  0   pulse(0 5 0 1u 1u 49u 100u)
R1 in  out 100k
C1 out 0   1u
.pss 10k 0 out 200 6
.meas pss level  avg v(out)
.meas pss ripple pp  v(out)
.meas pssinfo steady find stable
.end
```

The time constant is 100 ms, a thousand periods. `.tran` would have to compute several thousand of them. `.pss` finds
the mean value of 2.500 V<!-- = level --> and the ripple of 1.24 mV<!-- = ripple --> at once. By hand: 25 uA for 50 us
change 1 uF by 1.25 mV. `steady` is 1<!-- = steady -->, which means that the circuit really stays in this state.

Read on: [periodic steady state](../guide/analyses.md#periodic-steady-state), which also has harmonic balance (`.hb`)
for signals with two tones, and [noise around the steady state](../guide/analyses.md#noise-around-a-steady-state) (`.pnoise`), such as the
phase noise of an oscillator.

## Cables

A signal needs time to travel. If this time is not much shorter than its edges, a wire is a **transmission line**. It
has an impedance of its own, and its ends reflect.

![A pulse source with 10 Ω in series drives one end of a transmission line of 50 Ω and 5 ns. The other end has only 1 MΩ to ground.](cable.svg)

```spice deck
Echoes on a cable
V1 in 0   pulse(0 5 1n 0.1n 0.1n 100n 200n)
R1 in a   10
T1 a  0   b 0 z0=50 td=5n
R2 b  0   1meg
.tran 50p 60n 0 50p
.meas tran first  find v(b) at=8n
.meas tran second find v(b) at=18n
.print tran v(a) v(b)
.end
```

The 5 V arrive as 8.33 V<!-- = first --> at the far end, and 10 ns later there are 2.78 V<!-- = second -->. By hand:
the line first acts like a resistor of 50 Ω, so a wave of 5 V · 50 / 60 = 4.17 V sets off. At the open end it is
reflected completely, and the wave and its echo add up to 8.33 V. At the source, (10 − 50) / (10 + 50) = −2/3 of it
comes back, and so on.

**Try it:** make `R1` 50. The echo from the far end is then swallowed at the source, and `v(b)` stays at 5 V.

Read on: [transmission lines](../guide/netlist.md#transmission-lines), and
[S-parameters](../guide/analyses.md#s-parameters) for circuits at high frequencies.

## Digital parts

Simulating a counter with all its transistors is slow and rarely needed. Ohmic has gates and flip-flops that only know
0, 1 and unknown, and **bridges** between them and voltages.

![A clock source, a bridge A1 to logic, and two flip-flops A2 and A3. The inverted output of each leads back to its own D input, and that of A2 to the clock of A3.](counter.svg)

```spice deck
A counter of two bits
V1 clk    0 pulse(0 5 1u 10n 10n 1u 2u)
A1 [clk]  [dclk] tologic
A2 nq0    dclk null null q0 nq0 flop
A3 nq1    nq0  null null q1 nq1 flop
.model tologic adc_bridge(in_low=1.5 in_high=3.5)
.model flop    d_dff(clk_delay=10n ic=0)
.tran 10n 16u
.meas tran period0 trig v(q0) val=0.5 rise=1 targ v(q0) val=0.5 rise=2
.meas tran period1 trig v(q1) val=0.5 rise=1 targ v(q1) val=0.5 rise=2
.print tran v(clk) q0 q1
.end
```

A flip-flop takes over its input D whenever its clock rises. With the inverted output at D, it changes with every
clock. So `q0` has twice the period of the clock, 4.00 us<!-- = period0 -->, and `q1` twice that,
8.00 us<!-- = period1 -->. `null` stands for an input that is not used, here set and reset.

Read on: [mixed-signal circuits](../guide/mixed-signal.md).

## A model of your own

If no model fits your part, write one. **Verilog-A** is the language for it, and Ohmic reads it as it is. This file,
`varistor.va`, describes a varistor, which is nearly open below its nominal voltage and conducts surges above it:

```text
`include "disciplines.vams"

module varistor(p, n);
    inout p, n;
    electrical p, n;
    parameter real v1m = 430 from (0:inf);     // Voltage at 1 mA
    parameter real alpha = 30 from [1:inf);    // Steepness
    parameter real c = 500p from [0:inf);
    real v, current;
    analog begin
        v = V(p, n);
        current = 1m * pow(abs(v) / v1m, alpha);
        if (v < 0)
            current = -current;
        I(p, n) <+ current + ddt(c * v);
    end
endmodule
```

A module has terminals, parameters with their allowed ranges, and an `analog` block that calculates. `<+` adds a current
between two nodes, and `ddt` is the derivative with respect to time, here of the charge. You never write a time step or
a derivative for the solver. A netlist names the file with `.hdl`, and places the module with the letter `N`:

```spice
.hdl "varistor.va"
.model mov varistor v1m=430
N1 load 0 mov
```

The circuits on this page consist of one file, so this one cannot run here. In the
[simulator](https://cyberdynecorp.github.io/ohmic/#/simulator), open the example "Varistor in Verilog-A against a surge on the mains".
It adds a resistance in series to this model, and holds a surge of 2 kV at 704 V.

Read on: [models in Verilog-A](../guide/verilog-a.md).

## What Ohmic does not have

Do not search for these, because they are not there: transmission lines from measured
S-parameters or tables over the frequency, and MOSFET models other than levels 1 to 3, 6 and 9, BSIM3, BSIM4 and power
MOSFETs. The [plan](../plan.md) tells what may come, and
[differences from ngspice](../guide/differences-from-ngspice.md) has the whole list.

## How to go on

- Draw a circuit instead of typing it, in the [simulator](https://cyberdynecorp.github.io/ohmic/#/simulator). Its
  examples have amplifiers, oscillators and converters.
- Keep the [reference](https://cyberdynecorp.github.io/ohmic/docs/reference/) open while you write netlists.
- Install the [program](../guide/getting-started.md) for scripts, large sweeps and your own files.
- Take a circuit that you have on your desk. Simulate it, measure it, and find out why the two differ. Nobody learns
  more from a simulator than by finding out why it was wrong.
