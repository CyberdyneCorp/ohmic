# Noise and distortion

Two things limit how good a circuit can be. It adds something random to every signal, and it bends large ones. After
this lesson you can measure both.

## Noise

The electrons in a resistor move about, so there is always a small random voltage across it. It is described by its
**density**: how much falls into a band of 1 Hz. The unit is the volt per root hertz, because it is the *power* that
adds up, not the voltage.

```spice deck
Noise of a resistor behind a capacitor
V1 in  0   dc 0 ac 1
R1 in  out 10k
C1 out 0   100p
.noise v(out) V1 dec 20 1 1g
.meas noise density find onoise_spectrum at=1k
.meas noise total   param='onoise_total'
.print noise onoise_spectrum
.end
```

<!-- slide: R1 in out [100 to 1meg] -->

`.noise v(out) V1 dec 20 1 1g` computes the noise at `out` over frequency, and also how much noise at the source `V1`
would have the same effect. The numbers at the end are those of `.ac`.

### By hand

The density of a resistor is √(4 k T R), with Boltzmann's constant k = 1.38 · 10⁻²³ J/K and the temperature T = 300 K.
For 10 kΩ this is 12.9 nV per root hertz. The simulation finds 12.9 nV<!-- = density -->.

The capacitor cuts off the high frequencies. Over all of them, 6.44 uV<!-- = total --> remain, as an effective value.
The formula for this is short: √(k T / C). It gives 6.44 uV too.

## Distortion

A circuit distorts when its output is not proportional to its input. A pure sine then comes out with **harmonics**,
which are sines at two, three and more times its frequency.

![A 1 V, 1 kHz source, a 1 kΩ resistor from in to out, and two diodes in opposite directions from out to ground.](clipper.svg)

```spice deck
Two diodes clip a sine
V1 in  0   sin(0 1 1k)
R1 in  out 1k
D1 out 0   dsmall
D2 0   out dsmall
.model dsmall d(is=2.5n n=1.75 rs=0.5)
.tran 2u 3m 0 2u
.meas tran top max v(out)
.four 1k v(out)
.print tran v(in) v(out)
.end
```

<!-- slide Amplitude in V: V1 in 0 sin(0 [0.1 to 5] 1k) -->

Neither diode lets the output go far beyond 0.5 V: `top` is 548 mV<!-- = top -->. This circuit protects sensitive
inputs, and it is also the sound of many guitar pedals.

`.four 1k v(out)` takes the last period of 1 kHz and splits it into its harmonics. It needs the waveform at 200 places
in each period, so the longest step in `.tran` should be a two-hundredth of the period or less.

### What to look at

- The second, fourth and all other even harmonics are zero, apart from rounding. The reason is the symmetry: the lower
  half of the wave is a mirror image of the upper one. When you see even harmonics, something is not symmetrical.
- The **total harmonic distortion** puts the second to the ninth harmonic together and compares them with the first:
  17.8 %<!-- = thd v(out) -->.

## Try it

- In the first circuit, make `R1` 1k. The density falls by √10. What about the total?
  <!-- try: circuit 1: with R1 in out 1k -->
- Take `D2` out of the second circuit and look for even harmonics.
  <!-- try: circuit 2: without D2 -->
- For small signals, [`.disto`](../guide/analyses.md#distortion) computes distortion directly, without a waveform.

## Question

A sine of 0.3 V goes into the clipper instead of 1 V. Is the distortion a bit smaller, or much smaller?

<details>
<summary>Answer</summary>

Much smaller: 0.19 %<!-- = thd v(out) with V1 in 0 sin(0 0.3 1k) -->. At 0.3 V the diodes hardly conduct, and since
their current grows exponentially, the way from "hardly" to "strongly" is short. And the total noise of the first try
hardly moves: it is 6.43 uV<!-- = circuit 1: total with R1 in out 1k -->. More resistance makes more noise, but the
filter lets less of it pass.

</details>
