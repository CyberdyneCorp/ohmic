# Which part matters, and what if one fails?

Two commands ask a [specification](specifications.md) more than whether it passes:

| Command | Question | What it does |
| --- | --- | --- |
| `ohmic rank` | Which part matters most? | Moves one part after the other to both ends of its tolerance, and ranks the parts by what that does to each measurement |
| `ohmic faults` | What if a part fails? | Opens and shorts one part after the other, and lists what each fault breaks |

`verify`, `optimize` and these two read the same file, and every limit counts under the same conditions. The names say what comes out: a ranking, and a list of faults. `ohmic sweep` and `.sens` keep their names,
as they answer other questions: what happens over a range of values, and the derivative of one output at the operating point.

This divider measures a battery for a converter. Save it as `battery.cir`:

```spice file=battery.cir
Voltage of a battery for a converter
.param vbat=12
V1  bat 0   {vbat}
R1  bat pin 30k
R2  pin 0   10k
C1  pin 0   100n
* The diode protects the pin.
D1  pin vdd clamp
V2  vdd 0   3.3
.model clamp d(is=10n rs=5 id_max=10m)
.ratings
.op
.meas op level find v(pin)
.meas op supply find v(bat)
.meas op error param='4*level/supply-1'
.end
```

And this as `battery.spec`. The converter may be wrong by 2 %, and its pin survives 3.6 V:

```text file=battery.spec
.netlist battery.cir
.condition vbat=9,12
.limit error target=0 tol=0.02
.limit level max=3.6 unit=V
.tolerance r1 tol=5%
.tolerance r2 tol=1% sigma=3
.faults drift=20%
```

## Which part matters most

```sh
ohmic rank battery.spec
```

```text
Voltage of a battery for a converter

error: 33.3362u, required 0 +- 20m, condition 1 (vbat=9)
  part    tolerance  at the top  at the bottom   share
  r1            5 %     -36.14m        +38.96m  98.7 %
  r2            1 %     +7.482m        -7.519m   1.3 %
  v1    1 % assumed     -330.2n        +336.8n       -
  v2    1 % assumed     +169.4p        -177.4p       -
  worst case -43.6299m to 46.4755m, beyond the limit by 26.48m; spread 21.83m (1 std dev)
  Tighten first: r1

level: 3.00007 V, required <= 3.6 V, condition 2 (vbat=12)
  part    tolerance  at the top  at the bottom   share
  r1            5 %   -108.4 mV      +116.9 mV  98.7 %
  v1    1 % assumed      +30 mV         -30 mV       -
  r2            1 %   +22.44 mV      -22.56 mV   1.3 %
  v2    1 % assumed   +17.63 nV      -27.32 nV       -  not linear
  worst case 2.86909 V to 3.1394 V, margin 460.6 mV; spread 65.49 mV (1 std dev)

3 parts without a tolerance changed by an assumed 1 %, which the sums leave out.

Without any effect: c1

Not changed, as they have no single value: d1

pass without any change, but the worst case breaks 1 of 2 limits, after 24 simulations
```

With exact parts the limits hold. But R1 alone moves the error by almost 4 %, and no better R2 would help: the answer to "where do I pay for a better part?" is R1.

Each table shows the condition where the worst case is closest to the limit, or farthest beyond it. Files have all conditions.

| Column | Meaning |
| --- | --- |
| `tolerance` | How far the part goes in both directions |
| `at the top`, `at the bottom` | The change of the measurement with the part at the upper and the lower end of its tolerance. These are two simulations, and no derivative |
| `share` | The part's share of the variance. The shares of all parts that count are 100 % |
| `not linear` | The two changes are not equal and opposite, by more than a tenth. The sums below are then less reliable |
| `lost in the tolerances of the solver` | The change is so small that it may be an error of the simulation. One more simulation with a tenth of `reltol` tells how large that is |
| `no value` | The measurement has no result with this change. The sums then lack the part, and say so |

