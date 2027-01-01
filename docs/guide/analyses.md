# Analyses and measurements

A netlist may ask for several analyses. They run in the order written. The [reference](https://cyberdynecorp.github.io/ohmic/docs/reference/analyses/)
has an example of each to run.

| Statement | What it computes |
| --- | --- |
| `.op` | The operating point |
| `.dc V1 start stop step [V2 start stop step]` | Operating points over the value of a source, a resistor or `temp`, which expressions with `temper` follow. The first sweep varies fastest |
| `.tran step stop [start [max_step]] [uic]` | Waveforms over time |
| `.ac dec\|oct\|lin points start stop` | Small-signal response over frequency |
| `.noise v(out[,ref]) V1 dec\|oct\|lin points start stop [every]` | Noise density at the output, and referred to source `V1`; with `every` also the part of each element |
| `.tf v(out[,ref])\|i(V2) V1` | Gain from source `V1` to the output at DC, with input and output resistance |
| `.sens v(out[,ref])\|i(V1) [ac dec\|oct\|lin points start stop]` | Derivative of the output by every parameter, at DC or over frequency |
| `.pz in in_ref out out_ref cur\|vol pol\|zer\|pz` | Poles, zeros or both |
| `.sp dec\|oct\|lin points start stop [1]` | S, Y and Z parameters of the ports; a last `1` adds noise |
| `.disto dec\|oct\|lin points start stop [f2/f1]` | Harmonics of one tone, or the products of two |
| `.stb V1 dec\|oct\|lin points start stop` | The [gain of a feedback loop](#loop-gain) that passes through the source `V1`, with its phase and gain margin |
| `.pss`, `.hb` | The [periodic steady state](#periodic-steady-state) |
| `.pnoise v(out[,ref]) [V1] dec\|oct\|lin points start stop fund=...` | [Noise around a periodic steady state](#noise-around-a-steady-state), and phase noise |
| `.pac dec\|oct\|lin points start stop fund=... harmonics=...`, `.pxf v(out[,ref]) dec\|oct\|lin points ...` | [Small signals around a steady state](#small-signals-around-a-steady-state): the gain of a mixer, and how much of every source reaches an output |
| `.env tones=... nharms=... env_step=... env_stop=...` | [Modulated signals](#modulated-signals): envelopes, spectrum, neighbouring channels and errors of the symbols |
| `.loadpull load [source] polar\|rect points start stop points start stop fund=...` | [Load-pull and source-pull](#load-pull): power, gain and efficiency by the impedance at a port |

- `points` counts per decade or octave, or in total for `lin`.
- In `.tran`, the simulator chooses its own time steps, never longer than `max_step`. The default is the
  smaller of `step` and a fiftieth of the time shown. `start` only leaves out earlier results. `uic` starts from the `ic=`
  values without finding an operating point; the first row is then the first step after time zero.
- An oscillator or a latch can rest where the smallest disturbance would grow, and there is none in a calculation. If
  nothing moves in a `.tran` although a disturbance would grow by more than e^40 in that time, a warning says so. Start the
  circuit with [`.ic`](netlist.md). Circuits with delays, or with more than 200 unknowns, are not examined, because this would take longer than the analysis.
- `.ac` and `.noise` linearise the circuit at its operating point. Sources take part with their `ac` value.
- In a nested `.dc`, the value of the second source is a column of its own, such as `sweep(v2)`.
- The noise columns are `onoise_spectrum` and `inoise_spectrum`, in volts (or amperes, at the input of a
  current source) per root hertz. A second table with one row has the totals over the sweep,
  `onoise_total` and `inoise_total`, unless there is only one frequency.
- A last number after the frequencies of `.noise` asks for [the noise of each element](#noise-of-each-element).

## Noise of each element

With one more number, as in `.noise v(out) V1 dec 10 1k 1meg 1`, the tables also show where the noise comes from:

| Column | Meaning |
| --- | --- |
| `onoise_q1` | The density at the output from `q1`. The squares of all elements add up to that of `onoise_spectrum` |
| `onoise_q1_ib` | The part of it from one mechanism |
| `onoise_total_q1`, `onoise_total_q1_ib` | The same over the whole sweep, in the second table |
| `inoise_total_q1`, `inoise_total_q1_ib` | The same referred to the input |

The mechanisms have the names of ngspice: `thermal` of a resistor, `id` of a channel or a junction, `ib` and `ic` of a
bipolar transistor, `1overf` for flicker noise, and `rd`, `rs`, `rb` and so on for the resistance of a terminal. An element in
a subcircuit is `onoise_x1.r1`; `onoise_r.x1.r1` in `.print` and `.save` means the same.

As in ngspice, the number is also an interval: with 5 the first table only has every fifth frequency, but the totals count all
of them. In the PSpice and HSPICE dialects, where it thins out a printed list, the table keeps every frequency. `.print noise
onoise_q1` chooses a column, and `.meas noise share param='onoise_total_q1/onoise_total'` calculates with the totals.

## Transfer function

`.tf v(out) V1` gives `transfer_function`, `v1#input_impedance` and `output_impedance_at_v(out)`, or
`v2#output_impedance` for `i(V2)`. A value of 1e20 stands for an open circuit, as in ngspice.

## Sensitivity

`.sens` gives the change of the output per unit of each parameter, as if the change were small:

- `r1`, `c1`, `l1`, `k1`, `v1`, `i1` for the value of the element; `v1_acmag` and `v1_acphase` (per degree) in AC;
- `m1_w`, `q1_area` or `r1_tc1` for a parameter of the element;
- `d1:is` for a parameter of its model, changed for this element alone;
- `t1_z0`, `t1_td`, `o1:r`, `y1_len` or `y1:c` for a transmission line. A coupled line `P` has a column for its length, but none for its
  matrices, and a warning says so.

The list has the values of the elements, sizes, temperature where it matters, and the parameters written in a
model card. A model parameter left at its default, or given as zero, is not listed; write its value to see it.
Parameters that choose an equation and expression sources are left out too.

- Over frequency the result includes the shift of the operating point: a resistor that changes the bias of
  a transistor also changes its gain.
- The derivative by an inductance keeps the mutual inductances of `K` elements. The one by `k1` changes them.

```spice deck
What sets the output of a divider with a diode
V1 in  0   5
R1 in  out 1k
R2 out 0   2k
D1 out 0   dm
.model dm d(is=1e-14 n=1.05)
.sens v(out)
.end
```

## Poles and zeros

`.pz in 0 out 0 vol pz` examines the transfer from the voltage between the first two nodes to that between
the next two; with `cur` a current enters the first pair instead. The results `pole(1)`, `zero(1)` and so on are complex, in
radians per second, from the smallest to the largest.

- Voltage sources with an `ac` value, `ac 0` included, are taken out of the circuit, because the request says where the
  signal enters. The others hold their voltage. With `vol`, a source across the input therefore needs an `ac` value.
- A root that is both a pole and a zero is listed in both, for example that of a part the output does not feel.
- The matrix is handled as a whole: a circuit may have up to 1500 nodes and branches. 300 take about half a second, and
  700 about five.
- Stages that do not act back on one another, such as the factors of a `laplace` source, are solved one by one.
- Single roots are right to about 10 digits, also when they lie many decades apart. The exception is a root set by a
  conductance that is lost beside a larger one at the same node, such as a leak of 1e12 ohms next to 1 ohm. A root of multiplicity `m` splits
  into a cluster with a relative width near 1e-15 to the power `1/m`: 1e-5 for three equal poles is not a mistake.
- Lossless resonances may show a real part of 1e-12 of their frequency or less instead of zero.

## S-parameters

A voltage source with `portnum` is a port. Ports are numbered from 1 without gaps:

```spice deck
Attenuator between two ports
V1 in  0   portnum 1 z0 50
V2 out 0   portnum 2 z0 50
R1 in  a   16.6
R2 a   0   66.9
R3 a   out 16.6
.sp dec 10 1meg 1g
.meas sp loss find db(s_2_1) at=100meg
.end
```

- `z0` is the reference impedance, 50 ohms by default. It is in series with the source in **every** analysis, as in
  ngspice, so the operating point sees it too.
- `pwr` and `freq` make the port send a cosine in `.tran`. Its amplitude behind `z0` is `2 sqrt(pwr z0)`, as in ngspice.
- The columns are `s_1_1`, `s_2_1` and so on, the same with `y` and `z`, and `rbase`, the impedance of port 1. `z0_2` appears
  when port 2 has another one. A matrix that does not exist is `NaN`.
- With noise, `cy_1_1` and so on are the correlations of the noise currents of the shorted ports in A²/Hz. Two ports also have the
  noise figure `nf` and the lowest one `nfmin` in decibels, the best source reflection `sopt` and the
  noise resistance `rn` in ohms.
- `ohmic run deck.cir -o filter.s2p` writes a Touchstone 1.1 file. It has one reference impedance, so parameters of ports that
  differ are converted to that of port 1.

## Distortion

`.disto` computes the weak distortion of small signals from the curvature of the circuit at its operating point.
`distof1 magnitude phase` on a source is the first tone, `distof2` the second.

| Request | Results | `.meas` name |
| --- | --- | --- |
| Without `f2/f1` | Second and third harmonic | `disto2`, `disto3` |
| With `f2/f1`, between 0 and 1 | Products at `f1+f2`, `f1-f2`, `2 f1-f2` | `distosum`, `distodiff`, `distoim3` |

```spice deck
Harmonics of a diode with 10 mV of signal
V1 in 0   0.6 distof1 10m
R1 in out 1k
D1 out 0  dm
.model dm d(is=1e-14)
.disto dec 1 1k 10k
.meas disto2 second find vm(out) at=1k
.meas disto3 third  find vm(out) at=1k
.end
```

- Values are amplitudes, listed at the frequency of the first tone. The second tone stays at `f2/f1` times the start
  frequency while the first one is swept, as in ngspice.
- Doubling the signal multiplies second-order results by four and third-order results by eight. This holds only
  while the signal is small beside the 26 mV of a junction; use `.tran` for larger ones. The analysis takes any size,
  because it knows only the derivatives at the operating point, which do not tell where the rule ends.

## Loop gain

Feedback makes an amplifier exact, and may make it swing. The gain once around the loop tells how far it is from that. `.stb` measures it without cutting the
loop, so the operating point stays as it is:

1. Put a voltage source of 0 V into the wire that carries the signal of the loop. One that is there already, for a current or with an `ac` value, will do.
2. Name it in `.stb`, with the frequencies as in `.ac`.

```spice deck
Follower with a capacitor at its output
Vin   in  0   pulse(0 1 1u 10n 10n 1 2)
E1    a   0   in fb 100k
R1    a   b   1k
C1    b   0   16u
E2    c   0   b 0 1
R2    c   out 100
C2    out 0   2n
Vloop out fb  0
.stb Vloop dec 20 1 100meg
.print stb db(loop_gain) phase
.meas stbinfo margin    find phase_margin
.meas stbinfo crossover find phase_margin_frequency
.end
```

The loop gain is 1 at 732 kHz, and 47 degrees are left there. So the output goes 21 % too far after a step, as `.tran 1n 12u` shows. With 100 pF in place of
2 nF the margin is 86 degrees, and nothing rings. [`examples/loop_gain.cir`](../../examples/loop_gain.cir) has an amplifier of ten transistors.

The table `stb` has the columns `loop_gain`, a complex number, and `phase` in degrees. The table `stbinfo` has single values:

| Name | Meaning |
| --- | --- |
| `phase_margin` | How many degrees the phase is from half a turn where the loop gain is 1 |
| `phase_margin_frequency` | The frequency of this |
| `phase_margin_count` | At how many frequencies the loop gain is 1 |
| `gain_margin` | By how many decibels the loop gain is below 1 where the phase is at half a turn |
| `gain_margin_frequency` | The frequency of this |
| `gain_margin_count` | At how many frequencies the phase is at half a turn |
| `stable` | 1 if the circuit returns to its operating point after a small disturbance, 0 if the disturbance grows, 0.5 if this is not known |

- **Sign.** With negative feedback the loop gain is positive at low frequencies, and its phase begins at 0. The closed loop has the gain `T / (1 + T)` times the ideal
  one, so it swings where `T` is -1. Some simulators give `-T`, with a phase that begins at 180 degrees.
- **Phase.** It has no jumps of a whole turn. It starts where the slope of the gain puts it: at 0 for a flat gain, at -90 for an integrator, at 90 behind a coupling
  capacitor, and at -180 with positive feedback. Below a gain of 1e-12 there are only rounding errors, and the phase keeps its value, or is not a number if there was none before.
- **Several crossings.** `phase_margin` is the smallest one, and `gain_margin` the one closest to 0 dB. The others are in `stb`:
  `.meas stb second when db(loop_gain)=0 cross=2`. Whole turns from before the loop gain rises above 1, such as those
  in front of a resonance, do not count for `phase_margin`, because the signal then is too small to keep itself up.
- **No crossing.** A margin is not a number if there is none between `start` and `stop`, and the count is 0. A limit for it in a [specification](specifications.md) is then missed.
  Two poles never turn the phase by a whole half turn, so such a loop has no gain margin.
- **Below zero.** A `phase_margin` below zero belongs to a loop that swings, unless another loop holds it. A `gain_margin` below zero says by how much the gain has to fall before the loop comes
  to rest. If `stable` is 1, it says instead by how much the gain may fall before the loop swings.
- **Precision.** The circuit is solved at the margins themselves, so they do not depend on `points`. But a sharp resonance that lies between two points is not seen.

### Where the source goes

The method is that of Tian, Visvanathan, Hantgan and Kundert ("Striving for small-signal stability", 2001), which goes back to Middlebrook ("Measurement of loop gain in
feedback systems", 1975). One volt in the source and one ampere beside it, both at the same operating point, count the load on either side. So the source may sit at the output
of an amplifier, at its input or within the feedback, and the result is the same. Two things matter:

- **The whole signal of the loop** has to pass through the source. If a second path goes around it, `.stb` shows the gain of one path while the other one stays closed. That is a true
  number, but its margins are not those of the circuit. In an amplifier with a phase margin of -2 degrees, such a source has shown -24. Look for the
  one wire that stops all feedback when it is cut, such as the input of the amplifier.
- **Loops in the amplifier**, such as a compensation or an emitter follower, stay closed. A loop through several stages can have a good margin while one of them swings by itself. Measure such loops
  with a source of their own. A capacitor from the output to the input of a stage also passes signals backwards. They count, and the gain then
  changes a little with the place, mostly beyond the crossover.

`stable` covers all of this, since it does not come from the loop gain but from the natural frequencies of the whole circuit. A warning tells when it is 0. It is 0.5 with
transmission lines, delays and responses to each frequency, and for circuits with more than 200 unknowns, and where a growth is so slow beside the rest of the circuit that the digits do not tell. Use `.tran` with a small step there. With 1, margins can still be small.

The source may be in a subcircuit, as in `.stb x1.vloop dec 20 1 100meg`. A source with an end at ground or with a resistance of its own, such as a port, is an error.

### Differential loops

A pair of wires has two loops, one for the difference and one for the mean. Ideal transformers part them, and each gets a source of its own:

```spice deck
Differential amplifier with the gains 20 and 2 in its loops
.subckt balun p n diff mean
Ed x 0 p n 1
Vd x diff 0
Ep y z p 0 0.5
En z 0 n 0 0.5
Vm y mean 0
Fd p n Vd 1
Fp p 0 Vm 0.5
Fn n 0 Vm 0.5
.ends
G1 outp 0 inp 0 11m
G2 outp 0 inn 0 -9m
G3 outn 0 inn 0 11m
G4 outn 0 inp 0 -9m
R1 outp 0 1k
R2 outn 0 1k
C1 outp 0 1n
C2 outn 0 1n
X1 outp outn d1 m1 balun
X2 inp  inn  d2 m2 balun
Vdiff d1 d2 0
Vmean m1 m2 0
.stb Vdiff dec 20 1k 100meg
.stb Vmean dec 20 1k 100meg
.end
```

This needs two halves that are alike. Otherwise the two loops act on one another, and a margin holds for one of them with the other closed.

### What the margins do not say

- They hold for small signals at one operating point. An amplifier whose output current reaches a limit, or that starts from 0 V, can swing in spite of them. Try
  the loads, temperatures and corners that occur, for instance in a [specification](specifications.md).
- They are two distances from -1, and the loop gain may come closer to it between them. Look at it as a Nyquist plot [in the browser](browser.md).
- A converter with switches, or an amplifier with a chopper, has no operating point at which its loop works. Average it over a period, as
  [`examples/buck_averaged.cir`](../../examples/buck_averaged.cir) does. [`.pac`](#small-signals-around-a-steady-state) gives the gain of such a circuit from a source to a node around its
  periodic steady state, but no loop gain.

## Periodic steady state

These analyses find the state in which a circuit repeats itself, without waiting until it has settled. The netlists in
[`examples/periodic`](../../examples/periodic) and `examples/script_tuning.cir` show what they are good for, with results that agree with ngspice.

| Statement | Method |
| --- | --- |
| `.pss frequency settling_time node points harmonics [iterations [tolerance]] [uic]` | Shooting |
| `.hb f1 harmonics [points [iterations]] [f2=... [harmonics2=...] [order=...]] [osc=node]` | Harmonic balance |

[`.pnoise`](#noise-around-a-steady-state) finds the noise around such a state, and [`.loadpull`](#load-pull) such a state for
every impedance at a port. [`.env`](#modulated-signals) lets the state change slowly.

- `.pss` has the form of ngspice. As there, `harmonics` counts the constant part: 6 means up to the fifth. In `.hb`
  it is the highest harmonic. `iterations` is 50 unless given, and `tolerance` 1e-3.
- Whether a circuit is driven or oscillates by itself follows from its sources. In a driven circuit, every source has to
  repeat with the frequency given. For an oscillator that frequency is a first guess, and `node` (or
  `element#branch`) is where the oscillation shows. `.hb` finds an oscillation only with `osc`.
- A source with a delay counts as periodic from its start on. `.hb`, and `.pss` without settling time, wait for it. If the
  settling time of `.pss` ends before a source has started, this is an error. A warning tells of a source that
  was active before and changes again later, such as a supply that is switched off. The next kick of an oscillator needs none.
  Only the corners of `pulse`, `pwl`, `exp` and the delay of `sin` tell; a step made by an expression in `time` can escape, as nothing says
  where an expression has its corners.
- `trnoise`, `trrandom` and `vmrf` never repeat, so they are an error with these analyses. [`.env`](#modulated-signals) follows `vmrf`.
- Digital parts, bridges and code models that remember the past are an error too: `astate`, `delay`, `int` with limits,
  `memristor`, `oneshot`, `seegen`, `square` and `triangle`. So is `xfer`, which only says what happens at each frequency.
- Harmonic balance takes [transmission lines](netlist.md#transmission-lines) and models with `absdelay` as `.ac` does, without any error of time steps. Shooting cannot, since
  the state of a line is all that travels on it. So `.pss` and `.pnoise` use harmonic balance for such circuits, with a quarter of `points` as the
  number of harmonics, and say so in a warning: the settling time, `uic` and `tolerance` do not count, and `stable` is 0.5 for "not known". The line `U`
  consists of resistors and capacitors and needs none of this.
- A line has many resonances. `.hb` with `osc` and `.pss` look for the oscillation near the frequency given, without a transient analysis before or after
  it, and a warning says so. Compare with `.tran` which one the circuit takes. [`examples/periodic/stub_oscillator.cir`](../../examples/periodic/stub_oscillator.cir)
  has a shorted line as its resonator.
- `f2` adds a second tone, which need not have a common period with the first. Products `a f1 + b f2` are kept up
  to `harmonics` of the first tone, `harmonics2` of the second, and `order` for the sum of both numbers.
- `points` per period below twice the highest harmonic plus one are raised, with a warning.
- MESFETs and MOS transistors of level 1 to 3 always use the [conserving gate charge](accuracy.md#gate-charge) here.
  A warning tells when that differs from `.tran`; `.options moscharge=conserving` makes both the same.
- Results are `pss` and `hbtime` (waveforms over one period), `pssfreq` and `hb` (peak amplitudes by frequency, as complex
  numbers), `pssinfo` and `hberror` (quality, below). These are also the names for `.meas`. For `.print` they are
  `pss` and `hb`. There is no `hbtime` for two tones.

| Question | `.pss` | `.hb` |
| --- | --- | --- |
| Two tones | No | Yes |
| Edges, switches | Good | Poor: hundreds of harmonics, or no solution |
| Relaxation oscillators | Good with enough `points`, see [below](#shooting) | Poor: hundreds of harmonics, or an error |
| Smooth waveforms, small distortion | Good; the error falls with the square of the step | Best; every harmonic more divides the error |
| Weakly damped resonance far above the fundamental | Slow | Slow, or no solution |
| Crystal oscillators | Up to 300 `iterations` | Fast, with a good first guess of the frequency |
| Is the state stable? | Yes, `stable` | Not told |

The two share nothing but the device models. If both give the same amplitudes, they are right.

### Shooting

```spice deck
Supply with a slow filter
V1 in 0 sin(0 12 50)
D1 in out dm
C1 out 0 4700u
R1 out 0 100
.model dm d(is=1n n=1.8 rs=0.05)
.pss 50 0 out 200 10
.meas pss ripple pp v(out)
.meas pssinfo steady find stable
.end
```

`.pss` looks for a state that comes back after one period. It first runs a transient analysis for `settling_time`, which
only has to bring the circuit near its steady state and may be 0 for driven circuits. An oscillator needs time to
start, or `uic` with initial values. Time is saved where a circuit settles slowly, as with filters, bias
networks and resonators. One that settles in a few periods is as fast or faster in `.tran`.

`pssinfo` holds single values:

| Name | Meaning |
| --- | --- |
| `frequency` | The fundamental frequency |
| `error` | Estimated error of the time steps: the most by which an amplitude is off, relative to the largest value of its signal, or that of the frequency |
| `stable` | 1 if the circuit returns to this state after a small disturbance. With 0, no real circuit and no `.tran` stays in it. 0.5 if a multiplier of an oscillator is too close to 1 to tell |
| `multiplier1`, ... | How many times larger a small disturbance is after a period, for up to ten kinds of disturbance (sizes of the Floquet multipliers) |
| `angle1`, ... | The angles of these multipliers in degrees. 180 means that the disturbance changes its sign every period, others that it turns |
| `phase` | Only for an oscillator: the multiplier of its phase. The exact value is 1, and the distance from it tells how good the other multipliers are. A smaller `reltol` or more `points` improve it |

- `points` is the least number of time steps in a period. Corners of sources get steps of their own, there are at least 8
  steps per period of the highest harmonic, and steps are divided until `error` is within `reltol`.
- `tolerance` limits the last correction of the state, relative to the largest value in the period.
- A frequency guess that is too low by a whole factor still gives the true fundamental, if it is the true one within the
  first 24 harmonics.
- A driven circuit that repeats only after two or more periods has no stable state with the period given, and `stable` is 0
  then. Ask for a half or a third of the frequency.
- The steps of an oscillator follow its edges: none takes a signal further than about 2 % of its swing. So 200 `points` are
  enough for a Schmitt trigger of 4.6 kHz with edges of 1 us or 100 ns. If its edges take 10 ns, about one attempt in three still
  fails. This is an error, never a wrong result; try another guess of the frequency or number of `points`, or use `.tran`.
- An ideal inductor across a voltage source keeps any direct current it once had, so there is no single steady state. This
  is an error; a small series resistance helps. So is an oscillation that dies out.
- Oscillators with crystals take thousands of periods to settle, which `.pss` saves, but may need more than 50
  `iterations`. Circuits with a weakly damped resonance far above the fundamental need many steps: use a `reltol` of 1e-3 for them.
- The effort grows with the number of capacitors and inductors: about 1 s with 400 charges, 15 to 30 s with 1600.

### Harmonic balance: are there enough harmonics?

`.hb` estimates its own error with twice the harmonics and points, and reports it in the table `hberror`. Each error is that of
the worst node or branch, as a share of half its swing. The table also has `frequency`, that of the first tone, which an
oscillator finds.

| Column | Meaning | If it is too large |
| --- | --- | --- |
| `truncation` | Change of the amplitudes shown, if the harmonics left out were there | More `harmonics` |
| `aliasing` | Change of the amplitudes shown, with more points in time | More `points` |
| `omitted` | Largest amplitude that was left out, which the waveforms lack | More `harmonics` |

These are estimates, not bounds. They look only near the solution: with few harmonics the true error has been three times as
large, and much more for relaxation oscillators. A value near or above 1 means that the result is of no use. The values
are not numbers if the check would take more than 2 GiB.

Warnings tell of the following:

| Warning about | Limit |
| --- | --- |
| `truncation`, `aliasing` | 1 % |
| `omitted` | 10 %, as every waveform with corners lacks some harmonics |
| A source whose harmonics up to the highest hold too little of its alternating power, such as a short pulse. It may then not even switch a device | 90 % |
| An oscillator that moves with another frequency or amplitude in a short transient analysis from the solution on | 1 %; from 10 % on it is an error, which tells the frequency seen |

The harmonics of `pulse` and `pwl` sources are exact, however short the pulse is. A narrow pulse still needs harmonics
up to about the reciprocal of its width, or `.pss`.

```spice deck
Rectifier in its steady state
V1 in 0 sin(0 5 10k)
D1 in out dm
C1 out 0 1u
R1 out 0 1k
.model dm d(is=1n n=1.8 rs=0.5)
.hb 10k 60
.meas hbtime ripple pp v(out)
.meas hberror lost find truncation
.end
```

Limits of harmonic balance:

- Relaxation oscillators and very long chains of gates may not converge. With too few harmonics their equations also have
  solutions that are no oscillation of the circuit; these are refused.
- The node after `osc` has to show the fundamental. One with only even harmonics, such as the common emitter of a pair, is an
  error.
- A solution is not checked for stability, and there is no warning: the equations say what repeats, not what a disturbance does. `.pss` tells it with `stable`.
  A circuit with several steady states gives one of them.
- An oscillator is first followed for some periods. If its bias takes hundreds of periods to settle, as with crystals, no
  oscillation shows, and the frequency given has to be good: within 0.02 % for `examples/oscillators/pierce_crystal.cir`.

### Noise around a steady state

`.noise` holds for a circuit at rest. In a mixer, a switched filter or a chopper the noise of a device follows its bias over the
period, and what appears at one frequency comes from all frequencies a whole number of fundamentals away. `.pnoise` finds the
periodic steady state by shooting, as `.pss` does, and adds up all of this:

```text
.pnoise v(out[,ref]) [V1] dec|oct|lin points start stop fund=frequency
+       [settle=0] [points=200] [iterations=50] [tolerance=1e-3] [uic]
+       [harmonic=0] [input=...] [osc=node]
```

```spice deck
Mixer from a sine and a multiplier
V1 in 0 0
R1 in a 1k
C1 a 0 100p
Vlo lo 0 sin(0 2 10meg)
B1 out 0 v=v(a)*v(lo)
R2 out 0 1k
.pnoise v(out) V1 dec 10 1k 1meg fund=10meg input=1
.meas pnoise low find onoise_spectrum at=10k
.end
```

| Setting | Meaning |
| --- | --- |
| `V1` | Optional: the source to which the noise is referred, as in `.noise` |
| `points`, `start`, `stop` after `dec` | Offsets from the harmonic of the output, as in `.noise` |
| `fund` | The frequency with which the sources repeat, or a first guess for an oscillator |
| `settle`, `points=`, `iterations`, `tolerance`, `uic` | As in `.pss` |
| `harmonic` | The output is at this many times the fundamental plus the offset. 0 unless given, 1 for an oscillator |
| `input` | The input is at this many times the fundamental plus the offset; that of the output unless given. It may be negative: with `input=-1` a signal just below the fundamental counts |
| `osc` | A node, or `element#branch`, where a circuit without changing sources oscillates. The result is its phase noise |
| `harmonics` | Finds the steady state by [harmonic balance](#noise-by-harmonic-balance) with so many harmonics |

The table `pnoise` has these columns:

| Column | Meaning |
| --- | --- |
| `frequency` | The offset |
| `onoise_spectrum` | Noise at the output in volts per root hertz |
| `inoise_spectrum` | The same divided by the gain from `V1`, where one is given. The noise of all other frequencies that reach the output is in it, so this is a single-sideband value |
| `phase_noise` | Only for an oscillator: L(f), the power in 1 Hz on one side relative to the carrier, in dBc/Hz |
| `onoise_r1`, `onoise_q1`, ... | The part of every element. Their squares add up to that of `onoise_spectrum` |

The table `pnoiseinfo` has single values, for `.meas pnoiseinfo j find jitter` and similar:

| Name | Meaning |
| --- | --- |
| `frequency` | The fundamental |
| `error` | The largest change of a noise power, as a share, when all time steps were halved |
| `onoise_total`, `inoise_total` | Noise over all offsets, as in `.noise`; not for an oscillator |
| `amplitude` | Peak of the oscillation at the harmonic |
| `diffusion` | The mean square of the shift in time that white noise adds in each second, in seconds |
| `linewidth` | Full width of the spectral line at half its height, from white noise |
| `jitter` | Standard deviation of the length of one period, from white noise |
| `limit` | The last offset up to which the noise power at the output is that of the phase within 10 %; 0 if there is none |

- `.print pnoise` and `.meas pnoise` name these columns.
- A circuit whose bias does not change gives exactly `.noise`. The density is the mean over the period: noise that is stronger at
  some moments is not told apart from noise that is steady.
- Steps are divided until the noise is within `reltol`, but not below 1e-4. If this takes more than 2 GiB or ten divisions, it
  is an error.
- Flicker noise is a slow change of a conductance, so that it turns with the current: an alternating current without a constant
  part has it beside the harmonic, not at low offsets. A compiled model does not tell the direction of this current; that of the
  voltage between the two nodes of the noise counts then. Noise from closer to zero than a thousandth of the fundamental, or
  than the smallest offset if this is less, counts as coming from there. The sum would have no limit at a harmonic otherwise.
- For an oscillator only the phase counts, by the method of Demir, Mehrotra and Roychowdhury. This holds next to the harmonic,
  not at offsets near the fundamental or beyond the width of the resonance, where noise of the amplitude and noise that is added
  behind the oscillator are as large. A warning tells when `stop` is beyond the value `limit`. White noise makes a line of
  finite height. Flicker noise is treated as in Demir's extension to colored noise, which holds at offsets well above the width
  of the line. A warning tells when `start` is within it.
- What jumps at a moment that a voltage decides, such as `if(v(a)>1,1,0)`, has no derivative that shows how noise shifts this
  moment. `.pnoise` gives a warning if something jumps, and an error if an oscillation depends on it. Use a steep `tanh` instead.
- What `.pss` refuses is refused here too. With transmission lines the steady state comes from [harmonic balance](#noise-by-harmonic-balance).
- Relaxation oscillators take many more steps than `.pss` does: how noise shifts an edge is decided while the circuit switches.

#### Noise by harmonic balance

`.pnoise ... fund=frequency harmonics=count` without `f2` does the same with the steady state of `.hb`, also for an oscillator with `osc`. This is the way for circuits
with transmission lines, and `.pnoise` takes it by itself for them, with a quarter of `points` as `harmonics`. The noise of lossy lines counts, with its density at each
frequency, as in `.noise`.

- `error` is then the change by half as many harmonics again, as with [two tones](#noise-with-two-tones). Circuits that switch need many harmonics, and are faster without
  `harmonics`.
- `settle`, `tolerance` and `uic` are an error with `harmonics`, and do not count where a line decides.
- For the phase noise next to a harmonic of an oscillator both ways use the same formula.

#### Noise with two tones

With `f2` the steady state comes from harmonic balance, as `.hb` finds it. Noise then reaches the output from all products
`a f1 + b f2` of both tones. This gives the noise of a mixer whose input has a strong signal beside the wanted one:

```text
.pnoise v(out[,ref]) [V1] dec|oct|lin points start stop fund=f1 f2=... harmonics=...
+       [harmonics2=...] [order=...] [points=...] [iterations=50]
+       [harmonic=0] [harmonic2=0] [input=...] [input2=...]
```

| Setting | Meaning |
| --- | --- |
| `f2`, `harmonics`, `harmonics2`, `order`, `points=`, `iterations` | As in `.hb`. They also say which products convert noise |
| `harmonic`, `harmonic2` | The output is at `harmonic f1 + harmonic2 f2` plus the offset |
| `input`, `input2` | The same for the input. If only one is given, the other is 0; without both, the input is at the product of the output |

[`examples/periodic/blocked_mixer.cir`](../../examples/periodic/blocked_mixer.cir) computes a noise figure from `inoise_spectrum`. With a
source resistance of `Rs` in the circuit it is `10 log10(inoise^2 / (4 k 290 Rs))`, for a single sideband. The impedance `z0` of a
port has no noise in Ohmic outside `.sp`, so put a resistor there.

- The tables are the same. `pnoiseinfo` has both frequencies, `frequency` and `frequency2`. Its `error` is the change of the noise power at the
  first and last offset if noise is converted by half as many harmonics again. A warning tells when this is above 1 %. With slowly falling
  harmonics the true error is about twice that. The error of the steady state itself is that of `.hb`, with its warnings.
- `settle`, `tolerance` and `uic` belong to the other method and are an error here, and so is `osc` with two tones.
- Whether the steady state is stable is not checked.
- If both tones and the output have a common period, `.pnoise` with one tone at the common divisor gives the same by the other method.
- Transmission lines work, with the noise of their losses.

### Small signals around a steady state

`.ac` finds what a small signal does in a circuit at rest. In a mixer, a sampler or an amplifier driven hard, a small signal at one frequency appears
at many, a whole number of fundamentals apart. `.pac` and `.pxf` find the steady state by harmonic balance, and the ways between these frequencies:

```text
.pac dec|oct|lin points start stop fund=frequency harmonics=count
+    [harmonic=0] [input=...] [points=...] [iterations=50]
.pxf v(out[,ref]) dec|oct|lin points start stop fund=frequency harmonics=count
+    [harmonic=0] [input=...] [points=...] [iterations=50]
```

| Statement | Question | Result |
| --- | --- | --- |
| `.pac` | What do the sources with an `ac` value do everywhere? | All voltages and currents, as with `.ac` |
| `.pxf` | How much of every source reaches one output? No source needs an `ac` value | A column `tf_v1` for each voltage and current source `V1`: volts at the output per volt or ampere of the source |

| Setting | Meaning |
| --- | --- |
| `dec\|oct\|lin points start stop` | The offset `f`, which is the scale of the tables |
| `fund`, `harmonics`, `points`, `iterations` | The steady state, as in `.hb`. The harmonics also say which frequencies the small signals can take |
| `harmonic` | The output is at `f + harmonic fund` |
| `input` | The sources are at `f + input fund`; at `f + harmonic fund` unless given |
| `f2`, `harmonics2`, `order`, `harmonic2`, `input2` | A second tone, as with [noise](#noise-with-two-tones) |

```spice
* A mixer with its pump at 100 MHz: from 100 MHz + f to f, and from 100 MHz - f to f
.pac dec 10 100k 100meg fund=100meg harmonics=16 input=1
.pac dec 10 100k 100meg fund=100meg harmonics=16 input=-1
* From the ripple of a supply at f to what stands beside the carrier, at 100 MHz + f
.pxf v(out) dec 10 10k 100meg fund=100meg harmonics=12 harmonic=1 input=0
.meas pxf ripple find mag(tf_vcc) at=10k
```

The tables are `pac` and `pxf`, with the products asked for; `pacharm` and `pxfharm`, with a curve for every product, of the output in `pacharm` and of the
input in `pxfharm`; and `pacinfo` and `pxfinfo` with `frequency`, `frequency2` and `error`.
In `pacharm` and `pxfharm` the column `sweep(frequency)` has the frequency of the product, below zero for negative ones.

- A frequency `f + harmonic fund` may lie below zero. An amplitude there is that of `e^(j 2 pi (f + harmonic fund) t)`. For the phase of the real signal, at
  the positive frequency, change the sign of the imaginary part. The magnitude is the same.
- `error` is the largest change of a result at the first and last offset if small signals can take half as many harmonics again. A warning tells when it is above 1 %.
  The error of the steady state itself is that of `.hb`, with its warnings.
- A change of the size of a carrier has a half on each side of it. If 1 V more of the supply makes the carrier 0.6 V larger, slow ripple gets to each side with 0.3.
- Only small signals: what a strong second signal does is for `.hb` with two tones.
- Oscillators are an error, as a small signal moves their phase without a limit; [`.pnoise`](#noise-around-a-steady-state) finds their phase noise. Whether the state is stable is not checked.

[`examples/periodic/conversion_gain.cir`](../../examples/periodic/conversion_gain.cir) has the gain of a mixer, and
[`examples/periodic/supply_ripple.cir`](../../examples/periodic/supply_ripple.cir) the ripple of a supply beside a carrier.

### Modulated signals

A radio signal is a carrier whose size and phase change slowly. A transient analysis needs a hundred steps or more for every period of the carrier, and
thousands of periods for a few symbols. `.env` finds the steady state by harmonic balance, lets its amplitudes change with time, and takes steps
along these changes:

```text
.env tones=f1 [f2] nharms=n1 [n2] env_step=time env_stop=time
+    [intmodmax=order] [points=...] [iterations=50] [harmonic=1] [harmonic2=0]
+    [from=0] [window=hann|rect] [out=node or out=(node,reference)] [load=50]
+    [channel=width] [spacing=distance] [signal=source] [ref=node rate=...]
```

```spice deck
QPSK through a limiter
V1 in 0 vmrf(amp=1 freq=1g mod=qpsk filter=rcos filcoef=0.25 rate=2meg bitstream=prbs7)
R1 in 0 50
B1 0 out i=20m*tanh(v(in))
R2 out 0 50
.env tones=1g nharms=5 env_step=62.5n env_stop=64u out=out
.meas envinfo neighbour find acpr_upper
.meas envinfo error find evm
.end
```

`tones`, `nharms`, `intmodmax`, `env_step` and `env_stop` have the names that the manual of HSPICE gives them. The others are those of Ohmic.

| Setting | Meaning |
| --- | --- |
| `tones` | The frequency of the carrier, and that of a second one, such as the oscillator of a mixer |
| `nharms`, `intmodmax` | The highest harmonic of each, and the highest order of their products, as `harmonics`, `harmonics2` and `order` of `.hb` |
| `env_step` | The time between two results. It is also the longest step; shorter ones are taken where the envelope bends |
| `env_stop` | The end |
| `points=`, `iterations` | As in `.hb` |
| `harmonic`, `harmonic2` | The results are about the product `harmonic f1 + harmonic2 f2`, which has to lie above zero. If the carrier of the signal has a minus in it, the spectrum is mirrored, which `evm` allows for |
| `from`, `window` | The spectrum and the single values leave out what is before `from`. The window is that of Hann, or none with `rect` |
| `out`, `load` | The voltage for the single values, and the resistance that makes a power of it |
| `channel`, `spacing` | The width of the channel around the carrier, and the distance to the middle of its neighbours. With one `vmrf` source both are the width of its spectrum: the symbol rate times 1 plus the roll-off |
| `signal` | The `vmrf` source that says how the output should be. Not needed if there is only one |
| `ref`, `rate` | In its place, a voltage of the circuit and the number of symbols in each second. The first symbol is at time zero |

Four things can be the signal:

- `vmrf(...)` makes [digital modulation](netlist.md#digital-modulation): BPSK or QPSK, with the filters that shape its pulses.
- `am` and `sffm` modulate by a sine. Their carrier has to be one of the `tones`.
- `sin`, `pulse` and `pwl` that follow no carrier are slow signals, such as a supply that rises or the input of a modulator.
- An expression puts any envelope on a carrier: `B1 out 0 v=v(i)*cos(2*pi*1g*time)-v(q)*sin(2*pi*1g*time)`, with tables (`pwl`) at `i` for the part in phase
  and at `q` for that in quadrature. See [`examples/periodic/iq_modulator.cir`](../../examples/periodic/iq_modulator.cir).

There are four tables. An amplitude is a complex number `a`, and the voltage is the real part of `a e^(j 2 pi f t)`.

| Table | Contents |
| --- | --- |
| `env` | Over time, the amplitude of each voltage and current at the chosen product. `.print env v(out)` gives both parts; `vm(out)` in `.meas` is the size, `vp(out)` the phase |
| `envharm` | The same for every product, one after the other, with the frequency in the column `sweep(frequency)` |
| `envfft` | The spectrum around the product, by frequency. A steady tone has its amplitude. Lines are `1/(env_stop - from)` apart and reach `1/(2 env_step)` to each side |
| `envinfo` | Single values, for `.meas envinfo name find evm` |

| Value of `envinfo` | Meaning |
| --- | --- |
| `frequency` | That of the product |
| `pout`, `pout_dbm` | Mean power into `load`, inside the channel if there is one |
| `papr` | The largest power of the envelope over the mean one, in dB |
| `acpr_lower`, `acpr_upper` | The power in the channel below and above, relative to that in the channel, in dB |
| `evm`, `evm_peak` | Error vector magnitude in percent: the root mean square, and the largest, of the distances from the ideal symbols, relative to these |
| `gain`, `phase`, `delay` | The factor and the delay with which the output fits the ideal signal best. They do not count as an error |
| `symbols` | How many symbols were compared |
| `truncation`, `aliasing` | As in [`hberror`](#harmonic-balance-are-there-enough-harmonics), at the time of the largest envelope. Warnings tell when they are above 1 % |
| `steps` | The time steps that were taken |

- Before the comparison, a signal with the filter `rcos` goes through the same filter once more, as in a receiver. The others are taken as they are.
  Symbols that would need times outside of the results are left out: 4 at the end for the delay, and with `rcos` 16 more at each end. Fewer than 4 symbols give no `evm`.
- The pulses of `vmrf` end after 32 symbols on each side. So the neighbouring channels of a perfect amplifier are not empty but lie at about -60 dB, and at -50 dB
  with a roll-off of 0.1. A short part of the signal has wide lines, which add to this: with only 64 symbols they lie at about -45 dB. Follow more symbols, or use `window=rect`
  from `from` to `env_stop` over whole periods of the bits.
- Everything but the envelopes themselves comes from the results, `env_step` apart. What changes faster than `1/(2 env_step)` shows at a wrong frequency and in `pout`, so
  take more than two steps for each period of the fastest signal, and four for each symbol. A warning tells when the results miss much of what an envelope does,
  as a sine does with two steps in each period or fewer.
- The time steps have the relative tolerance `reltol`, and the spectrum lies above an error of about that size. For neighbours below -60 dB, use a smaller one.
- The first state is the steady one with the signals as they are at time zero.
- A source that follows none of the `tones` and changes much within a period of the carrier is an error, as are circuits that oscillate by themselves, transmission lines, `trnoise`,
  `trrandom` and digital parts. Use `.tran` for them.
- Without `.tran` in the netlist, the default edges of `pulse` are `env_step` long.
- An envelope that is as fast as the carrier gains nothing. The time saved is about the ratio of the two.
- Noise is not part of it, and neither is whether the steady state is stable.

[`examples/periodic/qpsk_amplifier.cir`](../../examples/periodic/qpsk_amplifier.cir) has a bipolar power amplifier. 10 us of it, with two million bits in each second and 16
harmonics, take 0.5 s and not 10.6 s of a transient analysis with 200 steps in each period of the carrier. The two envelopes differ by at most 0.11 % of the largest value. The
transient analysis with 50 steps takes 3.5 s and is off by 0.5 %.

### Load-pull

A power amplifier does not give its largest power into the conjugate of its output impedance, and the best load for the
efficiency is yet another one. `.loadpull` measures like a tuner on the bench: it sets the reflection coefficient at a port to every point of
a grid on the Smith chart, and finds the steady state for each by harmonic balance.

```text
.loadpull load [source] polar|rect points start stop points start stop fund=frequency
+         [pull=load|source] [harmonics=10] [points=...] [iterations=50]
+         [gamma2=(magnitude,degrees)] ... [gammah=(magnitude,degrees)] [other=(magnitude,degrees)]
+         [supply=(source,...)] [search=1e-3]
+         [f2=...] [level2=0] [harmonics2=...] [order=...] [gamma0=(magnitude,degrees)] [tuner=file]
.loadpull load [source] files=(file,...) fund=frequency [the same settings]
```

```spice deck
Load line of an ideal transistor
V1 in 0 portnum 1 z0 50 pwr 20m freq 1g
Rin in 0 50
Bd d 0 i=0.1*(1+v(in))+10*(max(v(d)-10,0)+min(v(d),0))
Lc vdd d 1m
Cout d out 1m
Vdd vdd 0 5
V2 out 0 portnum 2 z0 50
.loadpull V2 V1 polar 7 0 0.6 12 0 330 fund=1g harmonics=40 gammah=(1,180)
.meas loadpullinfo best find efficiency_max
.end
```

With 5 V and 0.1 A of bias the best load is 50 ohms, and the efficiency 50 %. With less resistance the current limits the power, with more the voltage.

| Setting | Meaning |
| --- | --- |
| `load`, `source` | Voltage sources with `portnum`, whose `z0` is the reference of the reflection coefficient. The load has no signal of its own. The source has one at `fund`, by `pwr` and `freq` or `sin`; without it there is no gain |
| `polar` | The first three numbers are the magnitude, the second three the phase in degrees |
| `rect` | They are the real and the imaginary part. Points outside the unit circle are left out |
| `fund`, `harmonics`, `points=`, `iterations` | The frequency and the settings of `.hb` |
| `pull` | Which port gets the points of the grid: `load` unless given |
| `gamma2`, `gamma3`, ... | The reflection coefficient of that port at this harmonic, for all points |
| `gammah` | That of all harmonics without a value of their own. 0 unless given, which is `z0`; `(1,180)` is a short circuit |
| `other` | The reflection coefficient of the other port at the fundamental, 0 unless given. Its harmonics always see `z0` |
| `supply` | The sources whose power counts for the efficiency: all voltage sources that are no ports unless given |
| `f2`, `harmonics2`, `order` | A second tone, for [intermodulation](#two-tones), with the settings of `.hb` |
| `level2` | The amplitude of the second tone of the source port relative to the first, in dB |
| `gamma0` | The reflection coefficient of the pulled port at the differences of two tones, such as `f2 - f1` |
| `tuner` | A [Touchstone file](#tuners-from-files) for the pulled port, which counts before `gamma0`, `gamma2` and `gammah` |
| `search` | The last step of the search for the best points; 0 for the best points of the grid only |

The table `loadpull` has one row for each point, with the scale `point`, the number in the grid. The second coordinate varies fastest.

| Column | Meaning |
| --- | --- |
| `mag`, `deg`, `re`, `im` | The reflection coefficient. `re` and `im` are the place on the Smith chart, for contours, which the [browser](browser.md#contours-of-a-load-pull) draws |
| `r`, `x` | The impedance in ohms. That of an open end, `(1,0)`, is infinite |
| `pout`, `pout_dbm` | Mean power into the load at the fundamental, in watts and dBm |
| `pin` | Mean power that the source gives to the circuit at the fundamental |
| `gain` | Transducer gain in dB: `pout` over the power that the source could give, `pavs` |
| `power_gain` | `pout` over `pin` in dB |
| `pdc` | Power from the supplies |
| `efficiency` | Drain or collector efficiency in percent, `pout` over `pdc` |
| `pae` | Power-added efficiency in percent, `pout - pin` over `pdc` |
| `idc_vdd`, ... | The direct current out of each supply |
| `error` | The estimated error of the amplitudes, as in [`hberror`](#harmonic-balance-are-there-enough-harmonics) |

The table `loadpullinfo` has single values, for `.meas loadpullinfo best find pae_max`: `points`, `failed`, `frequency`, `z0`, `pavs`, and
for each of `pout`, `power_gain`, `efficiency` and `pae` the best value with the ending `_max` and its place with `_mag`, `_deg`, `_re`, `_im`, `_r`
and `_x`. `_edge` is 1 if the best place is at the end of the grid, so that there may be a better one beyond.

- The best places are steady states of their own, not interpolated ones. From the best point of the grid a search goes in eight directions, with
  steps that halve down to `search`. It finds one maximum, that around the best point of the grid. It does not leave the grid but follows its
  ends, so with a single magnitude it goes along that circle, and with a single phase along that line.
- At zero frequency a port keeps `z0`, also where a file says otherwise. Put a bias tee, a coil and a capacitor, between a transistor and the port, as on the bench.
- With `pull=source` the tuner has no losses: the power that the source could give stays the same at every point. This holds at each harmonic
  that the source has.
- Every point starts from its nearest neighbour closer to a match, and from places in between if that is too far. Points without a
  solution are left out and named in a warning; their numbers are missing in `point`, and `failed` counts them.
- Points are solved on several cores, with the same digits for any number of them.
- Only the source port counts for `pavs`, `pin` and the gains. Another source with the same frequency or that of `f2`, or a multiple of them, in series with the port or
  elsewhere, gives power too, so that they are wrong. A warning names it; leave it out.
- `pwr` of a port is a peak power, as in ngspice. `pavs` is the mean, half of that.
- A negative `pin` means that the circuit sends power back. It may then oscillate with another source, `power_gain` has no value, and
  its largest value next to such points means nothing. As with `.hb`, the stability of a solution is not checked.
- What current sources, controlled sources and ports give at zero frequency does not count as `pdc`. A warning names the current sources and ports with a direct part. Controlled
  sources get none, since they are often the model of a transistor. Feed a transistor from a voltage source, not by `dc` of a port.

#### Two tones

Two tones close together make products beside them, at `2 f1 - f2` and `2 f2 - f1` (third order), `3 f1 - 2 f2` and `3 f2 - 2 f1` (fifth order), which no
filter removes. With `f2` the source port sends both tones. Only the first one is in the netlist; the second has the same power, or `level2`
dB more. Without a source port, sources of the circuit have to follow both tones.

[`examples/periodic/load_pull_two_tones.cir`](../../examples/periodic/load_pull_two_tones.cir) finds the load with the least products of an amplifier. The table
gets these columns, in which "low" is the lower tone or the product below it, whichever of `fund` and `f2` is higher:

| Column | Meaning |
| --- | --- |
| `pout`, `pin`, `gain`, `efficiency` and so on | As above, with the power of both tones together |
| `plow_dbm`, `phigh_dbm` | Power of each tone into the load |
| `im3low_dbm`, `im3high_dbm` | Power of the products of the third order |
| `im3` | The stronger of these over the mean of both tones, in dB: the lower the better |
| `im5low_dbm`, `im5high_dbm`, `im5` | The same for the fifth order, if `harmonics` is at least 3 and `order` at least 5 |
| `oip3_dbm` | Third-order intercept at the output: the power of each tone at which the products would be as large, if they grew by 3 dB per dB. This holds only for weak signals. One power does not tell whether it does, so compare two values of `pwr` |

`loadpullinfo` has the best places for `im3_min` and `im5_min`, and `frequency2`.

- The reflection coefficients belong to zones. All products `a f1 + b f2` with `a + b = 1` lie around the tones and get that of the grid, those with
  `a + b = 2` get `gamma2`, and those with `a + b = 0` get `gamma0`. So the tones should be close to each other, unless a file gives values by frequency.
- The load at the difference of the tones and at their second harmonics decides much of the third order, and why the products below and above the
  tones differ. In a real circuit it is that of the bias network.
- The products can almost vanish at some load, because two parts of them cancel. Such a place moves with the power; look at `im3` for more than one `pwr`.
- Each point takes many times as long as with one tone. Begin with `harmonics` of 5 and a coarse grid, and `search=0`.

#### Tuners from files

With `tuner=file`, a Touchstone file says what the pulled port reflects at the harmonics and at the difference of the tones. The grid stays for the products around
`fund`. With `files=(first.s1p,second.s1p)`, each file is a position of a tuner that was measured, and a point of its own: it counts at all
products, also at the tones. There is no grid then and no search between the points; `point` is the number of the file.

- The files have version 1 of the format and S-parameters, with any number of ports. Port 1 is that towards the circuit, and matched loads end the
  others, so that its reflection is the first parameter. It is converted from the impedance of the file to the `z0` of the port.
- `pout` is the power that goes into the tuner. What the tuner itself takes of it is not told apart.
- Between two frequencies of a file the value lies on a straight line in the plane of the chart. Outside of the file the other settings count: `gammah` and so
  on, and beside the tones the value at `fund`. A warning tells when the file ends before the last harmonic or has nothing at the difference of the tones.
- A magnitude above 1 is an error, as the tuner is passive. Rounding up to 1.001 is accepted.
- Put names with a folder or a space in double quotes. Files lie beside the netlist, as those of other statements.

## Choosing what to keep

`.save v(out) i(V1)` keeps only these columns, in every analysis. On the command line the others take no memory either, unless
the results go to a VCD or Touchstone file. In the results of `.op`, `.dc`, `.tran`, `.ac` and `.disto`, expressions
such as `v(a)-v(b)` or `{v(out)*gain}`, [quantities of devices](netlist.md#quantities-of-devices) such as `@m1[gm]` or `@r1[p]`, and both together, as in
`@m1[gm]*2`, are possible too. `.print tran v(out)` and `.plot` do the same for the analysis they name. When nothing in the lists fits an analysis, all of its columns are kept.

For `.ac` and `.disto` an expression has complex values, as in `.print ac v(out)/v(in) db(v(out)/v(in)) @m1[gm]*v(g)`:

- `mag`, `db`, `ph` (radians), `re` and `im` take a part of what stands in them, and `vdb(a)-vdb(b)` works too. `abs` is the
  magnitude. Roots, powers, logarithms and the like give the principal value.
- The quantities of devices are those at the operating point, whatever the frequency. For those that follow a signal, such as `@r1[i]`, `@c1[v]` or `@v1[p]`, the warning `W0710` says so once:
  without a DC source they are 0. The small signal is `i(r1)` in `.ac` and `.disto`.
- Functions of real numbers, such as `max`, `floor`, `table` or a comparison, take only real values, as in `max(vm(a),vm(b))`.
  With a complex value they are a warning after `.print ac`, and so is `time`. After `.save` the column is only missing there.

`.noise` has the quantities of devices and expressions of nothing else. The other results have no expressions.

A name is `v(node)`, `v(a,b)` for a difference, `i(source)`, or a part of a complex value: `vm` magnitude,
`vdb` decibels, `vp` phase in radians, `vr` real and `vi` imaginary part, and the same with `i`. The
noise results go by their own names, as in `.print noise onoise_spectrum`. After `.print tf`, `sens`, `pz` or
`sp`, a name is a column of that analysis, such as `s_2_1`, or a part of it, such as `db(s_2_1)`.

## Sweeping a value

`.step` repeats all analyses for several values of a parameter, an element or the temperature:

```spice deck
Divider with a stepped load
.param load=1k
V1 in  0   10
R1 in  out 1k
R2 out 0   {load}
.op
.step param load 1k 5k 1k
.end
```

| Form | Values |
| --- | --- |
| `.step param r 1k 5k 1k` | From, to and increment |
| `.step dec param r 1 1k 10` | From, to and points per decade; `oct` for octaves |
| `.step param r list 1k 2k 5k` | A list |

In place of `param r`, name what to change:

| Target | What changes |
| --- | --- |
| `V1`, `I1` | The DC value of a source. A waveform such as `sin(...)` does not follow, which gives a warning |
| `R1`, `C1`, `L1` | The value of a resistor, capacitor or inductor. One in a subcircuit is `x1.r1` |
| `temp` | The temperature in degrees Celsius. In results and options its name is `temper` |

For a model parameter or a coupled inductor, write the value as `{x}` and step the parameter `x`.

With several `.step` statements, every combination runs and the first varies fastest. Points run in
parallel. Corners and random variations are options of [`ohmic sweep`](command-line.md#sweeps).

### Tables and sweeps of HSPICE

In the [dialect of HSPICE](dialects.md) an analysis can have a sweep of its own, and `.data` gives several parameters
at once:

```spice deck
Corners of a divider
.options dialect=hspice
.param vin=10 load=1k
V1 in  0   vin
R1 in  out 1k
R2 out 0   load
C1 out 0   1n
.op
.tran 10n 5u sweep data=corners
.data corners
  vin  load
  9    800
  11   1.5k
.enddata
.end
```

The points are those of `.op`, which runs once, and then one for each row with `.tran` alone. Analyses with the same
sweep share its points.

| Form | Points |
| --- | --- |
| `sweep data=name` | The rows of a table |
| `sweep r 1k 5k 1k` | From, to and increment, also as `start=1k stop=5k step=1k` |
| `sweep r lin 5 1k 5k`, or `dec` and `oct` | The number of points, in total or for each factor, from and to |
| `sweep r poi 3 1k 2k 5k` | The number of values, and the values |
| `.dc data=name` | An operating point for each row, as `op` in the results. A `sweep` may follow |

`r` is a parameter, an element as in `.step`, or `temp`. A table has the names of its parameters, which a `.param` must
define, or `temp`, and then the values row by row; lines may end anywhere and need no `+`. `.step` and `.temp` with
several values apply to every analysis, those with a sweep included. Tables from other files with `MER` and `LAM`,
`sweep monte=`, `sweep optimize=`, and `data=` in place of the times of `.tran` or the frequencies of `.ac` are errors.

### Changes to the netlist with `.alter`

A netlist of HSPICE can end with `.alter` blocks. The analyses run on the netlist above the first one, and then again
after each block, with its changes:

```spice deck
Divider with another load
.options dialect=hspice
.param load=1k
V1 in  0   10
R1 in  out 1k
R2 out 0   load
.op
.alter light load
.param load=10k
.alter with a filter
C1 out 0   1n
.ac dec 10 1k 1meg
.end
```

- An element, `.model`, `.subckt`, `.data` or `.meas` replaces the one of the same name, and `.param`, `.option`, `.ic`
  and `.nodeset` the single values. An analysis, `.temp`, `.step` or `.four` replaces all others of its kind. The rest is added.
- A block starts from the netlist as the block before left it.
- `.del lib 'file' section` takes back a `.lib` of the netlist, so that another one can follow.
- `.print`, `.plot` and `.save` are errors in a block, because the outputs are the same for every run.
- An error in any block is found before the first run.

Every run is a point, or several with a sweep. `alter` is 0 for the netlist itself and then the number of the block; the
title of the block stands before it, or in the column `corner` of the text report and `corner` with `--json`. Scripts
work with the netlist above the first block.

## Harmonics

`.four 1k v(out) i(V1)` takes the last period of 1 kHz from the waveforms of `.tran`. It gives the mean value,
the first nine harmonics with their phase in degrees, and the total harmonic distortion in percent. In the dialects of
PSpice and LTspice the number of harmonics can follow the frequency, up to 1000. The waveform is read at 200 evenly
spaced times, or 8 for each harmonic if that is more, so let `max_step` be a two-hundredth of the period or less. With fewer than four
time points for each harmonic a warning says so: ten points in a period of a sine look like a distortion of 1.2 %. The same warning comes
if the waveform bends between two points that are as far apart, however many points the edges of another signal add elsewhere.

```spice deck
Harmonics of a soft limiter
V1 in  0   sin(0 1 1k)
B1 out 0   v={tanh(v(in))}
R1 out 0   1k
.tran 5u 3m 0 5u
.four 1k v(out)
.end
```

The run must last a whole period or longer. Each variable has its own table in the text report and an entry in
`fourier` with `--json`; in a sweep the text report lists the distortion as `thd(v(out))`.

## Measurements

To compare measurements with limits, also over corners and random circuits, write a [specification](specifications.md).

`.meas` takes numbers from the results. The analysis and a name come first:

| Statement | Result |
| --- | --- |
| `.meas tran d trig v(in) val=0.5 rise=1 targ v(out) val=0.5 fall=1` | Time between two events |
| `.meas tran t when v(out)=0.5 [rise=2]` | When something happens |
| `.meas tran x find v(out) at=1m` | A value at a point, or `when v(in)=0.5` |
| `.meas tran s deriv v(out) at=1m` | A slope |
| `.meas pz p find mag(pole(1))` | A value, where there is only one: `op`, `tf`, `sens` at DC and `pz` |
| `.meas ac g max vdb(out) [from= to=]` | `max min pp avg rms integ max_at min_at` over a range |
| `.meas tran p param='x*2'` | An expression of earlier measurements and parameters |
| `.meas noise n param='onoise_total'` | A noise total |
| `.meas losses h find loss(m1)`, `.meas ratings u find use(m1)` | The [heat of a device](losses.md#losses), and how much of its [ratings](losses.md#ratings) it uses |

`rise`, `fall` and `cross` take a number or `last`. `td=`, `from=` and `to=` limit where to look, in all forms except `at=` and `param=`. In place of
the level can stand another signal: `when v(a)=v(b)`. `trig at=0` starts at a given time. Averages weigh each interval by its length. The
peaks of a spectrum are lines of it, not places between two, and those of `.sp` are frequencies of the sweep. A complex signal counts with its real part, and a warning says so. An event that never
happens gives a warning and no value.

```spice deck
Rise time of an RC circuit
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  out 1k
C1 out 0   1n
.tran 10n 10u 0 10n
.meas tran rise trig v(out) val=0.1 rise=1 targ v(out) val=0.9 rise=1
.end
```
