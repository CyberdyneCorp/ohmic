# Limits, corners and yield

A **specification** is a small file that says what a circuit must do: the output is between 3.2 V and 3.5 V, at every supply and temperature. `ohmic verify`
simulates the circuit under all these conditions and answers with pass or fail, the worst condition, and an exit code for scripts and CI. With random
values for the parts it also tells the **yield**, the share of circuits that are good.

## The first specification

The netlist is an ordinary one, with `.meas` for each number that matters:

```spice file=divider.cir
A sensor supply from a divider
.param supply=5 spread=0
V1  in  0   {supply}
R1  in  out {agauss(10k, 100*spread, 1)}
R2  out 0   {agauss(20k, 200*spread, 1)}
.op
.meas op level find v(out)
.end
```

The specification stands beside it and names it:

```text file=divider.spec
.title Sensor supply
.netlist divider.cir

* The supply of the board is within 2 %, and it must work from -20 to 70 degrees.
.condition supply=4.9,5,5.1 temper=-20,25,70

.limit level min=3.2 max=3.5 unit=V
.limit level target=3.33 tol=1.5% unit=V when supply=5
```

`ohmic verify divider.spec` prints:

```text
Sensor supply
  result  limit  required                worst      margin  where
  pass    level  3.2 V to 3.5 V      3.26667 V  66.6667 mV  condition 1 (supply=4.9, temper=-20)
  pass    level  3.33 V +- 49.95 mV  3.33333 V  46.6167 mV  condition 2 (supply=5, temper=-20)

pass: 2 limits at 9 simulated points
```

The **margin** is the distance to the nearest limit. It is negative outside. `where` names the worst condition, and `--condition 1` runs it alone.

## Statements

The file has the form of a netlist without a first line for the title: one statement on each line, `*` for comments, `;` or `$ ` for a comment at the end of a line, and
`+` at the start of a line that continues the one before. Capital letters do not matter, and numbers take SPICE suffixes. A unit after a number, as in `5V`, is ignored as in a netlist.
Only `tol`, `yield`, `confidence` and `width` take a percentage. A name or unit with other signs needs quotes, as in `corner="slow-hot"` and `unit="V/us"`.

