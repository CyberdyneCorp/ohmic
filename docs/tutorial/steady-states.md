# Steady states

Many circuits repeat themselves: power supplies, oscillators, mixers. What matters is how they behave after they have
settled, and that can take a million periods. After this lesson you can ask for the settled state directly.

## A slow filter behind a fast switch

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

<!-- slide: C1 out 0 [100n to 10u] -->

The time constant is 100 ms, a thousand periods. `.tran` would have to compute several thousand of them. `.pss` looks
for the **periodic steady state**: it tries a starting voltage, computes *one* period, sees how far the end is from
the start, and corrects the start. This is Newton's method again, now for a whole period. It is called *shooting*.

`.pss 10k 0 out 200 6` asks for a frequency of 10 kHz, no time to settle before, 200 points in each period, and
6 harmonics, counted from the constant part. `out` is a node to look at, which matters for oscillators.

**By hand:** the source is on for half of the time, so the mean is 2.5 V: 2.500 V<!-- = level -->. Through 100 kΩ flow
25 uA for 50 us, which change 1 uF by 1.25 mV: the ripple is 1.24 mV<!-- = ripple -->.

`steady` is 1<!-- = steady -->: the circuit really stays in this state. A pencil on its tip has a steady state too,
but not a stable one.

## Two tones at once

A radio receiver moves a signal from a high frequency to a low one. A **mixer** does that: a strong tone of its own
switches or bends a transistor, and the weak signal is multiplied with it. The transistor is here a current source
with a square law, 10 mA/V² above 0.7 V, as a MOSFET has it.

```spice deck
A square law mixes two tones
VDD vdd 0 5
VLO lo  0  sin(1.5 0.5 100meg)
VRF g   lo sin(0 10m 90.7meg)
B1  d   0  i={10m*max(v(g)-0.7, 0)^2}
RD  vdd d  200
.hb 100meg 5 f2=90.7meg harmonics2=3
.meas hb wanted find vm(d) at=9.3meg
.meas hb strong find vm(d) at=100meg
.print hb v(d)
.end
```

<!-- slide Amplitude of VLO in V: VLO lo 0 sin(1.5 [0.1 to 0.75] 100meg) -->

The two tones have a common period of 10 us, a thousand periods of the fast one. If the second one were 90.7001 MHz,
it would be 10 ms. `.tran` and `.pss` would have to go through all of it. **Harmonic balance**, `.hb`, does not step
through time at all. It assumes that every voltage is a sum of sines, at the frequencies a · 100 MHz + b · 90.7 MHz,
and looks for the sizes of these sines at which all currents add up to zero. `5` is the largest a and `harmonics2=3`
the largest b.

### By hand

The square of a sum of two sines contains twice their product, and the product of two sines is half the sine of the
difference and half that of the sum. So the current at 100 − 90.7 = 9.3 MHz has the amplitude 10 mA/V² · 0.5 V · 10 mV
= 50 uA. Through 200 Ω this gives 10.0 mV, and the simulation has 10.0 mV<!-- = wanted -->.

The strong tone comes through as well: 2 · 10 mA/V² · 0.8 V · 0.5 V · 200 Ω = 1.60 V, simulated
1.60 V<!-- = strong -->. This is why a filter follows every mixer.

The picture shows lines and not curves: each is one frequency, and its height is the amplitude in decibels.

## Which one?

| Your circuit | Take |
| --- | --- |
| Switches and has steep edges | `.pss` |
| Bends smooth sines, or has two tones | `.hb` |
| Settles in a few periods | `.tran`, and look at the end |
| Oscillates by itself | Either; the [guide](../guide/analyses.md#periodic-steady-state) tells how |

## Try it

- Make `C1` of the first circuit ten times larger. The answer comes just as fast.
  <!-- try: circuit 1: with C1 out 0 10u -->
- Double `VRF`. The wanted signal doubles. Make the amplitude of `VLO` 0.75 V in place of
  0.5 V, and it grows by the same factor of 1.5, to 15.0 mV<!-- = circuit 2: wanted with VLO lo 0 sin(1.5 0.75 100meg) -->. Above 0.79 V the
  current is cut off for a moment in each period, and this rule ends.
  <!-- try: circuit 2: with VRF g lo sin(0 20m 90.7meg) -->
- Set `VLO` to `sin(0.7 0.5 100meg)`. Now the current is off for half of the time, and there are many more lines.
  <!-- try: circuit 2: with VLO lo 0 sin(0.7 0.5 100meg) -->

## Question

In the first circuit, how long would `.tran` need until `v(out)` is within 1 mV of its final mean, if it starts at 0
V?

<!-- ask Time in s within 5 %: 0.78 -->

<details>
<summary>Answer</summary>

The distance shrinks as 2.5 V · e^(−t / 100 ms). It is 1 mV after ln(2500) = 7.8 time constants, 0.78 s, which are
7800 periods with 200 points each. `.pss` computed a handful of periods.

</details>

Around a steady state there is also [noise](../guide/analyses.md#noise-around-a-steady-state) (`.pnoise`), such as the
phase noise of an oscillator, and for amplifiers [load-pull](../guide/analyses.md#load-pull).
Where the state changes slowly, as with a radio signal, there is [`.env`](../guide/analyses.md#modulated-signals).
What a small signal does around such a state, as in a mixer, is for [`.pac`](../guide/analyses.md#small-signals-around-a-steady-state).
