# Python

The package `ohmic` simulates a netlist inside your Python program and gives you the results as [NumPy](https://numpy.org) arrays.

```python
import ohmic

circuit = ohmic.Circuit("""How fast does this filter react?
.param r=1k
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  out {r}
C1 out 0   1u
""")

tran = circuit.tran("10u", "5m")
time, output = tran.scale, tran["v(out)"]

print(len(time), "points until", time[-1], "s")
print(f"{output[time > 1e-3][0]:.2f} V after 1 ms")
```

It prints:

```text
526 points until 0.005 s
0.63 V after 1 ms
```

A netlist is the text that describes a circuit; the [tutorial](../tutorial/README.md) teaches it. Its first line is always a title.

## Build the package

The package is **not on PyPI**, so you build it from the [repository](https://github.com/CyberdyneCorp/ohmic). You need Python 3.11 or later and
[Rust](https://rustup.rs) 1.88 or later. In a virtual environment:

```sh
git clone https://github.com/CyberdyneCorp/ohmic
pip install ./ohmic/python
```

This takes some minutes, as it compiles the simulator. One build works for every Python from 3.11 on, but not for those without the global
interpreter lock ("free-threaded"). It is tested on Linux only.

`pip install './ohmic/python[plot]'` adds Matplotlib for the [plot](#a-plot) below. The interface is young and may change with every version.

## Load a netlist

| Call | Reads |
| --- | --- |
| `ohmic.Circuit(text)` | Text |
| `ohmic.Circuit.open(path)` | A file, and those that it includes |

Both take `params`, which gives other values to `.param` statements, and `dialect`: `"ngspice"`, `"hspice"`, `"pspice"` or `"ltspice"`. See
[dialects](../guide/dialects.md). `Circuit` also takes a `path`. Messages name it, and included files are looked for in its folder.

A value is a number, or text with a SPICE suffix such as `"4.7k"`. The suffixes are those of ngspice in every dialect, as on the command line: `"2x"` is 2,
also for a netlist of HSPICE, and `"2meg"` is two million. The case of names does not matter, here and everywhere else.

A netlist with mistakes gives a `NetlistError`. Its message has a line for each, and `diagnostics` has the parts of these messages:

```python
import ohmic

try:
    ohmic.Circuit("""A netlist with a mistake
V1 in  0   5
R1 in  out 1k5
R2 out 0   1k
""")
except ohmic.NetlistError as error:
    print(error)
    for found in error.diagnostics:
        print(found.line, found.column, found.code)
```

It prints:

```text
<netlist>:3:12: error[E0202]: `1k5` is neither a number nor a parameter (write `1.5k`; a letter cannot stand for the decimal point)
3 12 E0202
```

## Run analyses

A method for each common analysis returns its results. The arguments have the order of the statement in SPICE:

| Call | Statement |
| --- | --- |
| `circuit.op()` | `.op` |
| `circuit.dc("v1", 0, 5, 0.1)` | `.dc v1 0 5 0.1` |
| `circuit.ac("dec", 10, 1, "1meg")` | `.ac dec 10 1 1meg` |
| `circuit.tran("1u", "1m")` | `.tran 1u 1m` |
| `circuit.noise("v(out)", "v1", "dec", 10, 1, "1meg")` | `.noise v(out) v1 dec 10 1 1meg` |

In the dialect of HSPICE, `tran` has neither a start nor a largest step.

`circuit.run()` performs all analyses that the netlist asks for. `circuit.run("tran")` chooses the `.tran` of the netlist, and
`circuit.run(".tran 1u 1m")` replaces the analyses of the netlist by this one. In this way every [analysis](../guide/analyses.md) works, such as `.pz`, `.stb`, `.disto`,
`.sp`, `.pss` or `.hb`. Give several on lines of their own, or as a list.

The result of `run` has the analyses by name, `result["tran"]`, and by number, `result[0]`:

```python
import ohmic

circuit = ohmic.Circuit("""A filter with a cutoff near 159 Hz
V1 in  0   dc 1 ac 1 sin(0 1 1k)
R1 in  out 1k
C1 out 0   1u
.ac dec 100 1 100k
.tran 1u 10m 5m 1u
.meas ac cutoff when vdb(out)=-3.0103
.four 1k v(out)
""")

result = circuit.run()
ac = result["ac"]
print(f"{ac.measurements['cutoff']:.1f} Hz")
print(ac["v(out)"].dtype, f"{ac['vdb(out)'][-1]:.1f} dB at {ac.scale[-1]:.0f} Hz")

[fourier] = result["tran"].fourier
print(f"{fourier.magnitudes[0]:.3f} V at {fourier.frequencies[0]:.0f} Hz")

zeros = circuit.run(".pz in 0 out 0 vol pol")["pz"]
print(zeros.keys(), zeros["pole(1)"])
```

It prints:

```text
159.2 Hz
complex128 -56.0 dB at 100000 Hz
0.157 V at 1000 Hz
['pole(1)'] (-1000.0000000000001+0j)
```

## Read results

`analysis["v(out)"]` is an array. Names are those of `.print`: `v(a,b)` is a difference, `i(v1)` a current, and for complex
results `vdb(out)`, `vm(out)` and `vp(out)` are decibels, magnitude and phase in radians.

| Member | What it is |
| --- | --- |
| `scale` | The time, the frequency or the swept value: always real numbers. `None` after `.op` and other analyses with single values |
| `keys()` | The names of the signals. The scale comes first |
| `unit("v(out)")` | `"V"` |
| `measurements` | The results of `.meas` by name. One without a value is `nan`, and a warning says why |
| `fourier` | The results of `.four`, each with `signal`, `frequency`, `dc`, `frequencies`, `magnitudes`, `phases` in degrees and `thd` in percent |
| `tables` | The parts of an analysis that has several, by name. `.noise` has `noise` and `integrated noise`. A signal that is in more than one has to be taken from here, as in `pss.tables["pssfreq"]["v(out)"]`. [`.losses` and `.ratings`](../guide/losses.md) add tables of these names: `tran.tables["losses"]["loss(m1)"]` |
| `tables[name].buses` | The vectors at the pins of [Verilog modules](../guide/verilog.md), such as `n1.q`, each with the names of its bits, the highest first |
| `messages` | What models in Verilog-A and modules in Verilog write |

- The time steps are not even: they are short where voltages change fast. `numpy.interp(even_times, tran.scale, tran["v(out)"])` reads
  between them, for example before an FFT.
- Without a scale an array has no dimensions. It works like a number, and `float(op["v(out)"])` makes one of it.
- Arrays cannot be written, since every use of a name gives the same one. Take a `copy()` to change it.

Names such as `@m1[gm]` are values inside a device, after `op`, `dc` and `tran`:

```python
import ohmic

circuit = ohmic.Circuit("""A transistor with a load
.model n nmos level=1 vto=0.7 kp=200u lambda=0.02
Vdd vdd 0   3
Vg  g   0   1
Rd  vdd d   10k
M1  d   g   0 0 n w=10u l=1u
""")

op = circuit.op()
for name in ["@m1[id]", "@m1[gm]", "@m1[gds]"]:
    print(name, f"{op[name]:.3g}")
print(f"gain {-op['@m1[gm]'] / (op['@m1[gds]'] + 1e-4):.2f}")
```

It prints:

```text
@m1[id] 9.37e-05
@m1[gm] 0.000625
@m1[gds] 1.8e-06
gain -6.14
```

These names are not in `keys()`, but `in` finds them, as in `"@m1[gm]" in op`. They have no `unit`. The guide lists the [values of each device](../guide/analyses.md). A device in a subcircuit has its path before its name, as in `@x1.m1[gm]`. After an `.ac` they
exist only if the netlist names them in a `.save` statement.

### A file for waveform viewers

`write_vcd` writes the digital signals of a transient analysis as a [value change dump](../guide/command-line.md#value-change-dumps), which
programs such as GTKWave show:

```python
import ohmic

circuit = ohmic.Circuit("""A clock and its half
V1 a 0 pulse(0 5 5n 1n 1n 9n 20n)
A1 [a] [clk] input
A2 half_n clk null null half half_n half
.model input adc_bridge(in_low=1 in_high=4)
.model half d_dff(ic=0)
""")

table = circuit.tran("1n", "100n").tables["tran"]
table.write_vcd("half.vcd", signals=["v(a)"], buses=["both=half,clk"])

with open("half.vcd") as file:
    print([line.strip() for line in file if line.startswith("$var")])
```

It prints:

```text
['$var wire 2 ! both [1:0] $end', '$var real 64 " a $end', '$var wire 1 # half_n $end']
```

`signals` names analog ones to add, or `"all"`. `buses` shows bits as one signal, as `--bus` does. The package never writes files that a module names with
`$dumpfile`.

## Change values

A circuit never changes. `with_values` gives a new one:

```python
import ohmic

divider = ohmic.Circuit("""A divider
.param r=1k
V1 in  0   12
R1 in  out {r}
R2 out 0   {2*r}
""")

heavier = divider.with_values({"r2[r]": "1k"})
for circuit in [divider, divider.with_values(r="5k"), heavier]:
    op = circuit.op()
    print(f"{op['v(out)']:.1f} V, {op['i(v1)'] * 1e3:.1f} mA")
```

It prints:

```text
8.0 V, -4.0 mA
8.0 V, -0.8 mA
6.0 V, -6.0 mA
```

- `r` is a `.param`, and everything computed from it follows. `temper` is the temperature in degrees Celsius. The
  netlist is compiled again, but its text and libraries are read only once more, however often you change something. So they have
  to stay as they are; load the netlist again after you change a file.
- `r2[r]` is a value of one device, which takes less time. The value of a source is `v1[dc]`, that of a capacitor `c1[c]`, that of an inductor
  `l1[l]`, and the width of a transistor in a subcircuit `x1.m1[w]`. Expressions do not follow it.

`with_analyses(".tran 1u 1m")` gives a circuit with other analyses. Use it if you run the same ones for many values: `tran`, `dc`, `ac`, `noise` and
`run` with a statement read the netlist and its libraries again in every call. With a large library of models, that takes much longer than
a short simulation:

```python
import ohmic

circuit = ohmic.Circuit("""A filter
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  out 1k
C1 out 0   1u
""")

charging = circuit.with_analyses(".tran 10u 1m")
for r in ["1k", "2k"]:
    tran = charging.with_values({"r1[r]": r}).run()["tran"]
    print(f"{tran['v(out)'][-1]:.2f} V")
```

It prints:

```text
0.63 V
0.39 V
```

## Sweeps

`sweep` runs many variants on all cores and returns a list of results:

```python
import numpy as np
import ohmic

circuit = ohmic.Circuit("""Power in a load
.param load=50 supply=10
V1 in  0   {supply}
R1 in  out 50
R2 out 0   {load}
.op
.meas op level find v(out)
.meas op power param='level*level/load'
""")

results = circuit.sweep({"load": np.arange(10, 101, 10), "supply": [5, 10]})
best = max(results, key=lambda result: result["op"].measurements["power"])
print(len(results), best.values, f"{best['op'].measurements['power']:.3f} W")

# Resistors with a tolerance of 1 %, each run with values of its own.
random = np.random.default_rng(seed=1)
parts = random.normal([50, 50], 0.5, size=(1000, 2))
variants = [{"r1[r]": r1, "r2[r]": r2} for r1, r2 in parts]
levels = np.array([result["op"]["v(out)"] for result in circuit.sweep(variants)])
print(levels.shape, f"{levels.mean():.2f} V, deviation {levels.std() * 1e3:.0f} mV")
```

It prints:

```text
20 {'load': 50.0, 'supply': 10.0} 0.500 W
(1000,) 5.00 V, deviation 36 mV
```

- A mapping gives all combinations of its values, and the first name varies fastest. A list of mappings gives one result for each of them.
- `result.values` says what differs from the circuit.
- `.step` statements of the netlist multiply the points, except for a parameter that you give. `circuit.sweep()` runs the `.step` statements alone.
  A netlist with `.step` has no single result, so `run`, `op` and the like refuse it.
- The second argument chooses the analyses as in `run`. `jobs=4` uses four threads. A number that is
  above both the points and the cores is reduced. The results do not depend on their number.
- All results stay in memory. For long waveforms, `signals=["v(out)"]` keeps only these and the scale. `run` takes it as well. While a point
  is computed, it needs the memory for all signals.

## Limits and yield

`verify` runs a [specification](../guide/specifications.md), a file with limits for measurements, and returns a report:

```python
from pathlib import Path

import ohmic

Path("divider.cir").write_text("""Resistors of 1 %
.param supply=10
V1 in  0   {supply}
R1 in  out {agauss(1k, 10, 1)}
R2 out 0   {agauss(1k, 10, 1)}
.op
.meas op level find v(out)
""")
Path("divider.spec").write_text("""
.netlist divider.cir
.condition supply=9.9,10,10.1
.limit level target=5 tol=2% unit=V
.samples 2000 yield=90%
""")

report = ohmic.verify("divider.spec")
good, worst = report.yield_, report.limits[0].worst
print(report.status, f"{good.share:.2%}, between {good.low:.2%} and {good.high:.2%}")
print(f"worst: {worst.value:.3f} V", report.conditions[worst.condition - 1].values)
```

It prints:

```text
missed 82.45%, between 80.71% and 84.09%
worst: 5.181 V {'supply': 10.1}
```

A missed limit is no exception: `report.passed` says whether all is well. A mistake in the file or the netlist is a `NetlistError`. `condition=` and
`sample=` run one point alone.

## Finding values

`optimize` looks for values that keep the limits, as [`ohmic optimize`](../guide/optimization.md) does. `.variable` in the specification names what may change:

```python
from pathlib import Path

import ohmic

Path("parts.cir").write_text("""A divider
.param r1=1k r2=1k
V1 in  0   10
R1 in  out {r1}
R2 out 0   {r2}
.op
.meas op level find v(out)
.meas op error param='abs(level-3.21)'
""")
Path("parts.spec").write_text("""
.netlist parts.cir
.variable r1 min=1k max=10k series=E12
.variable r2 min=1k max=10k series=E12
.minimize error unit=V
""")

best = ohmic.optimize("parts.spec")
print(best.values, f"{best.objective * 1000:.1f} mV, {best.ending}")
op = ohmic.Circuit.open("parts.cir", params=best.values).run()["op"]
print(f"level: {op.measurements['level']:.4f} V")
```

It prints:

```text
{'r1': 10000.0, 'r2': 4700.0} 12.7 mV, exhausted
level: 3.1973 V
```

`best.report` is what `verify` gives for these values. Limits that cannot hold are no exception: look at `best.passed`. `simulations=` limits the work, and `seed=` lets the search look in other places.
The result may be a [local optimum](../guide/optimization.md#how-far-to-trust-the-result).

## Parts that matter, and faults

`rank` tells which part matters most for each limit, and `faults` what happens if one part after the other fails, as [`ohmic rank` and `ohmic faults`](../guide/what-if.md) do:

```python
from pathlib import Path

import ohmic

Path("halves.cir").write_text("""A divider
V1 in  0   10
R1 in  out 3k
R2 out 0   1k
.op
.meas op level find v(out)
""")
Path("halves.spec").write_text("""
.netlist halves.cir
.tolerance r1 tol=5%
.tolerance r2 tol=1%
.limit level target=2.5 tol=5% unit=V
""")

for effect in ohmic.rank("halves.spec").measurements[0].effects:
    print(f"{effect.part}: {effect.up * 1000:+.1f} mV, {effect.share:.0%}")
for fault in ohmic.faults("halves.spec").faults:
    print(fault.part, fault.fault, fault.result, fault.missed)
```

It prints:

```text
r1: -90.4 mV, 96%
v1: +25.0 mV, 0%
r2: +18.7 mV, 4%
r2 open missed [('level', 1, 9.99997000012)]
r1 short missed [('level', 1, 9.999900001333316)]
r1 open missed [('level', 1, 0.0)]
r2 short missed [('level', 1, 3.3332888894814734e-05)]
```

A fault without a solution is no exception: its `result` is `'not known'`. `faults(...).unnoticed` has the faults that no limit notices.

## A plot

With Matplotlib, for example after `pip install './ohmic/python[plot]'`:

```python
import matplotlib.pyplot as plt
import ohmic

circuit = ohmic.Circuit("""A resonant circuit
.param r=10
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  a   {r}
L1 a   out 1m
C1 out 0   1u
""")

figure, axes = plt.subplots()
for result in circuit.sweep({"r": [10, 30, 100]}, ".tran 1u 1m"):
    tran = result["tran"]
    axes.plot(tran.scale * 1e3, tran["v(out)"], label=f"{result.values['r']:.0f} Ω")
    print(result.values, f"{tran['v(out)'].max():.2f} V")
axes.set(xlabel="Time in ms", ylabel=f"v(out) in {tran.unit('v(out)')}")
axes.legend()
figure.savefig("resonance.png")
```

It prints:

```text
{'r': 10.0} 1.60 V
{'r': 30.0} 1.18 V
{'r': 100.0} 1.00 V
```

## Compiled models

Netlists for ngspice load compiled models with `pre_osdi`. Ohmic reads [their Verilog-A sources](../guide/verilog-a.md#compiled-models) in their place, and `notes` of a `Circuit` says which files these were:

```python
from pathlib import Path
import ohmic

Path("kit/verilog-a").mkdir(parents=True)
Path("kit/verilog-a/part.va").write_text("""`include "disciplines.vams"
module part(p, n);
  inout p, n;
  electrical p, n;
  analog I(p, n) <+ V(p, n) / 50;
endmodule
""")
circuit = ohmic.Circuit("""A compiled model
V1 a 0 1
.model m part
N1 a 0 m
.osdi kit/osdi/part.osdi
""")
print(circuit.notes[0])
print(circuit.op()["i(v1)"])
```

It prints:

```text
the Verilog-A source `kit/verilog-a/part.va` gives the model `part`
-0.02
```

`$NAME` in the name of a file, such as `$PDK_ROOT`, stands for a variable of the environment, as in the program `ohmic`. The start file `.spiceinit` is not read: write its `osdi` lines as `.osdi` into the netlist, or name the
sources with `.hdl`.

## Errors and warnings

| Exception | When |
| --- | --- |
| `NetlistError` | The text of the netlist or of an analysis has errors |
| `SimulationError` | An analysis has no result, for example because it does not converge |
| `InternalError` | Ohmic itself has a mistake. Please report it |
| `ValueError`, `TypeError` | A call makes no sense, as with a parameter that does not exist |
| `KeyError` | There is no such signal or analysis |
| `OSError` | The file cannot be read |

The first three are kinds of `OhmicError`. When one point of a sweep or one analysis fails, the others still run, and then there is
a `SimulationError`. Its `results` has all that there is, also the rows before the failure. With `check=False` there is no exception:
`run` and `sweep` return the results, and `error` in a result and its analyses is a sentence or `None`.

What you should know about a result that is there comes through the module `warnings`: a `NetlistWarning` about the text, a
`SimulationWarning` about the result. Both are kinds of `OhmicWarning`. A `FailedTestWarning`, which is a kind of `SimulationWarning`, says that an
assertion, `$error` or `$fatal` of a [test bench](../guide/systemverilog.md#test-benches) in SystemVerilog found something wrong; `failures` of the analysis lists
these messages. This makes errors of them:

```python
import warnings
import ohmic

warnings.simplefilter("error", ohmic.OhmicWarning)

try:
    ohmic.Circuit("""A typing error
V1 a 0 1
R1 a 0 1k
.op
.print op v(b)
""")
except ohmic.NetlistWarning as warning:
    print(warning)
```

It prints:

```text
<netlist>:5:11: warning[W0704]: there is no node `b`, so this is left out
```

## Step by step beside your program

`live` begins a transient analysis that waits for your program: the software of a microcontroller, a model of a motor, or a loop that decides what happens
next. A source written with `external` is a pin of the
program. Here the program looks at a capacitor once in a millisecond, and turns its pin on below 2.5 V:

```python
import ohmic

circuit = ohmic.Circuit("""A program charges a capacitor
Vpin pin 0   external rser=30
R1   pin out 10k
C1   out 0   1u
R2   out 0   100k
""")

live = circuit.live("100u", 3600)
level = 0
for millisecond in range(1, 21):
    wanted = 5 if live["v(out)"] < 2.5 else 0
    live.drive("vpin", [(live.time, level), (live.time + 1e-6, wanted)])
    level = wanted
    live.go_on(millisecond * 1e-3)

print(f"{live['v(out)']:.2f} V after {live.time:.3f} s")
```

It prints:

```text
2.42 V after 0.020 s
```

- `go_on(until)` goes on until exactly that time and returns a `Table` with the rows of this slice. Joined with `numpy.concatenate`, they are the whole
  waveform. `complete` of the last slice is true, and of the others false.
- `live["v(out)"]` is the present value as a number, also of a difference, a current or the level of a digital node.
- `drive(source, points)` gives times and values, with straight lines between them. `set_resistance(source, ohms)` changes the resistance in series, and
  `math.inf` disconnects the pin.
- A slice that you stop with Ctrl+C or that fails ends the analysis. `ended` says so, and the values before it stay.

Edges, the choice of the stop time and the delay of a slice are the same as [for programs in Rust](running.md#step-by-step-beside-another-program). `.meas`, `.four` and the texts of
`$display` are not in these results, and neither are device values such as `@r1[i]`.

## Stop and watch a simulation

Ctrl+C stops a simulation like any other Python code, with a `KeyboardInterrupt`. `progress` names a function that gets the part
that is done, from 0 to 1, about 20 times each second. If it raises an exception, the simulation stops, and `run` or `sweep` raises the same one. This is the
way to stop a simulation in a thread that is not the main one:

```python
import time
import ohmic

circuit = ohmic.Circuit("""Ten seconds in steps of a nanosecond
V1 a 0 sin(0 1 1meg)
R1 a 0 1k
.tran 1n 10
""")

deadline = time.monotonic() + 0.3


def watch(done):
    if time.monotonic() > deadline:
        raise TimeoutError(f"only {done:.0%} done")


try:
    circuit.run(progress=watch)
except TimeoutError as error:
    print(error)
```

It prints:

```text
only 0% done
```

The rows computed so far are lost in both cases. The simulation looks for a reason to stop between the steps of its work: one large matrix, `.pz` and `.sens` of a large
circuit, and compiling a netlist at a point of a sweep are finished first.

## Threads

- Other Python threads go on while Ohmic calculates.
- Circuits, results and arrays cannot be changed, so several threads can use the same ones. Only what `live` returns belongs to one
  thread at a time: a second one gets a `RuntimeError` while a slice runs.
- They cannot be pickled. A process of `multiprocessing` needs the text of the netlist, but `sweep` already uses all cores.

## Limits and safety

The limits are those of the command line. They catch mistakes and do not protect against strangers:

- A netlist has at most 5,000,000 statements, 5,000,000 elements, 2,000,000 instances of subcircuits and 100,000 includes. A file has at most 256 MiB, and a sweep at most
  1,000,000 points.
- Neither the time nor the memory of a simulation is limited. All results are kept in memory.
- A netlist can read any file that your program may read, with `.include`, `.lib` and `.hdl`. It cannot write files or start programs.

So do not load netlists of strangers in this way. The [HTTP server](../guide/server.md#what-a-netlist-may-do) is made for them.

**`.control` scripts are not run.** A netlist with one gives a `NetlistWarning`, and its other statements work. Only `osdi` and `pre_osdi` in it have an effect: see [compiled models](#compiled-models). A script with nothing else gives no warning. Write the loop in Python, or let
[the program](other-languages.md) run the script.

## Compared with starting the program

Medians on one computer with 20 logical cores that also did other work. All ways gave the same numbers:

| Task | Package | Program |
| --- | --- | --- |
| A rectifier with 500,010 time steps, until `v(out)` is an array | 0.48 s | 1.8 s through CSV and `numpy.loadtxt` |
| 1,000 variants of a filter with one `.meas`, each run on its own | 0.61 s | 4.1 s: 1,000 processes that print JSON |
| The same variants as one sweep, on all cores | 0.04 s | 0.06 s: `ohmic sweep --json` |

If you need only measurements, the program with `--json` is as fast as the package for one long simulation: 0.46 s. The JSON object
has no waveforms.

An inverter of the open PDK SKY130 loads in 0.28 s. The first other value of a `.param` takes 0.17 s and later ones 0.06 s, a value of one device 1 ms.

## What is missing

- `.save` and `.print` add computed signals such as `@m1[gm]`, but they do not hide the others. That is what `signals` is for.
- Rows while they are computed, results that do not fit into memory, raw, CSV and Touchstone files, and the GPU. The program
  [has them](../guide/command-line.md).
- Random variants with the seed of `--monte-carlo`. NumPy makes them, as above, or random functions in a netlist with [`verify`](#limits-and-yield).
- A way to make circuits from Python objects. Write the text, for example with an f-string.

Everything in the package has a docstring, as in `help(ohmic.Circuit)`, and types for editors and type checkers.
