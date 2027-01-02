# Finding values of parts

`ohmic optimize` looks for values of resistors, capacitors, transistor widths or any other parameters that keep the limits of a
[specification](specifications.md). On request it also makes one measurement as small or as large as possible. It simulates the circuit with many sets of values,
and learns from each where to look next.

## From a netlist to parts

This low-pass filter needs a corner at 1 kHz. Its first values are far off. Every value to find is a `.param`:

```spice file=filter.cir
Low-pass filter whose parts are to be found
* With spread=1 the resistors vary by 1 % and the capacitors by 5 %, as three standard deviations.
.param r1=1k r2=1k c1=22n c2=10n spread=0
Vin in  0 dc 0 ac 1
R1  in  a {r1*agauss(1, 0.01*spread, 3)}
R2  a   b {r2*agauss(1, 0.01*spread, 3)}
C1  a out {c1*agauss(1, 0.05*spread, 3)}
C2  b   0 {c2*agauss(1, 0.05*spread, 3)}
* An ideal amplifier with a gain of one.
E1  out 0 b 0 1
.ac dec 100 10 100k
.meas ac cutoff when vdb(out)=-3.0103 fall=1
.meas ac peak max vdb(out)
.meas ac stop find vdb(out) at=10k
.end
```

The specification names the values that may change, with the smallest and largest of each, and then the limits:

```text file=filter.spec
.title Low-pass filter for 1 kHz
.netlist filter.cir

.variable r1 min=1k max=100k series=E24
.variable r2 min=1k max=100k series=E24
.variable c1 min=1n max=100n series=E6
.variable c2 min=1n max=100n series=E6

.limit cutoff target=1k tol=2% unit=Hz
.limit peak max=0.1 unit=dB
.limit stop max=-39 unit=dB
```

A shop sells resistors in the steps of E24 and capacitors in those of E6, so the search takes only such values.

```sh
ohmic optimize filter.spec -o filter.inc
```

```text
Low-pass filter for 1 kHz
  variable  value  min   max  scale
  r1          30k   1k  100k  E24
  r2         3.6k   1k  100k  E24
  c1          33n   1n  100n  E6
  c2         6.8n   1n  100n  E6

  result  limit   required                 worst       margin  where
  pass    cutoff  1 kHz +- 20 Hz      983.711 Hz   3.71127 Hz  condition 1
  pass    peak    <= 0.1 dB       -6.40376e-5 dB  0.100064 dB  condition 1
  pass    stop    <= -39 dB          -39.6236 dB  0.623586 dB  condition 1

pass: every limit holds, after 38 simulations of 38 sets of values
The search ended as soon as every limit held.
To use the values: ohmic run filter.cir --param r1=30k --param r2=3.6k --param c1=33n --param c2=6.8n
```

The results are always those of the printed values. Nothing is rounded afterwards.

By the formula of this filter, 186 of all 405,769 combinations keep these limits, so values at random need about 2200 simulations on average. Over 40 seeds `ohmic optimize` needed
between 32 and 365, and 60 on average.

### Using the values

The last line runs the netlist with the values. `-o filter.inc` has also written them as statements, which the netlist can read with `.include filter.inc` before its `.end`:

```spice
* Values from `ohmic optimize`, every limit holds: Low-pass filter for 1 kHz
.param r1=30k
.param r2=3.6k
.param c1=33n
.param c2=6.8n
```

They replace the earlier `.param` of the same names, and a warning says so. The value of an element, which has no `.param`, becomes a `.step` with one value, so the results of `ohmic run` then appear as a sweep of one point.
The same specification works with such a netlist: `ohmic verify` checks these values, and `ohmic optimize` goes on from them. It refuses a `.step` with several values for a `.variable`. A temperature is written as `.temp`.

### Check the tolerances

