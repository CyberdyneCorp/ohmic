# Frequency

A sine that goes into a circuit of resistors, capacitors and coils comes out as a sine of the same frequency, smaller
or larger and shifted in time. After this lesson you can compute this for all frequencies at once, and read the
result.

![A source for AC analysis from in to ground, a 1 kΩ resistor from in to out, and a 100 nF capacitor from out to ground.](low-pass.svg)

```spice deck
A low-pass filter over frequency
V1 in  0   dc 0 ac 1
R1 in  out 1k
C1 out 0   100n
.ac dec 20 10 1meg
.meas ac corner    when vdb(out)=-3.0103
.meas ac at_corner find vp(out) at=1591.55
.meas ac ten       find vdb(out) at=15.9155k
.meas ac hundred   find vdb(out) at=159.155k
.print ac v(out)
.end
```

<!-- slide: R1 in out [100 to 10k] -->
<!-- slide: C1 out 0 [10n to 1u] -->

- `ac 1` makes `V1` the source of a sine with an amplitude of 1 V for this analysis. `dc 0` is its value otherwise.
- `.ac dec 20 10 1meg` goes from 10 Hz to 1 MHz with 20 points per *decade*. A decade is a factor of ten, so there are
  five of them.

## What to look at

The page offers two pictures, magnitude and phase. Together they are called a **Bode plot**.

**Magnitude** is how large the output is. It has its own unit, the **decibel**: 20 · log₁₀ of the ratio between output
and input. Because the input is 1 V, the output in volts is that ratio.

| Decibels | Ratio |
| --- | --- |
| 0 dB | 1 |
| −3 dB | 0.71, half of the power |
| −6 dB | 0.5 |
| −20 dB | 0.1 |
| −40 dB | 0.01 |

**Phase** is how far the output lags, as part of a whole turn of 360°. At −90° it is a quarter of a period late.

At low frequencies nothing happens to the signal: the capacitor has time to follow. At high frequencies it does not,
and the output shrinks. This is a **low-pass filter**.

## By hand

The border between both is the **corner frequency** 1 / (2π R C) = 1592 Hz. There the output is 1/√2 of the input, or
−3.01 dB. The simulation finds this at 1592 Hz<!-- = corner -->, with a phase of −0.785<!-- = at_corner --> radians,
which is −45°. (`vp` gives radians, the picture degrees.)

Above the corner, a frequency ten times higher gives an output ten times smaller. At ten times the corner frequency it
is −20.0 dB<!-- = ten -->, at a hundred times −40.0 dB<!-- = hundred -->.

## Resonance

The circuit with a coil from the last lesson rang when it was hit. Here is the same circuit over frequency:

```spice deck
A series resonance
V1 in 0   dc 0 ac 1
R1 in a   20
L1 a  out 1m
C1 out 0  100n
.ac dec 500 1k 100k
.meas ac peak  max    vm(out)
.meas ac where max_at vm(out)
.print ac v(out)
.end
```

<!-- slide: R1 in a [2 to 200] -->

Near its own frequency, 15.8 kHz<!-- = where -->, the output is 5.02<!-- = peak --> times *larger* than the input. The
coil and the capacitor hand the energy to each other, and the source adds a little in every swing. The factor is the
**quality** √(L / C) / R =
5. A bell that rings long and a sharp peak are two views of the same thing.

## What `.ac` does not tell

`.ac` assumes that signals are so small that every part is linear: twice the input gives twice the output. An input of
1 V is therefore only a convenient number. If an amplifier with a supply of 12 V has a gain of 100, `.ac` shows 100 V
without hesitation. Use `.tran` to see limits.

## Try it

- Make `C1` in the first circuit ten times smaller. Where does the corner go?
  <!-- try: circuit 1: with C1 out 0 10n -->
- Exchange `R1` and `C1`: `C1 in out 100n` and `R1 out 0 1k`. The filter now lets high frequencies pass.
  <!-- try: circuit 1: with C1 in out 100n ; R1 out 0 1k -->
- Set `R1` in the second circuit to 2. How high is the peak?
  <!-- try: circuit 2: with R1 in a 2 -->

## Question

At which frequency does the first filter let exactly a tenth of the voltage pass?

<!-- ask Frequency in Hz within 2 %: circuit 1: tenth adding .meas ac tenth when vdb(out)=-20 -->

<details>
<summary>Answer</summary>

A tenth is −20 dB, so at about ten times the corner frequency. Exactly, the ratio is 1 / √(1 + (f / 1592 Hz)²) =
0.1, which gives √99 = 9.95 corners. `.meas ac tenth when vdb(out)=-20` finds
15.8 kHz<!-- = circuit 1: tenth adding .meas ac tenth when vdb(out)=-20 -->.

</details>