- **The worst case** adds the changes of all parts in the bad direction. This is *extreme value analysis*. It is exact only if the parts do not influence each other and no measurement turns back in between.
- **The spread** is the root of the sum of the squares (*RSS*), one standard deviation. This is what `ohmic verify` finds with [random samples](specifications.md#yield), as long as the circuit is nearly linear.
  For one part alone it follows the parabola through both ends and the middle, so a result that rises at both ends has a spread, too. What two parts do only together is missing.
- **Tighten first** names the part that adds most to the worst case of a limit that the worst case breaks. It can differ from the one with the largest share, since a part whose values are all equally likely spreads
  more than one with the same reach that is mostly near its middle.

Both methods, and when to take which, are in the handbook ECSS-Q-HB-30-01A, *Worst case analysis*, of the European space agencies (2011, free to read). We know it from extracts.

Many parts that are lost in the tolerances of the solver ask for a smaller `.options reltol` in the netlist.

### Tolerances

```text
.tolerance NAME ... tol=SHARE [sigma=COUNT]
```

- A name is an element such as `r1`, all that begin alike, `r*`, or a parameter of the netlist by its whole name. Of several statements for one part, the last one counts.
- `tol=5%` is the largest change. Every value within it is equally likely, unless `sigma=3` says that it is so many standard deviations of a normal distribution.
- Without a statement, the [random functions](netlist.md) of the netlist count: `agauss(0, 25m, 3)` has the ends ±25m. Each one is a part of its own, such as `xu1[vref] (1)` and `(2)` for the two in this parameter of `XU1`.
  A `.tolerance` for an element goes before those in its value. A parameter with a random function is [drawn again at each use](specifications.md#yield), so its effect stands at what uses it, and the parameter itself is in the list without any effect.
- **A part without any tolerance changes by 1 %**, marked `1 % assumed`. This shows how much it matters, but the sums leave it out, as nobody promised it. If no part has a tolerance, the sums count them all.
- An element with a model or an expression instead of a value, such as a diode, cannot change, nor can a source with a waveform. Give a parameter of its model or waveform a random function, or `.tolerance`. The report lists these elements.

A part in a subcircuit counts only with a tolerance. `ohmic verify` checks the names in `.tolerance`, but does not use it: for samples, write random functions into the netlist.

`ohmic rank` has the exit code 0 if every limit holds without a change, also if the worst case breaks one. `--all` ranks the parts for every `.meas`, also without a limit. `--top 3` shows only three parts for each.

## What if a part fails

```sh
ohmic faults battery.spec
```

```text
Voltage of a battery for a converter
  result    fault     what                                       beyond  worst in
  MISSED    r1 short  error 2.99536, required 0 +- 20m          14877 %  condition 1 (vbat=9)
  MISSED              level 11.9836 V, required <= 3.6 V          233 %  condition 2 (vbat=12)
  OVERLOAD            d1 uses 16389 % of id_max, allowed 100 %  16289 %  condition 2 (vbat=12)
  MISSED    r2 short  error -999.999m, required 0 +- 20m         4900 %  condition 2 (vbat=12)
  MISSED    c1 short  error -999.999m, required 0 +- 20m         4900 %  condition 2 (vbat=12)
  MISSED    r1 open   error -999.967m, required 0 +- 20m         4900 %  condition 2 (vbat=12)
  MISSED    r2 open   error 579.802m, required 0 +- 20m          2799 %  condition 1 (vbat=9)
  MISSED    d1 short  error 466.666m, required 0 +- 20m          2233 %  condition 1 (vbat=9)
  MISSED    r1 -20 %  error 176.502m, required 0 +- 20m           783 %  condition 1 (vbat=9)
  MISSED    r2 -20 %  error -157.874m, required 0 +- 20m          689 %  condition 2 (vbat=12)
  MISSED    r2 +20 %  error 142.895m, required 0 +- 20m           614 %  condition 1 (vbat=9)
  MISSED    r1 +20 %  error -130.409m, required 0 +- 20m          552 %  condition 2 (vbat=12)

Faults that no limit notices:
  nothing wrong to be seen: c1 open, c1 +20 %, c1 -20 %, d1 open

Without faults: v1, v2

Not checked, without ratings: r1, r2, c1

MISSED: 14 faults after 38 simulations: 10 beyond a limit, 0 only beyond a rating, 0 not known, 4 without a trace
```

The worst fault is first. `beyond` is the distance to the limit, as a share of the limit. Two lessons are in this table:

- If R1 is shorted, D1 gets more current than it survives, and the converter more voltage. Two resistors of 15 kΩ in series would still keep the current small after one of them has failed.
- **Nobody notices that D1 is open.** It protects the pin, and does nothing until something else is wrong. The list `Faults that no limit notices` shows faults that stay hidden until a second one comes.

### Faults

| Fault | What is simulated |
| --- | --- |
| `r1 open`, `m1 g open` | The pin is cut off. Between it and its node are 1 GΩ. For a part with two pins, one is enough, but for a subcircuit, which can have a ground inside |
| `r1 short`, `m1 d-s short` | 10 mΩ between two pins. Every pair of pins has its turn, unless both are at the same node anyway |
| `r1 +20 %`, `r1 -20 %` | The value has drifted, with `drift=` only. The report names the resistors, capacitors, coils and sources whose value is no number, which cannot drift |

Nothing else in the netlist changes. In the tests, 18 such circuits give the same result as netlists that were changed by hand, in Ohmic and in ngspice 47.

- **An open pin has two simulations.** Nobody knows where the leakage of a broken joint goes. In the first one 1 GΩ leads to where the pin was, and in the second one both sides have 1 GΩ to ground. The worse one counts. If one of them
  keeps all limits and the other does not, the result is `NOT KNOWN`.
- **The bulk of a MOSFET** goes with its source if both are at the same node, as they are one pin of a real part.
- **Nodes for temperatures** of a transistor or diode are no pins, and have no faults.
- **Random functions** of the netlist give their middle, as in a ranking. `ohmic verify` without `.samples` takes one random circuit instead, so its result can differ from that without a fault here.
- **Time.** What a fault does in `.tran` is there from the start: no part breaks during a simulation.

### Results

| Result | Meaning |
| --- | --- |
| `MISSED` | A limit is missed, or its measurement has no value |
| `OVERLOAD` | A device uses more of a [rating](losses.md#ratings) than `.ratings` allows, or leaves its `.soa`. Without `.ratings` in the netlist nothing is checked, and the report says so |
| `NOT KNOWN` | There is no answer: the circuit has no solution, or an open pin floats and the result depends on its voltage, as with the gate of a MOSFET. This is never a pass |
| `nothing wrong to be seen` | All limits and ratings hold |

What happens to a part after an overload is not simulated. It may open or short, which is another fault.

**Write a limit for the current of every supply.** A short across an ideal source changes no voltage, and only such a limit notices it: `.meas op current find i(v1)` and `.limit current min=-1`.

### What fails

```text
.faults [open=OHMS] [short=OHMS] [drift=SHARE,...] [inside=NAMES] [only=NAMES] [without=NAMES] [sources=yes]
```

| Setting | Meaning |
| --- | --- |
| `open=1g`, `short=10m` | The resistances. 1 GΩ is far above every resistor of a board, and far below what the solver adds at each node for convergence. 10 mΩ is a bridge of solder. In a chip a short has more, see [below](#sources) |
| `drift=20%,50%` | Values also change by these shares in both directions. Without it there is no drift, since how far a part drifts depends on its kind |
| `inside=x1,x2` | Parts within these subcircuits fail, too. `inside=*` takes all. Otherwise a subcircuit is one part, whose pins fail |
| `only=r*,m1`, `without=c3` | Only these parts, or all but these. Lists have commas, and `*` stands for any text. `only=x1.r1` needs no `inside=` |
| `sources=yes` | Sources and ideal elements fail, too: those with the letters V, I, E, F, G, H, B, K and A. They usually stand for what is not on the board. One named in `only=` always fails |

### This is not an FMEA

A *failure modes and effects analysis* is the work of people who know the product. This table answers one of its columns, what a fault does to the circuit, for the faults in the list. It does not say

- how likely a fault is. There are no failure rates,
- whether a fault is dangerous. No safety standard is applied, and a circuit that passes here is not safe by that,
- what two faults at once do. A fault that no limit notices can wait for a second one,
- what happens between copper tracks, in connectors or in software, and what heat does.

Simulation models also end where parts break. A MOSFET with 12 V more than it stands conducts well in its model. So give devices their ratings.

### Sources

One fault at a time, opens, shorts and drift are not our idea. Of these documents we have read summaries and extracts, and none as a whole:

- MIL-STD-1629A (1980) treats each failure as the only one in the system, and asks for a second one where the first cannot be detected. So faults that no limit notices have their own list. IEC 60812:2018 is today's standard for an FMEA;
  we have read only its public summary.
- IEC 62368-1, clause B.4, on the safety of electronic equipment shorts any two leads of a component and opens any one lead, one at a time. We know this from [a public presentation](https://peg.atis.org/wp-content/uploads/2019/03/IEC62368-1_and_Pluggable_Mains_Powered_Equipment_Surge_Protection-MMaytum.pdf) by M. Maytum, not from the standard itself.
- FMD-91 (Reliability Analysis Center, 1991) counted how parts fail. Shorted, open and drift are the main groups for capacitors.
- Makers of chips publish a *pin failure mode analysis* with each pin open, and shorted to ground, to its neighbour and to the supply. `ohmic faults` shorts the pins of a part only among each other.
- IEEE 2427 is about defects in analog chips. According to papers about its draft, the working group took 1 GΩ for an open and 200 Ω for a short as usual values. For a chip, write `short=200`.

## Options of the commands

| Option | Meaning |
| --- | --- |
| `-o`, `--output FILE` | Write all results to a `.json` or `.csv` file. Repeat for both |
| `--json` | Print the JSON in place of the text |
| `-j`, `--jobs N` | Number of threads. The results do not depend on it |
| `-p`, `--param NAME=VALUE` | Another value for a parameter of the netlist |
| `--all`, `--top N` | For `ohmic rank`, see [above](#tolerances) |

`--dialect`, `--spiceinit`, `--add`, `--quiet` and `--strict` are those of [`ohmic verify`](specifications.md#options-of-the-command). `.samples`, `.variable`, `.minimize` and `.maximize` have no effect here.

| Exit code | Meaning |
| --- | --- |
| 0 | `rank`: every limit holds without a change. `faults`: every limit and rating holds without a fault and with each of them |
| 1 | Results could not be written, or `--strict` met a warning while running |
| 2 | The specification, its netlist or the options have an error, or an output file cannot be opened. Nothing was simulated |
| 3 | A limit or rating does not hold, or a result is not known |
| 130 | Interrupted with Ctrl+C. The report is about what was finished |

Programs in Rust call [`Verification::rank` and `Verification::faults`](../library/sweeps.md#parts-that-matter-and-faults), and those in Python [`ohmic.rank` and `ohmic.faults`](../library/python.md#parts-that-matter-and-faults).

## How long it takes

A ranking simulates every condition twice, and twice more for each part. Faults take one simulation for each short and each drift, and two for each open pin, under every condition. Ten amplifier stages with 60 parts and two sources, `.op`, `.ac` and `.tran`, took on a computer with 20 threads

| | Simulations | One thread | All threads |
| --- | --- | --- | --- |
| `ohmic rank` | 104 | 0.58 s | 0.09 s |
| `ohmic faults`, 160 faults | 241 | 1.4 s | 0.20 s |

## Example

[regulator.spec](../../examples/what_if/regulator.spec) is the regulator of the [course about a board](../tutorial/boards/limits.md), with a load that changes and ratings.

## What is missing

- Failure rates, two faults at once, and shorts between parts that are not connected.
- Parts that break during a simulation.
- Tolerances that go together, such as those of resistors in one package. Each part varies by itself, apart from a random function in a parameter that several parts use.
- The simulator in the browser, the terminal interface and the HTTP server do not read specifications, so they have neither command.
