# Analyses and results

The elements say what the circuit is. The lines with a dot say what you want to know. After this lesson you can choose
an analysis, tell it where to start, and keep only what you need.

## Which analysis

| Statement | Answers | Its numbers |
| --- | --- | --- |
| `.op` | Which voltages and currents are there at rest? | |
| `.dc V1 0 5 0.1` | How do they change with a source? | source, from, to, step |
| `.tran 1u 5m` | What happens over time? | step, end; then start, longest step |
| `.ac dec 10 1 1meg` | How do small signals pass? | kind, points, from, to |
| `.noise v(out) V1 dec 10 1 1meg` | How much does it hiss? | output, input, then as `.ac` |

`dec 10` means ten points for each factor of ten in frequency. `oct` counts for each doubling, and `lin` in total, at
equal distances. There are [more analyses](../../guide/analyses.md), and one netlist may ask for several:

```spice deck
One filter, five questions
V1 in  0   dc 1 ac 1 pulse(0 1 0 1n 1n 1 2)
R1 in  out 1k
C1 out 0   1u
.op
.dc V1 0 2 0.5
.ac dec 10 1 10k
.tran 10u 5m
.noise v(out) V1 dec 10 1 100k
.meas dc    follows find v(out) at=1.5
.meas ac    corner  when vdb(out)=-3.0103
.meas tran  tau     find v(out) at=1m
.meas noise total   param=onoise_total
.print ac vdb(out)
.end
```

<!-- slide: C1 out 0 [100n to 5u] -->

`.ac` finds the corner at 159 Hz<!-- = corner -->, `.tran` has 63.2 %<!-- = tau --> after one time constant, and the
noise sums up to 64.1 nV<!-- = total -->. By hand it is √(kT/C) = 64.4 nV over all frequencies, and the statement
stops at 100 kHz and begins at 1 Hz.

## Numbers of `.tran`

`.tran 10u 5m 1m 1u` has a step of 10 us, ends at 5 ms, shows nothing before 1 ms, and never makes a step longer than
1 us.

The simulator chooses its own steps, short where something happens. The first number only limits them: none is longer,
and none is longer than a fiftieth of the time shown. The **fourth** number takes the place of this limit. Give it if
a curve has corners where it should be smooth. If a circuit has to settle first, use the third: the simulation still
begins at 0, and only the results before that time are left out.

## Where it starts

Before `.tran`, SPICE finds the operating point, so a circuit begins at rest. Three things change that. Here is a
circuit that has more than one state at rest, a memory of two transistors:

```spice deck
A memory cell that is told where to start
.model n nmos(vto=1 kp=200u)
VDD vdd 0 5
R1  vdd a 10k
R2  vdd b 10k
M1  a b 0 0 n w=10u l=1u
M2  b a 0 0 n w=10u l=1u
C1  a 0 1p
C2  b 0 1p
.ic v(a)=2.6 v(b)=2.4
.tran 0.1n 100n
.meas tran begins find v(a) at=0
.meas tran ends   find v(a) at=100n
.print tran v(a) v(b)
.end
```

| Statement | Does |
| --- | --- |
| `.ic v(a)=2.6` | Holds the voltage while the starting point is sought, then lets go |
| `.nodeset v(a)=5` | Only a first guess. The simulator starts its search there and ends where the circuit is at rest |
| `uic` behind `.tran` | No operating point at all. Capacitors and coils start with their `ic=`, nodes with their `.ic`, and everything else at 0 |

With `.ic`, `a` begins at 2.6 V<!-- = begins --> and a little higher than `b`. The cell decides within nanoseconds,
and `a` ends at 5.0 V<!-- = ends -->. This is what happens in a memory when it is read.

The operating point alone finds a third state, in which both nodes are equal:

```spice deck
The same cell at rest
.model n nmos(vto=1 kp=200u)
VDD vdd 0 5
R1  vdd a 10k
R2  vdd b 10k
M1  a b 0 0 n w=10u l=1u
M2  b a 0 0 n w=10u l=1u
.op
.end
```

`v(a)` and `v(b)` are both 1.58 V<!-- = op v(a) -->. It is a correct solution, and a real cell would leave it at the
slightest noise, like a pencil on its tip. With `.nodeset v(a)=5 v(b)=0` the simulator finds a real one: `v(a)` is
5.0 V<!-- = op v(a) adding .nodeset v(a)=5 v(b)=0 -->. Use `.nodeset` for circuits with several states, and `.ic` to
start from a voltage of your choice.

## Settings

`.options` changes how the simulator works, for example:

| Option | Default | Is |
| --- | --- | --- |
| `reltol` | 0.001 | Allowed relative error. 1e-5 for spectra and slow drifts |
| `abstol`, `vntol` | 1p, 1u | Errors that do not matter, in amperes and volts |
| `method=gear` | `trap` | The rule for time steps. Try it when a curve zigzags from step to step |
| `temp` | 27 | Temperature in degrees Celsius. `.temp 85` does the same |

Leave them alone until you have a reason. Loose tolerances to make an error message go away usually hide a mistake in
the circuit.

## What to keep

- `.save v(out) i(v1)` keeps only these results, for all analyses. Large circuits need it.
- `.print tran v(out)` does so for one analysis, and may calculate: `.print tran {v(a)*i(v1)}`.
- `.meas tran name ...` reduces a curve to a number. Lesson 11 of Learn SPICE has the
  [forms](../sweeps.md#measuring-a-waveform).
- `.step param r 1k 5k 1k` runs everything once for each value. It also takes `list 1k 2k 5k` and `dec 1k 100k 5`, and
  `temp` in place of `param r`.

For small signals there are names for the parts of a complex value: `vm(out)` for the amplitude, `vdb(out)` in
decibels, `vp(out)` for the phase in radians.

## Try it

- Exchange the two voltages in `.ic`. The cell falls to the other side.
  <!-- try: circuit 2: with .ic v(a)=2.4 v(b)=2.6 -->
- Write `.ic v(a)=2.5 v(b)=2.5`. Does it ever decide?
  <!-- try: circuit 2: with .ic v(a)=2.5 v(b)=2.5 -->
- Add `.step param` for the capacitor of the filter. You need a `.param` for its value first.
  <!-- try: circuit 1: with C1 out 0 {c} and adding .param c=1u ; .step param c list 0.5u 1u 2u -->

## Question

A netlist has `.ac dec 10 1 1meg`, but an amplifier with a gain of 1000 on a 5 V supply shows an output of 1000 V. Is
that a mistake?

<details>
<summary>Answer</summary>

No. `.ac` calculates with straight lines instead of the real curves of the transistors, for signals so small that this
is exact. With `ac 1` at the input, the output *is* the gain. Limits by the supply appear only in `.tran` and `.dc`.

</details>