| Statement | Meaning |
| --- | --- |
| `.netlist FILE [dialect=NAME]` | The circuit. The path starts at the folder of the specification |
| `.title TEXT` | A title for the report. Without it, that of the netlist |
| `.meas ...` | Another measurement, as in [the netlist](analyses.md). The netlist itself stays as it is |
| `.corner NAME [PARAMETER=VALUE ...] [lib SECTION=SECTION ...]` | A named corner |
| `.condition PARAMETER=VALUES ...` | Values that apply in combination with every corner: a list `4.5,5,5.5`, or a range `start:stop:step` |
| `.limit MEASUREMENT ... [unit=UNIT] [when ...]` | A limit, see [below](#limits) |
| `.samples COUNT ...` | Random circuits, see [below](#yield) |
| `.variable ...`, `.minimize ...`, `.maximize ...` | For [`ohmic optimize`](optimization.md), which looks for values that keep the limits. `ohmic verify` only checks their names. It takes the value of the netlist for a `.variable`, even if the netlist has a `.step` for that parameter |
| `.tolerance ...`, `.faults ...` | For [`ohmic rank` and `ohmic faults`](what-if.md), which tell what matters most and what a failed part does. `ohmic verify` only checks their names |

Everything else is an error, and so is a name that the netlist does not have. Messages point at the line.

### Conditions

- Every corner is combined with every combination of the values. The first name varies fastest. To choose single combinations, write a corner for each.
- A parameter is one of a top-level `.param` in the netlist. `temper` is the temperature in degrees Celsius.
- `.step` in the netlist multiplies the conditions as well, unless `.condition` or a corner has the same parameter.
- `lib tt=ss` takes section `ss` where the netlist says `.lib "process.lib" tt`. Only the statements of the netlist and the files that it
  includes count, not those inside of libraries. Several pairs can follow `lib`.
- With corners, the netlist as it is does not run. Add `.corner typical` for that.

### Limits

| Form | Holds if |
| --- | --- |
| `min=60` | The value is 60 or more |
| `max=1m` | The value is 1 m or less |
| `min=1 max=2` | It is between both |
| `target=5 tol=2%`, `target=5 tol=0.1` | It is within 2 % or 0.1 of 5 |

`unit=dB` is only for the report. `when corner=slow,fast temper=27` limits the limit to these conditions; all of the words must fit. A measurement can have several
`.limit` statements, for example a tight one for typical conditions. If several analyses have a measurement of this name, the worst value counts.

Nothing without a number passes. A measurement that finds nothing counts as missed, with the reason in the report. An analysis that fails, for example without
convergence, misses every limit that applies under this condition, also those of other analyses.

To limit the heat of a device or how much of its ratings it uses, measure the tables of [`.losses` and `.ratings`](losses.md#in-a-specification).

## Yield

The parts of a real circuit differ. `agauss`, `gauss`, `aunif`, `unif` and `limit` in the netlist [draw random values](scripts.md#random-circuits), and `.samples` asks
for many such circuits:

```text file=yield.spec
.title Sensor supply with resistors of 1 %
.netlist divider.cir
.corner board spread=1
.condition supply=4.9,5,5.1
.limit level min=3.2 max=3.5 unit=V
.limit level target=3.333 tol=1% unit=V when supply=5
.samples 2000 seed=1
```

```text
Sensor supply with resistors of 1 %
  result  limit  required                 worst       margin  where
  pass    level  3.2 V to 3.5 V       3.21706 V   17.0561 mV  sample 220, condition 1 (board: supply=4.9, spread=1)
  MISSED  level  3.333 V +- 33.33 mV  3.28271 V  -16.9597 mV  sample 220, condition 2 (board: supply=5, spread=1)

Spread of the samples
  limit  required               yield  95 % interval              mean     std dev   Cpk  where Cpk is lowest
  level  3.2 V to 3.5 V         100 %  99.816 % to 100 %     3.26734 V  15.5627 mV  1.44  condition 1 (board: supply=4.9, spread=1)
  level  3.333 V +- 33.33 mV  95.85 %  94.881 % to 96.681 %  3.33402 V  15.8803 mV  0.68  condition 2 (board: supply=5, spread=1)
  Cpk says how far the nearest limit is, in units of 3 std dev. It tells the yield only for a normal distribution.

Yield: 95.85 % (1917 of 2000 samples keep every limit under every condition), 94.881 % to 96.681 % with 95 % confidence

MISSED: 1 of 2 limits at 6000 simulated points
To look at the worst point: ohmic verify yield.spec --condition 2 --sample 220 --waveforms worst.raw
```

One **sample** is one circuit. It keeps its parts under every condition, and is good if it keeps every limit under every condition.

| Option of `.samples` | Meaning | Default |
| --- | --- | --- |
| `seed=N` | Chooses the random values. The same seed gives the same circuits, for any number of threads | `.options seed` of the netlist, or 1 |
| `confidence=95%` | How sure the interval is | 95 % |
| `yield=99%` | The yield that is required. Without it, every sample must be good | – |
| `width=1%` | Stop as soon as the interval of the yield is this narrow | – |
| `stop=decided` | Stop as soon as it is clear whether the required yield is reached | – |

- **The interval** says where the true yield lies: of 100 such intervals at 95 %, at least 95 contain it. It is that of Clopper and Pearson, which is right also when few samples
  or none fail. 100 good samples of 100 only show a yield above 96.4 %.
- With `yield=`, the answer is *pass* if the whole interval is above, *missed* if it is below, and *undecided* if it contains the required yield. Undecided is no
  pass. Take more samples then.
- **Stopping early** needs several looks at the results, at 50 samples and then at each half as many again. Each look could stop at a lucky moment. The intervals are therefore wider, so that
  all of them together have the confidence that you ask for. The share of good samples itself is slightly biased by a stop.
- **Mean, standard deviation and Cpk** are those of the condition where Cpk is lowest. Cpk is the distance from the mean to the nearest limit, divided by three standard
  deviations. It tells a yield only if the values have a normal distribution. The yield above supposes nothing. Samples without a value are not in these numbers, but count as failed.

### What a chip shares, and what differs in it

A parameter with a random function is drawn again at each use, so every device gets a value of its own. A parameter that is computed from it is drawn once, and
all devices that use it share the value:

```spice
.param draw=agauss(0, 1, 1)
* One value for the whole chip: the process.
.param process={draw}
* Another one for each resistor: the mismatch.
R1 a b {1k*(1 + 0.10*process + 0.01*draw)}
R2 b c {1k*(1 + 0.10*process + 0.01*draw)}
```

Without `.samples`, a netlist with random functions gives one random circuit under all conditions, as `ohmic run` does. The factor `spread` in the first example avoids that.

## Options of the command

| Option | Meaning |
| --- | --- |
| `-o`, `--output FILE` | Write the results to a `.json` file, a `.csv` file with a row for each limit under each condition, or an `.xml` file in the format of JUnit, which CI servers show. Repeat it for several files |
| `--json` | Print the JSON in place of the text |
| `--points FILE` | Write a CSV file with the measured values of every point, for a histogram. A measurement with the name of another column appears as `meas(name)` |
| `--waveforms FILE` | Write a [raw file](command-line.md#output) with the waveforms of every point. It is large with many points |
| `--condition N`, `--sample N` | Run only this condition or this sample |
| `--seed N` | Take another seed |
| `-p`, `--param NAME=VALUE` | Take another value for a parameter of the netlist that the specification does not change, such as one that [`ohmic optimize`](optimization.md) has found |
| `-j`, `--jobs N` | Threads. 0, the default, uses every core. The results do not depend on it |
| `-d`, `--dialect NAME` | The [dialect](dialects.md) of the netlist. It goes before that in the specification |
| `-q`, `--quiet`, `--strict` | As for [`ohmic run`](command-line.md#options-of-run-and-sweep) |

The report of a missed limit ends with the command that runs the worst point again and writes its waveforms.

| Exit code | Meaning |
| --- | --- |
| 0 | Everything passes |
| 1 | Results could not be written, or `--strict` met a warning while running |
| 2 | The specification, its netlist or the options have an error, or an output file cannot be opened. Nothing was simulated |
| 3 | A limit is missed, or the yield is undecided. A point that does not converge counts as missed |
| 130 | Interrupted. The report is about the samples that were finished |

Programs in Rust call [`ohmic_session::verify`](../library/sweeps.md#limits-and-yield), and those in Python [`ohmic.verify`](../library/python.md#limits-and-yield).

## Examples

| File | Shows |
| --- | --- |
| [filter_tolerances.spec](../../examples/specifications/filter_tolerances.spec) | The yield of a filter, which agrees with a calculation |
| [amplifier_corners.spec](../../examples/specifications/amplifier_corners.spec) | An amplifier in 27 combinations of corner, temperature and supply |
| [zener_regulator.spec](../../examples/specifications/zener_regulator.spec) | A regulator that fails under one condition |

## What is missing

- The worst case is that of the conditions which you list. Nothing looks for a worse one between them. For the worst case of the tolerances there is
  [`ohmic rank`](what-if.md).
- Yields very near 100 % need many samples: without a failure, 95 % confidence in 99.9 % takes 3688 of them. There is no importance sampling.
- `DEV` and `LOT` tolerances of PSpice are [ignored with a warning](dialects.md). Write the random functions into the parameters.
- The simulator in the browser, the terminal interface and the HTTP server do not read specifications.
- Scripts (`.control`) in the netlist do not run.
