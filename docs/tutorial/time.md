# Sources and time

So far nothing moved. After this lesson you can make voltages that change, compute **waveforms**, which are values
over time, and tell when the simulator has taken too few steps.

![Two separate circuits: a pulse source with a resistor at node step, and a sine source with a resistor at node wave.](sources.svg)

```spice deck
Two voltages that change
V1 step 0 pulse(0 5 1m 0.1m 0.1m 2m 5m)
R1 step 0 1k
V2 wave 0 sin(1 2 500)
R2 wave 0 1k
.tran 20u 10m
.meas tran half  when v(step)=2.5 rise=1
.meas tran again when v(step)=2.5 rise=2
.meas tran high  max v(wave)
.meas tran low   min v(wave)
.print tran v(step) v(wave)
.end
```

<!-- slide Amplitude in V: V2 wave 0 sin(? [0.5 to 5] ?) -->
<!-- slide Frequency in Hz: V2 wave 0 sin(? ? [100 to 2k]) -->

## The sources

`pulse(0 5 1m 0.1m 0.1m 2m 5m)` lists, in this order:

| Value | Meaning |
| --- | --- |
| `0`, `5` | The two voltages |
| `1m` | The delay before the first edge |
| `0.1m`, `0.1m` | How long the voltage takes to rise, and to fall |
| `2m` | How long it stays at the second voltage |
| `5m` | The period, after which everything repeats |

`sin(1 2 500)` is a sine with a mean of 1 V, an amplitude of 2 V and a frequency of 500 Hz. The amplitude counts from
the middle to the peak, so this voltage goes from −1 V to 3 V.

## The analysis

`.tran 20u 10m` asks for a **transient analysis** of the first 10 ms, with results about every 20 us. `.print` names
the signals to show, and `.meas` takes one number from a waveform. [Lesson 11](sweeps.md) has more about `.meas`.

## What to look at

- `half` is the moment when the pulse passes 2.5 V for the first time: 1.05 ms<!-- = half -->. That is the delay and
  half of the rise time. The next pulse comes one period later, at 6.05 ms<!-- = again -->.
- `high` and `low` are 3.00 V<!-- = high --> and −1.00 V<!-- = low -->.

Real edges are never vertical, so give every pulse a rise and fall time that your circuit would have. If you write
0, the simulator takes the first number of `.tran` instead.

## Steps

A computer cannot follow a waveform at every moment. It computes points, and the picture joins them with lines. The
simulator chooses the distance itself, from how fast the capacitors and coils of a circuit change. This circuit has
none, so nothing tells it that something happens between the points. Look at a sine of 1 kHz with points that are too
far apart:

```spice deck
Steps that miss the waveform
V1 a 0 sin(0 1 1k)
R1 a 0 1k
.tran 0.95m 50m
.meas tran top max v(a)
.print tran v(a)
.end
```

Apart from its ends, the picture shows a clean, slow sine: only two and a half periods in 50 ms, where there should
be 50. Each point is right, but there is only about one per period. The same happens in films, when wheels seem to
turn slowly backwards.

The cure is the fourth number of `.tran`, the longest step that you allow. The third is the time from which results
are kept. With `.tran 0.95m 50m 0 10u` there are a hundred points in every period.

**A good rule:** let the longest step be a hundredth of the fastest thing that you want to see.

## Try it

- Put `.tran 0.95m 50m 0 10u` into the second circuit. Try `100u` as well.
  <!-- try: circuit 2: with .tran 0.95m 50m 0 10u -->
  <!-- try: circuit 2: with .tran 0.95m 50m 0 100u -->
- In the first circuit, replace the line of `V2` with `V2 wave 0 pwl(0 0 2m 3 6m 3 7m -1)`. `pwl` joins points of time
  and voltage with straight lines, for shapes that no other source has.
  <!-- try: circuit 1: with V2 wave 0 pwl(0 0 2m 3 6m 3 7m -1) -->

## Question

You want a square wave of 100 kHz between 0 V and 3.3 V, high for half of the time, with edges of 10 ns. How do you
write it?

<!-- ask Width of the pulse in s within 1 %: 4.99e-6 -->

<details>
<summary>Answer</summary>

`pulse(0 3.3 0 10n 10n 4.99u 10u)`. The period is 1 / 100 kHz = 10 us. The width counts from the end of the rising
edge to the start of the falling one, so for exactly one half it is 5 us less one edge. In practice `5u` does as well.

</details>