The search took each part to be exact. Real parts vary, so check the result with [`ohmic verify`](specifications.md#yield). Here `spread=1` switches the tolerances on:

```text file=yield.spec
.title The filter with parts that vary
.netlist filter.cir
.corner board spread=1

.limit cutoff target=1k tol=5% unit=Hz
.limit peak max=0.5 unit=dB
.samples 2000 seed=1
```

```sh
ohmic verify yield.spec --param r1=30k --param r2=3.6k --param c1=33n --param c2=6.8n
```

```text
The filter with parts that vary
  result  limit   required                worst       margin  where
  MISSED  cutoff  1 kHz +- 50 Hz     920.929 Hz  -29.0714 Hz  sample 1849, condition 1 (board: spread=1)
  pass    peak    <= 0.5 dB       8.80889e-5 dB  0.499912 dB  sample 618, condition 1 (board: spread=1)

Spread of the samples
  limit   required          yield  95 % interval                   mean        std dev      Cpk  where Cpk is lowest
  cutoff  1 kHz +- 50 Hz  97.15 %  96.323 % to 97.834 %      983.832 Hz     17.8216 Hz     0.63  condition 1 (board: spread=1)
  peak    <= 0.5 dB         100 %  99.816 % to 100 %     -6.44042e-5 dB  2.14592e-5 dB  7767.67  condition 1 (board: spread=1)
  Cpk says how far the nearest limit is, in units of 3 std dev. It tells the yield only for a normal distribution.

Yield: 97.15 % (1943 of 2000 samples keep every limit under every condition), 96.323 % to 97.834 % with 95 % confidence

MISSED: 1 of 2 limits at 2000 simulated points
To look at the worst point: ohmic verify yield.spec --param r1=30k --param r2=3.6k --param c1=33n --param c2=6.8n --condition 1 --sample 1849 --waveforms worst.raw
```

`MISSED` is right: some filters of 2000 are outside. Whether that share is good enough is your decision, and [`yield=`](specifications.md#yield) in `.samples` writes it down. If it is too low, tighten the limits for the search, or
take parts with smaller tolerances.

### When a limit cannot hold

A filter of second order falls by 40 dB in a decade, so it cannot reach -45 dB at 10 kHz:

```text file=steep.spec
.title Low-pass filter that is too steep
.netlist filter.cir

.variable r1 min=1k max=100k series=E24
.variable r2 min=1k max=100k series=E24
.variable c1 min=1n max=100n series=E6
.variable c2 min=1n max=100n series=E6

.limit cutoff target=1k tol=2% unit=Hz
.limit peak max=0.1 unit=dB
.limit stop max=-45 unit=dB
```

```sh
ohmic optimize steep.spec
```

```text
Low-pass filter that is too steep
  variable  value  min   max  scale
  r1         8.2k   1k  100k  E24
  r2         2.2k   1k  100k  E24
  c1          68n   1n  100n  E6
  c2          22n   1n  100n  E6

  result  limit   required               worst        margin  where
  pass    cutoff  1 kHz +- 20 Hz    983.456 Hz    3.45574 Hz  condition 1
  pass    peak    <= 0.1 dB       0.0039426 dB  0.0960574 dB  condition 1
  MISSED  stop    <= -45 dB        -40.5485 dB   -4.45152 dB  condition 1

MISSED: 1 of 3 limits, after 773 simulations of 773 sets of values
The search came no closer than this. That is no proof that it is impossible.
To use the values: ohmic run filter.cir --param r1=8.2k --param r2=2.2k --param c1=68n --param c2=22n
```

The exit code is 3. The values are those that come closest, and the table names the limit that fails. The search cannot prove that there is no solution. Only when it has tried every
combination of series values does it say so.

## Statements

They stand in the specification, beside [those of `ohmic verify`](specifications.md#statements). `ohmic verify` only checks their names, and uses the values of the netlist.

| Statement | Meaning |
| --- | --- |
| `.variable NAME min=VALUE max=VALUE` | A value to find: a parameter at the top level of the netlist, or a resistor, capacitor, inductor or independent source there, whose value is a number. Of a source with a waveform only the DC value changes, and a warning says so. `temper` is the temperature |
| `... scale=log` | Look evenly in each decade. Use it when `max` is more than about ten times `min`. Without it the scale is `linear` |
| `... series=E24` | Take only values of this series of IEC 60063: E3, E6, E12, E24, E48, E96 or E192 |
| `.minimize MEASUREMENT [unit=UNIT] [when ...]` | Make this measurement as small as possible while every limit holds |
| `.maximize MEASUREMENT [unit=UNIT] [when ...]` | As large as possible |

There may be one `.minimize` or `.maximize`. Without it, the search ends as soon as every limit holds. For a distance from a target, minimize a measurement such as
`.meas ac error param='abs(cutoff-1k)'`.

**Conditions.** Every set of values is simulated under every [corner and condition](specifications.md#conditions), and the worst one counts, for limits as for the measurement to minimize. So
three temperatures take three simulations for each set. `when` limits the objective to some conditions, as it does for `.limit`. A `.step` in the netlist gives conditions too, except for
a value that `.variable` changes.

**Failures.** A simulation that does not converge, or a measurement without a value, counts as worse than any missed limit. The search goes on elsewhere.

**Random values.** `.samples` is left out, and a message says so. Random functions in the netlist keep one draw for the whole search. Multiply their deviation by a parameter, as above, to switch them off.

## Options of the command

| Option | Meaning |
| --- | --- |
| `-o`, `--output FILE` | Write the values to an `.inc` file with statements, or everything to a `.json` file. Repeat it for both |
| `--simulations N` | Stop after so many simulations. Default: 200 sets of values and 200 more for each variable, each under every condition |
| `--seed N` | Look in other places. The default is 1 |
| `-j`, `--jobs N` | Threads. 0, the default, uses every core. The same seed gives the same answer for any number |
| `--json` | Print the JSON in place of the text. It is that of `ohmic verify` with `variables`, `objective`, `ending`, `tried` and `simulations` |
| `-d`, `--dialect NAME` | The [dialect](dialects.md) of the netlist. It goes before that in the specification |
| `-q`, `--quiet`, `--strict` | As for [`ohmic run`](command-line.md#options-of-run-and-sweep) |

| Exit code | Meaning |
| --- | --- |
| 0 | Every limit holds |
| 1 | Results could not be written, or `--strict` met a warning while running |
| 2 | The specification, its netlist or the options have an error, or an output file cannot be opened. Nothing was simulated |
| 3 | A limit is missed, or the measurement to minimize or maximize has no value |
| 130 | Interrupted with Ctrl+C. The best values so far are printed and written, unless no set was finished |

Programs in Rust call [`ohmic_session::optimize`](../library/sweeps.md#finding-values), and those in Python [`ohmic.optimize`](../library/python.md#finding-values).

## How far to trust the result

- **It may be a local optimum.** Another set of values may be better, and no method of this kind can rule that out. Run a few seeds and compare. In the example `amplifier.spec`, 20 seeds found currents from
  559 µA to 580 µA.
- **The optimum often lies right at a limit.** With `.minimize`, some limits usually hold by a hair. Ask for more than you need, or check the yield. [`ohmic rank`](what-if.md) tells which tolerance uses up the margin.
- **Only what you measure counts.** The search uses every gap in the specification. A circuit that oscillates, overheats or uses a part beyond its ratings is fine for it if no limit forbids that.
- **Only the listed conditions count.** Nothing looks for a worse one between them.
- **Up to about 20 variables.** The number of simulations grows with their number. Give narrow limits, and leave out values that hardly matter: [`ohmic rank`](what-if.md) finds them.
- **Few combinations are all tried.** If every variable has a series and there are no more combinations than the limit of sets, the answer is the best there is.

## How it searches

None of the methods needs derivatives, which a simulator does not give for a measurement.

1. A Latin hypercube (McKay, Beckman and Conover, 1979) spreads the first sets over the whole range. The parameters as they are in the netlist are one of them. An element without a parameter starts in the middle of its range.
2. A local search fits radial basis functions to the results near the best set, looks for the best values of this model within a region, and simulates them. The region grows with success and shrinks without it.
   Each limit has a model of its own, as in CONORBIT (Regis and Wild, 2017).
3. Differential evolution (Storn and Price, 1997), in the form `current-to-pbest` of JADE (Zhang and Sanderson, 2009), looks over the whole range again. Sets are compared by the rules of Deb (2000): one that keeps the limits beats
   one that does not, and of two that do not, the closer one wins.
4. The local search again, from the best set. Values of a series also try their neighbours, while the others adapt. With up to six series, two of them also move together.

If a limit still fails, this happens up to three times.

## Examples

| File | Shows |
| --- | --- |
| [sallen_key.spec](../../examples/optimization/sallen_key.spec) | The filter of this page, with [its yield](../../examples/optimization/sallen_key_yield.spec) |
| [amplifier.spec](../../examples/optimization/amplifier.spec) | An amplifier with limits for gain, level and bandwidth at two temperatures, and the smallest current |

## What is missing

- The yield is no goal of the search. Check it afterwards.
- There is only one measurement to minimize or maximize. For a compromise of two, write their weighted sum as a measurement.
- Values that are words, such as the name of a model, cannot be varied.
- An interrupted search cannot be continued. Start it again with the values that it found as the parameters of the netlist.
- The simulator in the browser, the terminal interface and the HTTP server do not read specifications.
