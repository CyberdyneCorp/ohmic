# Capacitors and coils

After this lesson you can predict how fast a capacitor charges, and why a circuit with a coil rings like a bell.

## A capacitor takes time

A capacitor stores charge, and its voltage is the charge divided by the capacitance. A resistor limits the current, so
the voltage cannot jump.

![A pulse source from in to ground, a 1 kΩ resistor from in to out, and a 1 µF capacitor from out to ground.](charging.svg)

```spice deck
A capacitor charges and discharges
V1 in  0   pulse(0 5 0 1u 1u 5m 10m)
R1 in  out 1k
C1 out 0   1u
.tran 10u 10m
.meas tran one  find v(out) at=1m
.meas tran two  find v(out) at=2m
.meas tran five find v(out) at=5m
.meas tran half when v(out)=2.5 rise=1
.print tran v(in) v(out)
.end
```

<!-- slide: R1 in out [100 to 10k] -->
<!-- slide: C1 out 0 [100n to 10u] -->

The product of resistance and capacitance is the **time constant**, here 1 kΩ · 1 uF = 1 ms. In every time constant
the voltage goes 63 % of the way that is left. The formula is 5 V · (1 − e^(−t / 1 ms)):

| After | By hand | Simulated |
| --- | --- | --- |
| 1 ms | 3.161 V | 3.160 V<!-- = one --> |
| 2 ms | 4.323 V | 4.323 V<!-- = two --> |
| 5 ms | 4.966 V | 4.966 V<!-- = five --> |

Half of the way takes ln 2 = 0.693 time constants, so 693 us. The simulation says 694 us<!-- = half -->. The
difference is real: the source needs 1 us to rise, which shifts everything by half of that.

### Where the simulation starts

Before the first step, `.tran` finds the operating point with the sources as they are at time zero. Here `V1` is 0 V
then, so the capacitor starts empty. To start from another voltage, give the capacitor an *initial condition* with
`ic=`, and tell `.tran` to use it with the word `uic`. With the lines `C1 out 0 1u ic=2.5` and `.tran 10u 10m uic`,
the voltage after 1 ms is 4.08 V<!-- = one with C1 out 0 1u ic=2.5 ; .tran 10u 10m uic -->.

## A coil keeps the current going

The current of a coil cannot jump, just like the voltage of a capacitor. Put both into one circuit, and energy swings
between them.

![A step source, a 20 Ω resistor and a 1 mH coil in series, and a 100 nF capacitor from out to ground.](ringing.svg)

```spice deck
A coil and a capacitor ring
V1 in 0   pulse(0 1 0 10n 10n 1 2)
R1 in a   20
L1 a  out 1m
C1 out 0  100n
.tran 0.5u 400u
.meas tran top    max v(out)
.meas tran period trig v(out) val=1 rise=1 targ v(out) val=1 rise=2
.print tran v(in) v(out)
.end
```

<!-- slide: R1 in a [5 to 100] -->
<!-- slide: C1 out 0 [20n to 500n] -->

- The input rises to 1 V, but the output shoots up to 1.729 V<!-- = top -->. When the capacitor reaches 1 V, current
  still flows in the coil, and it has nowhere else to go.
- One swing takes 63.2 us<!-- = period -->.
- The resistor turns energy into heat, so each swing is smaller than the one before.

### By hand

Without the resistor the frequency would be 1 / (2π √(L C)) = 15.9 kHz. How strongly the resistor damps is told by the
**damping ratio** R/2 · √(C / L) = 0.1. It lowers the frequency by the factor √(1 − 0.1²) = 0.995, which gives
15.8 kHz or 63.1 us. The first overshoot should be e^(−π · 0.1 / 0.995) = 0.729 of the step. Both agree.

## Try it

- In the first circuit, make `C1` ten times larger. The voltage no longer reaches 5 V before the pulse ends.
  <!-- try: circuit 1: with C1 out 0 10u -->
- In the second one, make `R1` 5 and then 100. Which rings longer?
  <!-- try: circuit 2: with R1 in a 5 -->
  <!-- try: circuit 2: with R1 in a 100 -->

## Question

For which value of `R1` does the overshoot of the second circuit disappear?

<!-- ask R1 in Ω within 5 %: 200 -->

<details>
<summary>Answer</summary>

When the damping ratio is 1: R = 2 · √(L / C) = 200 Ω. With this value the highest voltage is
1.000 V<!-- = top with R1 in a 200 -->. This is called *critical damping*. More resistance only makes the circuit
slower.

</details>
