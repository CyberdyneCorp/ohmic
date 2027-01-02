# Command line

| Command | What it does |
| --- | --- |
| `ohmic run <deck>` | Runs the [script](scripts.md) and the analyses in the netlist, at every point of `.step`, and of [`sweep` and `.alter`](analyses.md#tables-and-sweeps-of-hspice) |
| `ohmic check <deck>` | Reports errors and warnings without simulating. Of an [IBIS file](ibis.md) (`.ibs`) it also lists the pins, the pairs and the models |
| `ohmic netlist <schematic>` | Writes the netlist of a [schematic of KiCad](schematics.md#kicad), or with `--nets` its nets and their pins. `-o FILE` names the file |
| `ohmic sweep <deck>` | Runs over parameter values, corners or random variations |
| `ohmic verify <specification>` | Checks [limits over corners, values and random samples](specifications.md), and tells the yield |
| `ohmic optimize <specification>` | [Finds values of parts](optimization.md) that keep the limits of a specification |
| `ohmic rank <specification>` | Tells [which part matters most](what-if.md#which-part-matters-most) for the limits of a specification |
| `ohmic faults <specification>` | Lets [one part fail after the other](what-if.md#what-if-a-part-fails), and tells what that breaks |
| `ohmic characterize <file>` | Simulates [logic cells](characterization.md) and writes a Liberty file |
| `ohmic lvs <layout> <schematic>` | Compares a layout in GDSII or OASIS, or the netlist of one, with its [schematic](lvs.md) |
| `ohmic extract <layout>` | Finds the devices and wires in a [layout in GDSII or OASIS](lvs.md#layouts) and writes their netlist |
| `ohmic compare-lib <new> <reference>` | Compares two Liberty files [table by table](characterization.md#options) |
| `ohmic tui [deck]` | Writes and simulates a netlist in the [terminal interface](terminal-interface.md). Without a deck, or if there is no such file, it starts a new one |
| `ohmic plot <raw file>` | Opens a raw file of Ohmic or ngspice in the interface |
| `ohmic serve` | Answers simulation requests over HTTP; see [Simulation server](server.md) |
| `ohmic version` | Prints the version |

`ohmic <command> --help` lists every option. `run`, `check`, `sweep`, `verify`, `optimize`, `rank` and `faults` read standard input when the
file is `-`. `run`, `check` and `sweep` also take a schematic of KiCad, `board.kicad_sch`. Numbers take SPICE suffixes, such as `4.7k`.

## Options of `run` and `sweep`

| Option | Meaning |
| --- | --- |
| `-a`, `--analysis tran,ac` | Run only these analyses. `op` works for any netlist |
| `-o`, `--output FILE` | Write results to a file |
| `-f`, `--format FORMAT` | `table`, `csv`, `raw`, `raw-ascii`, `touchstone` or `vcd`. The default follows the extension of the file: `.csv`, `.raw`, `.txt`, `.vcd`, or `.s2p` with the number of ports; without a file it is `table` |
| `--bus BITS`, `--analog` | What a [VCD file](#value-change-dumps) shows besides the digital signals |
| `-j`, `--jobs N` | Threads for several points. 0, the default, uses every core |
| `--device DEVICE` | `cpu`, `gpu` or `auto`, the default; see [below](#operating-points-on-a-gpu) |
| `--json` | Print a summary as JSON in place of the text report |
| `-q`, `--quiet` | Hide warnings, notes and progress |
| `--strict` | Treat warnings as failures, and show them even with `--quiet` |

`run`, `check` and `sweep`, and also `verify`, `optimize`, `rank`, `faults` and `characterize`, take `-d`, `--dialect NAME`: the program that the netlist was written for, `ngspice`, `ngspice-hs`,
`hspice`, `pspice` or `ltspice`. In the terminal interface, write `.options dialect=NAME`. See
[dialects](dialects.md). They read the start file of ngspice, `.spiceinit`, in the folder of the netlist, or another one with `--spiceinit FILE`, as
[Schematics](schematics.md#design-kits) explains. So does `ohmic tui`, without these options. There, in the names of [compiled models](verilog-a.md#compiled-models), and in `.include` and `.lib`, `$NAME` and `${NAME}` stand for variables of the environment.

`--add STATEMENT` adds a line to the netlist, such as `--add ".tran 1u 10m"`, for one that lacks it. Give it once for each line.

`run` and `check` also take `-p`, `--param NAME=VALUE`, which replaces a top-level `.param`. A
`.step` over that parameter is then left out. The name `temper` stands for the circuit temperature in
degrees Celsius, here and in the options of `sweep`. `run` also takes `--no-script` and `--allow-shell`, and with `sweep` `--allow-write`, which
[Scripts](scripts.md) explains.

Threads speed up sweeps, `.hb` and `.pss` in large circuits, and circuits in which at least 200 transistors of BSIM or HiSIM are at work. Otherwise a single point
runs on one thread. Results are the same, bit by bit, for any number of threads.

## Sweeps

```text
ohmic sweep examples/divider.cir --param r2=1k:5k:1k
ohmic sweep examples/divider.cir --param r2=1k,2k --param r1=1k,2k,3k
ohmic sweep examples/divider.cir --corner slow:r1=2.2k,r2=900 --corner fast:r1=1.8k,r2=1.1k
ohmic sweep examples/monte_carlo_filter.cir --monte-carlo 500 --vary r=gauss:1% --vary c=gauss:2%
```

- A range is `start:stop:step`. A list is separated by commas.
- Different options multiply: every corner runs every combination of values. Random runs vary
  fastest, then `--param` in the order given, then `.step`, then corners.
- A `.step` in the netlist for a parameter that an option names is replaced by the option.
- `--vary` takes `gauss:WIDTH`, where the width is the standard deviation, or `uniform:WIDTH`, where
  it is the largest distance from the nominal value. A width in `%` is relative to the nominal value.
- `--seed N` chooses the random values. The default is 1. Run number *k* depends only on the seed,
  *k* and the `--vary` options, so more runs keep the earlier ones.
- Every device that uses a parameter gets the same random value. Give devices that vary
  independently a parameter each.
- A Gaussian spread has no limits. A wide one can make a resistance negative.
- A sweep has at most 1,000,000 points.
- To compare the results with limits, write a [specification](specifications.md).

The text report has one line for each point, with the operating point, noise totals, measurements
and the distortion from `.four`, and for random runs a table of statistics.

## Operating points on a GPU

```text
ohmic sweep amplifier.cir --monte-carlo 10000 --vary r=gauss:1% --analysis op --device gpu
```

`--device gpu` solves the linear systems of many operating points at once on a GPU, through Vulkan or
Metal. The CPU evaluates the circuit elements and checks every result, and solves again the points that fail.
A note tells how many each device has solved. A script runs on the CPU; with `--device cpu` or `auto`
a note says so.

- It is an error, with exit code 2, if there is no GPU, if an analysis other than `op` is selected, if the
  netlist has a script (use `--no-script`), or if the circuit has digital parts, `.nodeset`,
  transistors that heat themselves or more than 64 equations.
- `auto` uses the CPU for now, as no benchmark has shown yet where a GPU is faster.
- Ctrl+C keeps the results so far, but can lose the last 4,096 points, which are solved together. On
  the CPU it loses only the few points in progress.
- Results agree with those of the CPU within the tolerances of `.options`, not in every digit.

[GPU batches](../gpu.md) explains the method and lists the tested GPUs.

## Output

Results go to standard output and messages to standard error. A progress line appears only when
standard error is a terminal. Colour is used only there too, and not when `NO_COLOR` is set.

- **Table**: operating points in full. Of other analyses the smallest, largest and last value of
  each column, as magnitudes for AC. Numbers are rounded to six digits.
- **CSV**: every number in full. Complex values become two columns, `re(...)` and `im(...)`. A blank
  line separates tables. In a sweep, columns for the point and the values it changes come first, and points
  with the same columns share one header; choose one analysis with `-a` to get a single table.
- **Raw**: the format of ngspice. Each table is a plot. In a sweep its title names the point.
- **VCD**: the digital signals of one transient analysis; see [below](#value-change-dumps).

`.save`, `.print` and `.plot` choose the columns. With `-o` the text report is still printed. An
output file is replaced without asking. But it is an error, with exit code 2 and before anything is written, if it is a file that the program has read: the netlist, a specification or a drawing,
and everything that they name, such as models, modules in Verilog and the contents of a memory. Links to such a file count as the file, on Windows only symbolic ones. This holds for every command with `-o`.

`ohmic run -o` writes CSV and raw files while the analysis runs, so a long one needs little memory. In memory stay only the columns
that `.meas` and `.four` read. Whole tables are kept for VCD and Touchstone files, for the points of `.step` and `ohmic sweep`, on a GPU, in scripts, and if the
output is not an ordinary file, such as a pipe. The number of points at the head of a raw file is 0 until the analysis ends.

The JSON object has the members `deck`, `title`, `diagnostics`, `warnings`, `status` and `points`. `status` is
`ok`, `failed`, `invalid` or `interrupted`. When the netlist is invalid, `title` is left out and `points` is
empty. `diagnostics` are about the netlist, `warnings` about the results: each has a `message`, a `severity` and the first `point`
and `analysis` that gave it. The severity is `error` for a failed test of a module in SystemVerilog, and otherwise `warning`. Like the text on standard error it appears once, however many points share it. Each point has its `parameters` (with stepped elements), `corner` and `error`, and for each analysis the
`device` that solved it, the `tables`, the `values` of single-point results, the `measurements` and the `fourier` results of `.four`. A number that is infinite or undefined is
`null`.

### Value change dumps

Waveform viewers such as GTKWave open a value change dump (VCD). It has the digital signals of `.tran`:

```text
ohmic run examples/sar_converter.cir -o sar.vcd
ohmic run examples/sar_converter.cir -o sar.vcd --analog --bus both=above,sample
```

- Every change is at its own time, and subcircuits are scopes. Time counts in femtoseconds, in simulations beyond 2.5 hours
  in ten of them, and so on. A second change of a bit within one count moves to the next, so none is lost.
- Numbers of [digital nodes](mixed-signal.md) are real numbers. Differences below 1e-12 of the largest one are rounding and left out.
- Levels are `0`, `1`, `x` for unknown, and `z` while nothing drives the node.
- Vectors at the pins of [Verilog modules](verilog.md) are vectors. `--bus d[7:0]` makes one of the nodes `d7` to `d0`, and
  `--bus sum=c,s1,s0` of any nodes, the highest bit first. Give the option once for each bus.
- Analog nodes in a bus count as 1 above the middle between the lowest and the highest voltage of all of them, or above the
  voltage after `@`, as in `d[7:0]@1.2`. If they differ by less than a tenth, 0 V counts too.
- `--analog` adds voltages and currents as real numbers with a value for each time step; `.save` chooses among them.
  A saved difference such as `v(a,b)` is not in the file, and a warning says so.
- A file holds one `.tran` at one point. Without digital signals, `--bus` or `--analog` there is an error before the simulation.

A module can write its own file with [`$dumpvars`](verilog.md#files-with-the-signals-of-a-module), and a script with
[`eprvcd`](scripts.md#commands). [`d_source`](mixed-signal.md#digital-models) plays such a file into another circuit.

### Who may write files

`-o` writes one file with the name that you give. A netlist can write others: a script with `write`, `wrdata`, `eprvcd`,
`print > file` and the like, and a Verilog module with `$dumpfile`. They reach
only the folder of the netlist and those inside it, or the present directory for a netlist from standard input. Links that lead out of it do not
help, and a file of the netlist itself is never written.

- `--allow-write`, for `run` and `sweep`, lets them name any path that you may write to.
- `ohmic run --no-script` lets them write nothing. That is the choice for a netlist that you do not trust: in its own folder it could still
  replace other files of yours.

Names in a script and of modules count from the directory in which you start `ohmic`, and not from the netlist. `ohmic run sub/a.cir` with `write out.raw`
is therefore an error that names `--allow-write`; write `sub/out.raw`, use `cd` in the script, or start `ohmic` in `sub`. A script goes on after such an error, and the exit
code is 1.

`ohmic sweep` runs no scripts, but the first point writes the files of its modules. Reading is not restricted: `.include`, `.lib` and `.hdl` find every file that you may read.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | An analysis or a command of a script failed, a [test bench](systemverilog.md#assertions-and-messages) found an error, results could not be written, or `--strict` met a warning while running |
| 2 | Wrong options, an output file that cannot be opened, or errors in the netlist (with `--strict` also warnings) |
| 3 | `ohmic run`: a device uses more of a [rating](losses.md#ratings) than `.ratings` allows. `ohmic verify`: a [limit](specifications.md#options-of-the-command) is missed, or it is not clear whether the yield is high enough. `ohmic optimize`: no values were found that keep [every limit](optimization.md#options-of-the-command). `ohmic rank` and `ohmic faults`: a limit does not hold, for `faults` also [with a fault](what-if.md#options-of-the-commands). `ohmic compare-lib`: the files differ. `ohmic lvs`: the layout is not the circuit of the [schematic](lvs.md) |
| 130 | Interrupted |

`quit` in a script can set any other code.

When one analysis or one point of a sweep fails, the others still run and the code is 1. Rows
computed before a failure are kept in the output. Ctrl+C stops the
simulation and keeps the rows computed so far; a second Ctrl+C ends the program at once. That, and a disk that gets full, can leave a raw file
with rows but 0 points at its head.
