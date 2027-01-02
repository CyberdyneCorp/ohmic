# Scripts

A netlist can carry a script between `.control` and `.endc`, in the command language of ngspice.
`ohmic run` runs it. `examples/script_load_sweep.cir` is a complete example, and `examples/script_tuning.cir` one with an oscillator.

```spice deck
Loop over two resistors
V1 in  0   dc 1
R1 in  out 1k
R2 out 0   1k
.control
foreach value 1k 3k
  alter r2 = $value
  op
  echo r2 = $value gives $&v(out) V
end
.endc
.end
```

## What runs, and when

The rules are those of `ngspice -b`:

1. All `.control` blocks run first, one after the other.
2. `quit` ends the program at once, and `quit 3` with exit code 3. The analyses of the netlist do not run.
3. Otherwise the analyses of the netlist (`.tran` and so on) run if it asks for their results with
   `.print`, `.plot`, `.meas` or `.op`, or if you pass `--analysis`, `--output`, `--json` or a data format.
   They run on the circuit as the script left it, with every `alter`, at every `.step` point.
   A `.step` of a parameter replaces the value that `alterparam` gave it.
4. If neither the script nor the netlist simulates anything, that is an error.

The object of `--json` describes these analyses of the netlist, and not those of the script. With `--json` and no analysis in
the netlist there is an error and no object; the warnings of the script are on standard error.

`run` inside a script performs the analyses of the netlist once: `.step` does not repeat a script. A command that fails is reported with its
line and the script goes on. The exit code is then 1, unless `quit` gives another; ngspice returns 0.

| Option | Meaning |
| --- | --- |
| `--no-script` | Leave the script out, and let nothing in the netlist write a file: `$dumpfile` of a Verilog module becomes a warning |
| `--allow-write` | Let the script and the modules write files outside the folder of the netlist. Without it that is [an error](command-line.md#who-may-write-files) |
| `--allow-shell` | Let `shell` and `system` start other programs. Without it they are errors |

`ohmic check` finds `if` and loops without `end`. `ohmic sweep` does not run scripts and says so.
The [terminal interface](terminal-interface.md#scripts) runs them, without other programs.
When results go to standard output as data, the text of the script goes to standard error.

## Commands

| Subject | Commands |
| --- | --- |
| Analyses | `op`, `dc`, `ac`, `tran`, `noise`, `tf`, `sens`, `pz`, `sp`, `disto`, `stb`, `pss`, `hb`, `pnoise`, `pac`, `pxf`, `loadpull`, `env` with the arguments of the dot statement; `run` |
| Circuit | `alter r1 = 2k`, `alter v1 dc = 3`, `alter t1 z0 = 60`, `alter k1 = 0.9`, `alter @v1[pulse] = [ 0 5 0 1n 1n 5u 10u ]`, `altermod dm is = 1e-15`, `altermod dm dn file = more.txt` (all numbers from the cards of these names in a file, whose first line is a title), `altermod r2 r = 2k` (the model of a device; the level and a parameter without effect on the model are errors), `alter v1 dc 3 ac 1` without equal signs for several parameters at once, `alterparam x = 2` and `alterparam sub x = 2` for a parameter of a subcircuit (need `reset`), `reset` (takes back `alter`, `altermod` and `option`), `option reltol = 1e-5`, `listing` |
| Devices | `show` lists quantities of devices at the last point, `show r1 m : gm id , #nm` those of `r1`, of all MOSFETs and of those with the model `nm`; after the colon stand names, `all`, or `+` for the usual ones and more. `showmod` does the same with the parameters that the netlist gives to models. `devhelp` lists the kinds of devices, `devhelp mosfet` what `show` knows of one, with `-csv` for a spreadsheet. `inventory` counts the devices |
| Several circuits | `source file` and `circbyline line` add one, `setcirc` lists them and `setcirc 2` chooses one, `remcirc` removes the current one, `mc_source` builds it once more |
| Blocks | `if` `else` `end`, `begin` `end` (always runs), `while`, `dowhile`, `repeat 5`, `foreach name a b c`, `break`, `continue`, `label name`, `goto name` |
| Pauses | `stop`, `resume`, `step 5`, `status`, `delete 1`, `trace v(out)`, `snsave file`, `snload netlist file`; see [below](#stopping-a-transient-analysis) |
| Variables | `set`, `unset` (`unset *` for all), `setseed`, `echo` (`-n` stays on the line), `alias name command` and `unalias name` (`unalias *` for all) |
| Texts | `strcmp x a b`, `strstr x text part` (the place of the part, or -1), `strslice x text start length`, `shift list 2` |
| Vectors | `let`, `unlet` (`unlet all` for all but the scale), `diff tran1 tran2 out` (where two plots differ; `diff_abstol`, `diff_vntol` and `diff_reltol` are the limits), `remzerovec` (removes vectors without values), `print`, `print line`, `print col`, `display`, `compose` (`start= stop=` with `step=`, `lin=`, `log=`, `dec=` or `oct=`, or one end with `step=` and `lin=`; `gauss= mean= sd=`; `unif= mean= span=`), `reshape`, `transpose`, `setscale`, `settype` |
| Functions | `define f(a,b) a+b`, `undefine` |
| Plots | `setplot`, `destroy`, `linearize` (`np=1000` for that many points, `np=auto2n` for a power of two; before or after the vectors), `fft`, `spec 0 1meg 10k v(out)` (the spectrum at the frequencies from start to stop with this step), `psd 5 v(out)` (the power density in V²/Hz, smoothed over 5 frequencies; it prints the total, too), `cutout` (the transient between the vectors `cut-tstart` and `cut-tstop`) |
| Measurements | `meas` with the arguments of `.meas` (`meas sp` measures the spectra of `fft`, `pss` and `hb`; expressions as in `print` work without quotes), `fourier 1k v(out)` |
| Digital nodes | `eprint a b`: their levels after every change; `edisplay`: how often each one changes; `eprvcd a b > file.vcd`: for waveform viewers. Analog nodes in it have a value at every change of a digital one, or with `-a` at every time step. `-t 1p` sets the time unit, in which only the last value counts; without it a femtosecond. After `linearize`, `fft` and the like they show the analysis itself |
| Files | `wrs2p file`: the vectors `s_1_1` to `s_2_2` as a Touchstone file; `write`, `wrdata`, `wrnodev file` (the node voltages as `.ic` statements), `load`, `cd`, `getcwd`; `print` and `echo` take `> file` and `>> file` |
| End | `quit`, `exit` |

`plot`, `gnuplot`, `hardcopy` and similar commands draw nothing. They give a warning that points to
`ohmic tui`. `esave` and `optran` have no effect and say so. Other commands of ngspice, such as
`iprint`, are errors that name the command. The [list of the manual](../ngspice-manual.md) has them all.

File names are relative to the directory in which you start `ohmic`, or to the one chosen with `cd`.
Files are written only in the folder of the netlist and those inside it, unless you pass `--allow-write`. Existing files are replaced, but never
a file that the netlist or the script has read, such as a model or the results that `load` takes. Files that the script wrote itself may change again, as for a circuit in a loop. After `set noclobber`, `>` and `>>` leave them alone, too; `write`, `wrdata` and `wrnodev` still replace them, as
in ngspice. `source` looks for a file
in the folders of the list `sourcepath`, too.

`set ngbehavior=ps`, `lt` or `hs`, also with an `a` behind it or `ki` before it, sets the [dialect](dialects.md) of the netlists that
`source` and `circbyline` load after it. The netlist that has the script keeps its own.

`goto` finds labels in the block it is in and in the blocks around that, before or after it.

`circbyline` takes a netlist line by line, with the values of variables in it. The first line is the title, and
`.end` completes the circuit. The newest circuit has the number 1, as in the list of `setcirc`.

`pre_osdi file.osdi` and `osdi file.osdi` load no compiled model: Ohmic reads [its Verilog-A source](verilog-a.md#compiled-models) in its place. That happens before the script runs, so the order of the commands does not
matter. They also count for the netlists that `source` loads after them.

## Stopping a transient analysis

`stop when time = 1m` and `stop when v(out) > 2` make the next `tran` or `run` pause there, and `stop after 500` after so many
points. Several conditions with `when` in one `stop` hold together. `resume` goes on, with whatever `alter` and `altermod` have changed in the
meantime, and `step 5` goes on for five points. The results go into the same plot. `status` lists the conditions and what `save` has
chosen, and `delete 1` removes one of them.

`snsave run.snap` writes the analysis that waits into a file, and `snload circuit.cir run.snap` in another script, perhaps on another day, reads the
netlist and the file, so that `resume` goes on. The rest is the same, bit by bit, as if the first script had gone on; the points before are not in the file. Leave
the statement `.tran` in the netlist, and the script that pauses in a file of its own with `.include circuit.cir`. The first line of
`circuit.cir` is its title for `snload`, but a statement for `.include`, so begin it with `*`.
The circuit, its options and all its values have to be the same as before; otherwise `snload` is an error. For the same reason `snsave` is one after `alter`: write
the new value into the netlist. The file is not that of ngspice, and a later version of
Ohmic whose devices compute anything differently does not read it. A circuit whose devices remember more than their last state is an error of `snsave`: digital parts
and Verilog, transmission lines, code models that remember something, and Verilog-A models that wait for events, delay, keep variables or write texts.

`trace v(out)` prints the result at every point of the analyses that follow, after each has ended or paused, until `delete` removes it.

```spice deck
A load that a script switches on
V1 in  0   dc 5
R1 in  out 100
C1 out 0   1u
R2 out 0   1meg
.control
stop when time = 1m
tran 1u 2m
alter r2 = 100
resume
meas tran before find v(out) at=0.9m
meas tran after find v(out) at=2m
.endc
.end
```

A new analysis, `reset` or another circuit ends the paused one.

## Random circuits

For the share of random circuits that keep some limits, a [specification](specifications.md#yield) needs no script.

`reset` and `mc_source` give the [random functions](netlist.md#random-values) of the netlist new values, and so does
`source`. After `setseed 5` the values start again from that seed, at the next of these commands. With
`.options seed=5` in the netlist they are always the same.

```spice deck
How far a divider is off
V1 in  0   dc 1
R1 in  out {agauss(1k, 50, 3)}
R2 out 0   {agauss(1k, 50, 3)}
.control
let runs = 20
let const.level = vector(runs)
let const.run = 0
repeat $&runs
  op
  let const.level[run] = v(out)
  reset
  let const.run = run + 1
end
echo between $&vecmin(level) and $&vecmax(level) V
.endc
.end
```

`mc_source` does the same as `reset`, but keeps the old circuit until `remcirc` removes it. Both use the files of the netlist and the models in Verilog-A as they were at first, as ngspice does; `source` reads them again. Data, such as the file of a `d_source`, are read each time.
So a loop with the models of a PDK does not read them each time, but keeps what they say in memory. For SKY130 a round with `reset` and `op` takes 0.05 s. Each different analysis of the loop takes 100 MB more, for up to five of them; with more the models are read again each time.

## Variables and vectors

A warning about results, such as [voltages that nothing decides](accuracy.md#parts-without-a-path-to-ground), is
shown once in a script, however many analyses give it.

`$sim_status` is 1 after an analysis that failed, and otherwise 0. `$name` is the value of a variable made by `set`. `$name[2]` is one word of a list, `$#name` their
number, and `$?name` is 1 if the variable exists. `$&name` is the value of a vector or an
expression: `$&v(out)`, `$&vecmax(v(out))`. Of complex values it is the real part. `{$name}` separates a name from the text after it.
Variables that ngspice reads work too, among them `numdgt`, `csnumprec`, `width`, `height`,
`inputdir` (the folder of the netlist), `measureprec`, `nosort`, `rawfile`, `units=degrees`, `filetype=ascii`, `wr_singlescale`, `wr_vecnames`, `wr_onespace` (one space between columns), `specwindow`, `specwindoworder` (2 to 8, for `gaussian`) and `nfreqs`.
`set measoutfile=name` makes `ohmic run` write the results of `.meas` in the netlist also to a file, one line each. `enable_noisy_r` gives
[resistors with expressions](netlist.md) their noise, and `notrnoise` takes that of `trnoise` away, both from the next analysis on.
`rusage` shows the time, `rusage all` also the steps, iterations, equations, temperatures and memory. `deftype v apples ap` makes a type that `settype` can give.
Those that change something in ngspice and nothing here give a warning. After `set sqrnoise`, `noise` gives V²/Hz and V² in place of V/√Hz and V.

Every analysis makes a plot, named `tran1`, `ac2` and so on, with the vectors of its results. Names
refer to the current plot, which is the newest one unless `setplot` chooses another.
After `pss` and `hb`, which make several plots, the current one is that with the harmonics. For `pss`, the waveforms are in the
plot before it and the [quality](analyses.md#shooting) in the one after it: `pss1`, `pss2` and `pss3`. For `hb`, the waveforms
(only for one tone) and the errors follow. `pnoise` leaves the plot with the densities, and that with its
[single values](analyses.md#noise-around-a-steady-state) follows. `stb` leaves that with the loop gain, and its margins follow. `loadpull` leaves that with the points, and the best ones follow.
`pac` and `pxf` leave that with the products asked for; those of all products and the single values follow.
`env` leaves that with the envelopes; those of all harmonics, the spectrum and the single values follow.
`tran1.v(out)` names a vector in any plot. The plot `const` keeps values such as `pi` across analyses:
`let const.best = 3`. `.csparam name = value` in the netlist puts a value there.

`@r1[resistance]` or `@m1[gm]` gives a quantity of a device at the last point of the last analysis.
After `save all @m1[gm]` it has a value at every point, also in sweeps of a source or the temperature.
`.save @m1[gm]` in the netlist does the same. In `ac`, `noise` and `disto` it is the value at the operating point. `@v1[pulse]` gives the numbers of a waveform, and `@nm[vto]` those that
the netlist gives to a model.

`save i(r1)` keeps the current through any element, also `i(x1.r1)`, for the analyses that follow; an element that does not exist gives a warning, and so does a node at the end of the script. Without it, the results have
only the currents of voltage sources, inductors and what the netlist saves with `.save i(r1)`. An analysis that waits goes on with the currents that it began with, and `snload` needs
the same `save i(...)` before it as the script that wrote the file.

## Expressions

- Operators, tightest first: `^`; unary `-` and `~`; `*` `/` `%`; `+` `-`; comparisons `=` `<>` `<` `<=` `>` `>=`;
  `&`; `|`; `a ? b : c`. `(1,2)` is a complex number, `v[3]` one value and `v[2,5]` a range.
- Functions of each value: `abs mag ph cph db re im conj j sqrt exp ln log log10 sin cos tan sinh cosh tanh atan atanh
  floor ceil nint pos unwrap`. `log` is the natural logarithm.
- Functions of the whole vector: `length mean stddev norm avg vecmin vecmax vecd m3avg sortorder deriv integ
  interpolate group_delay mtimeavg fft ifft`. `ifft(fft(x))` gives `x` back as long as the plot of `x` is the current one.
  `fft` of a complex vector has the negative frequencies after the positive ones. `mtimeavg` is the mean over the time
  `set mtimeavgwindow=` around each point, or a twentieth of the results.
- New vectors: `vector(n) unitvec(n) cvector(n) rnd sunif sgauss exponential poisson`.
- `vm(x) vp(x) vdb(x) vr(x) vi(x)` as in `.print`, also with two nodes, and `vg(x)` for the group delay.
