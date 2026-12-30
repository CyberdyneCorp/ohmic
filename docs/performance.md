# Performance

How fast Ohmic is beside ngspice and RustSpice (the simulator inside RustEDA), where it loses, and
what is left to do. Repeat the study with `just bench-compare`; the programs that are present take part.

## In short

- **Against ngspice:** Ohmic uses less CPU time than the better of its two solvers on 12 of 18
  circuits, about the same on 1 and more on 5. It wins most on large linear networks and long linear
  transients. It loses on op-amp AC (1.6 times the time), the adder, the op-amp transient and the
  Colpitts oscillator (1.2 times each) and the inverter chain (1.17 times).
- **Against RustSpice:** Ohmic uses less on 9 circuits, the same on 1 and more on 8. RustSpice is 1.1 to 1.7
  times faster on linear circuits, the rectifier and the DC sweep. Ohmic is 1.7 to 2 times faster on MOS
  circuits at default tolerances, and 2 to 3.5 times faster on AC sweeps.
- **At equal accuracy** RustSpice is ahead on the inverter chain and the ring oscillator:
  see [Time to a given error](#time-to-a-given-error).
- **Memory:** Ohmic keeps whole results in memory and needs up to 2.6 times as much as the others.

## Method

- **Programs:** Ohmic; ngspice 47+ (cmake release build, `-O3`, gcc 13.3, KLU and OpenMP on);
  RustSpice 0.1.0, commit c4bbb8b (its release profile: optimisation level 3, thin link-time
  optimisation; rustc 1.100.0). ngspice runs with its default solver, Sparse, and with
  `.options klu`. OpenMP only serves its BSIM models, which have [their own section](#bsim-transistors).
- **Circuits:** 18 decks of our own in `tools/bench_circuits.py`. All programs get the same text.
  MOS transistors are level 1 without `tox`, so that differences between gate charge models play no part.
- **Tolerances:** the defaults, `reltol=1e-3`. RustSpice ignores `.options reltol`; its values are
  built in. All programs start their own process, read the deck and write a binary raw file of all signals.
- **Time:** user and system CPU time on one thread, the median of 5 runs. The programs take turns, so
  that a disturbance hits all of them. "Spread" is the largest minus the smallest time, over the median.
- **Error:** the root mean square difference of one signal from a reference, over the range of the
  signal; for oscillators, the relative error of the period. The reference is ngspice with `reltol=1e-6`
  (1e-5 for the rectifier) and a tenth of the output step. Ohmic's own run with those settings agrees
  with it to 4e-5 or better.
- **Machine:** 4 cores of a shared virtual machine, load average 1.0 to 1.9 during these runs. Compare
  the numbers with each other, not with those of another machine.

RustSpice writes only the points of the output step, the others every step they take. Between points
the comparison draws a straight line, which limits how small the error of a coarse output can get.

## One thread, default tolerances

CPU time in milliseconds; the fastest is bold.

| Circuit | Analysis | Ohmic | ngspice | ngspice, KLU | RustSpice |
| --- | --- | ---: | ---: | ---: | ---: |
| RC ladder, 1000 stages | transient | 71 | 175 | 203 | **44** |
| RLC line, 200 stages | transient | 73 | 122 | 146 | **48** |
| RC grid, 40 × 40 | transient | 104 | 2883 | 625 | **62** |
| Resistor grid, 100 × 100 | operating point | 147 | 4893 | 207 | **107** |
| Diode grid, 30 × 30 | transient | **348** | 1203 | 483 | 373 |
| Inverter chain, 100 | transient | 266 | **228** | 234 | 461 |
| Ring oscillator, 31 | transient | 186 | see below | **179** | 384 |
| 8-bit adder, 224 transistors | transient | 376 | **310** | 313 | 642 |
| Bipolar op-amp | transient | 53 | **44** | 49 | 53 |
| Common emitter | transient, 50,000 points | **95** | 131 | 150 | 102 |
| Bridge rectifier | transient, 50,000 points | 134 | 142 | 162 | **116** |
| Colpitts oscillator | transient, 56,000 points | 247 | **206** | 240 | 272 |
| RC low-pass | transient, 200,000 points | 65 | 279 | 319 | **58** |
| RLC with pulses | transient, 100,000 points | 47 | 219 | 249 | **40** |
| Bipolar op-amp | DC, 20,001 points | 130 | 154 | 179 | **115** |
| Bipolar op-amp | AC, 16,001 points | 86 | **56** | 84 | 175 |
| RC grid, 20 × 20 | AC, 301 points | **40** | 67 | 45 | 140 |
| Bipolar op-amp | noise, 4,001 points | **30** | 38 | 46 | 53 |

ngspice with Sparse needs 26 seconds for the ring oscillator: its gmin and source stepping fail before
it finds an operating point.

Error and peak memory of the same runs. ngspice is shown with KLU; Sparse gives the same errors to two digits
except on the Colpitts oscillator (4.4e-3) and the rectifier (2.2e-6).

| Circuit | Error: Ohmic | ngspice | RustSpice | MiB: Ohmic | ngspice | RustSpice |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| RC ladder | 1.8e-5 | 1.8e-5 | 1.9e-5 | 20 | 11 | 10 |
| RLC line | 6.9e-3 | 6.9e-3 | 4.8e-3 | 19 | 9 | 9 |
| RC grid | 4.3e-5 | 4.3e-5 | 1.6e-4 | 23 | 14 | 18 |
| Resistor grid | 4.0e-13 | reference | 2.3e-12 | 54 | 49 | 32 |
| Diode grid | 1.8e-4 | 5.6e-4 | 1.6e-4 | 23 | 17 | 12 |
| Inverter chain | 3.8e-2 | 4.3e-2 | 3.7e-3 | 10 | 10 | 9 |
| Ring oscillator | 5.6e-3 | 5.6e-3 | 4.3e-4 | 10 | 9 | 8 |
| 8-bit adder | 5.0e-3 | 5.9e-3 | 2.0e-3 | 12 | 10 | 9 |
| Op-amp, transient | 3.6e-5 | 3.6e-5 | 5.0e-6 | 10 | 9 | 8 |
| Common emitter | 1.4e-5 | 4.3e-4 | 5.0e-6 | 13 | 8 | 8 |
| Bridge rectifier | 2.2e-6 | 3.3e-6 | 2.3e-6 | 12 | 9 | 8 |
| Colpitts oscillator | 1.1e-3 | 4.3e-3 | 1.1e-3 | 13 | 9 | 8 |
| RC low-pass | 1.3e-6 | 1.3e-6 | 6.1e-7 | 16 | 9 | 10 |
| RLC with pulses | 5.8e-5 | 5.8e-5 | 6.4e-5 | 15 | 9 | 8 |
| Op-amp, DC | 1.1e-9 | 1.3e-12 | 5.3e-9 | 18 | 9 | 16 |
| Op-amp, AC | 1.3e-7 | 4.6e-9 | 1.5e-4 | 22 | 9 | 26 |
| RC grid, AC | 1.3e-13 | reference | 8.2e-14 | 12 | 10 | 13 |
| Op-amp, noise | 1.1e-7 | 2.6e-9 | 8.6e-5 | 8 | 9 | 8 |

The spread was 12 % or less for Ohmic. The largest were 35 % (ngspice with Sparse on the resistor
grid) and 13 % (ngspice with KLU on the RC ladder).

## Time to a given error

With default tolerances RustSpice is more accurate on MOS circuits, because its step control is
stricter. Here Ohmic and ngspice (KLU) run with smaller `reltol`, and RustSpice, which has no such
setting, with a smaller step limit; Ohmic with that limit is shown beside it. Each cell is
CPU time and error, the median of 3 runs.

| Circuit | Ohmic 1e-4 | ngspice 1e-4 | Ohmic 1e-5 | ngspice 1e-5 | RustSpice | Ohmic, step / 4 | RustSpice, step / 4 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Diode grid | 449 ms, 1.2e-4 | 574 ms, 2.3e-4 | 661 ms, 5.2e-5 | 819 ms, 1.0e-4 | 373 ms, 1.6e-4 | 901 ms, 1.1e-5 | 981 ms, 1.3e-4 |
| Inverter chain | 656 ms, 3.0e-3 | 466 ms, 6.0e-3 | 1116 ms, 6.5e-4 | 785 ms, 1.3e-3 | 461 ms, 3.7e-3 | 432 ms, 5.9e-3 | 582 ms, 3.8e-3 |
| Ring oscillator | 462 ms, 1.7e-3 | 385 ms, 2.3e-3 | 765 ms, 3.8e-4 | 677 ms, 5.0e-4 | 384 ms, 4.3e-4 | 508 ms, 3.4e-4 | 404 ms, 3.2e-4 |
| 8-bit adder | 656 ms, 7.3e-4 | 417 ms, 2.0e-3 | 1092 ms, 1.4e-4 | 702 ms, 4.1e-4 | 642 ms, 2.0e-3 | 1029 ms, 5.2e-4 | 1076 ms, 2.0e-3 |
| Common emitter | 117 ms, 5.4e-6 | 152 ms, 5.2e-6 | 126 ms, 5.4e-6 | 151 ms, 5.2e-6 | 102 ms, 5.0e-6 | 343 ms, 1.4e-5 | 355 ms, 5.0e-6 |
| Colpitts oscillator | 429 ms, 1.1e-3 | 448 ms, 1.6e-3 | 701 ms, 9.8e-4 | 728 ms, 1.1e-3 | 272 ms, 1.1e-3 | 590 ms, 5.8e-5 | 474 ms, 4.7e-5 |

- **Logic:** on the inverter chain RustSpice needs 461 ms for an error Ohmic reaches in about 650 ms. On
  the adder Ohmic gets a third of RustSpice's error in the same time. Beside ngspice, Ohmic takes more
  steps for the same `reltol` and has about half the error or less, for 1.4 to 1.6 times the time.
- **Ring oscillator:** RustSpice needs half of Ohmic's time for the same error.
- **Colpitts oscillator:** Ohmic and RustSpice have the same error at the same step limit. RustSpice
  spends less on each additional step.

## The period of oscillators

Smaller tolerances hardly improve the period of the Colpitts oscillator; a smaller step does. The output
step decides, because it limits the time step. Relative error of the period and CPU time by step limit:

| Step limit | Ring, Ohmic | Ring, RustSpice | Colpitts, Ohmic | Colpitts, RustSpice |
| --- | --- | --- | --- | --- |
| output step | 5.6e-3, 184 ms | 4.3e-4, 386 ms | 1.1e-3, 245 ms | 1.1e-3, 268 ms |
| / 2 | 1.4e-3, 286 ms | 4.3e-4, 411 ms | 2.5e-4, 386 ms | 2.6e-4, 363 ms |
| / 3 | 6.1e-4, 412 ms | 3.5e-4, 414 ms | 1.1e-4, 515 ms | 1.0e-4, 447 ms |
| / 4 | 3.4e-4, 542 ms | 3.2e-4, 434 ms | 5.8e-5, 643 ms | 4.7e-5, 507 ms |

Ohmic's error falls with the square of the step, as the trapezoidal rule predicts. On the Colpitts
oscillator RustSpice behaves the same, so its integration is no better there. On the ring its time and error
hardly depend on the limit, which suggests that its step control already takes smaller steps by itself.

Doing the same by default would take more steps than ngspice and move results away from it, so the default
stays. Two settings get a better period:

- **A smaller `max_step`** is the reliable one. Half the step gives a quarter of the error.
- **`.options method=gear maxord=4`** costs little: at the output step the error fell from 5.6e-3 to 8.8e-4
  on the ring and from 1.1e-3 to 4.1e-4 on the Colpitts oscillator. It does not fall steadily: on the ring,
  a step 1.2 times smaller gave 1.6e-3. Part of the gain at one step is therefore luck. Orders above 2 are
  also not stable for every lightly damped circuit, so check such results with the trapezoidal rule.

## BSIM transistors

These were measured apart from the rest, on another machine (Core i9-12900H, load average 4 to 5), against the released
ngspice 47 with Sparse. Both circuits are chains of inverters and both programs compute the same number of points.
The shortest wall-clock time of 7 runs:

| Circuit | Ohmic, 1 thread | ngspice, 1 thread | ngspice, 8 threads (its default) |
| --- | ---: | ---: | ---: |
| BSIM3, 2000 transistors, 1068 points | 2.63 s | 2.60 s | 1.29 s |
| BSIM4, 600 transistors, 2020 points | 1.67 s | 1.60 s | 0.95 s |
| The same with `capmod=1` | 1.37 s | 1.50 s | 0.86 s |

ngspice evaluates BSIM transistors on several threads. Ohmic runs one circuit on one thread, so ngspice needs half of
the time here. The medians are up to 20 % larger and show the same picture.

The other levels have only been measured on a busy machine (Core i9-12900H, load average about 20), so the numbers are good for a factor of
1.5 at best. Processor time of one thread for 50 inverters, or 50 stages with a resistor as load, and about 1020 points:

| Model | Ohmic | ngspice |
| --- | ---: | ---: |
| BSIM3 3.1 | 0.25 s | 0.16 s |
| BSIMSOI, level 58 | 1.2 s | 16 s |
| BSIMDD, level 56 | 0.8 s | 5.0 s |
| BSIMFD, level 55 | 0.6 s | 0.2 s |
| MESFET, level 2 | 0.14 s | 0.09 s |
| HFET, level 5 | 0.30 s | 0.15 s |
| HICUM Level 2 | 1.0 s | 1.2 s |

Why ngspice is so slow at levels 56 and 58 was not looked into; the number of its iterations is usual. It does not get through the chains with levels 4 and 57. Ohmic stops
at level 57, too, where [the body](guide/netlist.md#transistors-on-an-insulator) gets into strong forward bias.

## Not measured yet

`tools/bench_circuits.py` has four more circuits, for transistors of today and for logic. They run in both programs, but nobody has timed them on a
quiet machine:

| Circuit | Contents |
| --- | --- |
| `bsim4_chain_40` | 40 inverters of BSIM4, with the cards of `examples/bsim4_inverter.cir` |
| `psp103_chain_40` | The same with PSP103 in Verilog-A. ngspice needs it compiled by OpenVAF |
| `counters_50` | 50 ripple counters of 8 bits: nearly all of the work is events |
| `counter_ladder_8` | A counter that drives a ladder of resistors, so that digital and analog steps alternate |

To measure them:

1. Stop everything else, and check with `uptime` that the load average is below 0.5. Set the governor of the processor to `performance`.
2. Take a release build of ngspice 47, and put `psp103.va` and `psp103.osdi` below one folder.
3. Run the comparison, and keep the numbers with the name of the processor and the load that the first line prints:

```sh
cargo build --release --locked -p ohmic
python3 tools/bench_compare.py --more --models models --repeat 7 --limit 300 --json more.json
```

4. ngspice evaluates BSIM4 on several threads. Repeat it with `OMP_NUM_THREADS=1`, and compare `wall` as well as `cpu`.
5. Look at the column `spread`. Above 10 % the machine was not quiet.

RustSpice reads none of these circuits. Modules in Verilog are not among them, as ngspice needs those compiled by another program first.

## Parasitics of a layout

Chains of inverters of level 1, ten to a chain, whose wires are lines of 20 resistors with a capacitor at each node, and at about half of them one to the wire beside. `.tran 2p 0.5n`,
one run each on a shared machine with other work, but the median of three for the two larger netlists in Ohmic in full and in ngspice with KLU, wall time and peak memory of the whole program. ngspice 47 reads the same netlist. The row with SPEF has 1047, 10 640 and 106 593 parts, and ngspice cannot read that file.

| Resistors and capacitors | 971 | 9880 | 98 993 |
| --- | ---: | ---: | ---: |
| Ohmic | 0.03 s, 16 MB | 0.39 s, 46 MB | 6.5 s, 348 MB |
| of which loading (`ohmic check`) | < 0.01 s | 0.04 s | 0.44 s, 229 MB |
| Ohmic, `rcfreq=20g` | 0.02 s, 16 MB | 0.24 s, 38 MB | 3.4 s, 260 MB |
| Ohmic, `rcfreq=2g` | 0.01 s, 15 MB | 0.11 s, 35 MB | 1.4 s, 235 MB |
| Ohmic, the wires from SPEF | 0.04 s, 15 MB | 0.72 s, 39 MB | 11.6 s, 268 MB |
| ngspice, Sparse | 0.05 s, 12 MB | 1.2 s, 23 MB | 50 s, 138 MB |
| ngspice, KLU | 0.04 s, 12 MB | 0.56 s, 23 MB | 14.5 s, 141 MB |

`rcfreq=20g` leaves 49 % of the parts and `rcfreq=2g` 21 %, both with the usual bound of 5 %. The delay of five inverters is 107.900 ps in full,
107.909 ps with the first and 108.087 ps with the second: 0.01 % and 0.17 % more.

On the same netlist Ohmic is faster than ngspice with KLU at each size, about twice at the largest, but takes 2.5 times the memory there. Of 135 samples of the stack in the full run with 98 993 parts, 52 % are in the
factorisation of the matrix, 8 % in the solution with its factors, 20 % in the evaluation of devices and 4 % in loading. The operating point takes 23 % of the
time. The file in SPEF has 7600 resistors more, of 1 milliohm between each wire and its pins. Beside the others, of 2 to 40 ohm, they make some
factorisations go on in extended precision, which takes 7 % of that run, and new orders of the pivots another part.

The next round can gain most in the factorisation: elimination of the capacitors and resistors before the matrix does, which `rcfreq` shows to be worth a
factor of 2 to 5, and a factorisation that only repeats what changed.

## Buffers from IBIS files

The output cell with 16 transistors of level 1 in `examples/ibis` and the [buffer](guide/ibis.md) with the tables made from it, over 100 periods, on a
shared machine:

| Load | Transistors | Buffer |
| --- | ---: | ---: |
| 50 Ω | 24 208 points, 0.61 s | 33 508 points, 0.05 s |
| Open line | 104 596 points, 2.77 s | 63 216 points, 0.18 s |
| 10 pF | 24 308 points, 0.54 s | 33 808 points, 0.05 s |

The buffer is 11 to 16 times as fast. It takes about 90 points for an edge, so that its shares change by a few per cent at each.

## Meshes of inductors

Every inductor adds its current as an unknown. At rest its own entry on the diagonal is zero, so it can not be the pivot that
the order of elimination counts on. In a mesh nearly every pivot then left that order and the factors filled in. Where
this happens, the solver now tries a second order that suits any pivots, and takes it only if it has fewer entries. These numbers are apart from the rest: random meshes of
n x n nodes with R and C from each node to ground, on a machine with other work, the least CPU time of 5 runs, or of 1 where it exceeds 3 s.
ngspice 47 uses Sparse. A dash means more than 45 s.

| `.op` of a mesh | Entries before | Entries now | Before | Now | ngspice |
| --- | ---: | ---: | ---: | ---: | ---: |
| R one way, L the other, 40 x 40 | 1,363,589 | 121,063 | 0.44 s | 0.09 s | 0.36 s |
| 70 x 70 | not counted | 767,129 | 10.9 s | 0.63 s | 6.8 s |
| 100 x 100 | not counted | 1,256,344 | – | 0.75 s | 21.5 s |
| L in every edge, 40 x 40 | 4,227,170 | 175,252 | 6.8 s | 0.19 s | – |
| 70 x 70 | not counted | 717,706 | – | 0.62 s | – |
| 100 x 100 | not counted | 1,682,581 | – | 1.9 s | – |

`.ac` with 22 frequencies on the first mesh went from 8.8 to 0.23 s at 40 x 40 and takes 4.3 s at 100 x 100.

- **The second order is a fallback.** Where the usual order works, it needs up to 2.7 times the entries on meshes, and 5 times or
  more where a few rails touch many nodes. So the solver tries the usual order first, with a limit of twice the entries that this order
  predicts. Then both get the same limit in turn, which doubles until one fits. The second is therefore never taken where it has more entries.
- **The attempts cost time** at each new choice of pivots. A network of 3,000 nodes on 6 rails, where the usual order stays the best but
  exceeds its limit, needs 0.40 s for one, not 0.10 s. Factorisations that reuse the pivots, which are most of them, take as long as before.
- **The second order takes the largest pivots.** It gains nothing from the diagonal, and pivots 1000 times smaller cost digits: up to 10
  of them in loops of branches with 0.1 nΩ to 10 µΩ. With the largest, those meshes have an error of 1e-13 where the leakage is 10 mS, against
  1e-10 to 1e-5 in the usual order.
- **Other circuits** keep their factors: of 244 decks, among them the examples and the circuits above, 236 give the same bytes as before. The
  other 8 are meshes with inductors. CPU time of the rest is equal within the noise of about 5 %. The analysis takes up to 8 % longer on
  the smallest circuits, 0.1 to 0.3 µs, and up to 6 % on larger ones, with the same memory.
- **Tried and dropped:** pairing each inductor with one of its nodes, by a matching or as one step of the order. It needs up to 20 % fewer entries
  than the second order in the first mesh, but fills in just as before when the inductors form loops, since there are more of them than nodes.
- **What stays slow:** long transients of L in every edge. 1 ns in steps of 10 ps takes 228 factorisations at 40 x 40. Their
  pivots are on the diagonal, so the new order plays no part. Meshes with controlled sources between distant nodes fill in
  under both orders.

## Slices of a transient analysis

A circuit that [runs beside a program](library/running.md#step-by-step-beside-another-program) stops at the end of each slice. This is `.tran 1m 1` in one
run and in 1000 slices of 1 ms, the shortest of 9 runs, on a machine with other work. In the upper rows a pin changes its level at the start of
each millisecond: the one run knows this from `pwl`, and the slices are told by `drive` one at a time. In the lower rows nothing happens at the pin. Each slice also reads `v(out)`.

| Circuit | One run | 1000 slices | Rows, one run | Rows, slices |
| --- | ---: | ---: | ---: | ---: |
| Pin changes: R and C | 6.1 ms | 8.8 ms | 18,010 | 18,010 |
| A rectifier with a sine | 12.9 ms | 16.3 ms | 18,060 | 18,060 |
| 200 sections of R, C and a diode | 1.23 s | 1.29 s | 26,543 | 26,543 |
| Pin at rest: R and C | 0.2 ms | 1.5 ms | 1,008 | 1,009 |
| A rectifier with a sine | 1.4 ms | 3.2 ms | 1,010 | 1,012 |
| 200 sections of R, C and a diode | 19 ms | 46 ms | 1,008 | 1,009 |

A slice itself costs 1 to 4 µs in the small circuits and 30 to 60 µs in the large one. The end of a slice adds no points unless the program has changed
something. Then it is a corner, after which the steps begin small again.

## Parameter sweep

100 values of the load of the common emitter stage, a transient of 10,000 output steps each, the median
of 5 runs in wall-clock time. Ohmic runs the sweep itself. ngspice repeats it in a script, split over 4
processes for the second column. RustSpice has no sweep on its command line and starts once per point.

| Program | 1 thread | 4 threads |
| --- | ---: | ---: |
| Ohmic | 1889 ms | 558 ms |
| ngspice | 2463 ms | 650 ms |
| RustSpice | 2450 ms | 653 ms |

Ohmic is 3.4 times faster on 4 threads than on 1. Separate processes of the other two scale slightly
better, by 3.8 times.

## What the study changed

There were two rounds. Between them the error of a time step came to be judged for every stored charge
by itself, which is more accurate and takes more steps on transistor circuits.

### Second round

CPU time before and after, median of 5 runs taken in turn. Results stay the same within tolerance.

| Circuit | Before | After | |
| --- | ---: | ---: | ---: |
| RC ladder | 174 ms | 64 ms | −63 % |
| RLC with pulses | 104 ms | 48 ms | −54 % |
| RLC line | 137 ms | 69 ms | −50 % |
| RC grid | 179 ms | 96 ms | −46 % |
| RC low-pass | 122 ms | 66 ms | −46 % |
| Op-amp, DC | 238 ms | 132 ms | −45 % |
| Common emitter | 131 ms | 96 ms | −27 % |
| Adder | 483 ms | 373 ms | −23 % |
| Ring oscillator | 240 ms | 186 ms | −22 % |
| Op-amp, transient | 67 ms | 53 ms | −21 % |
| Inverter chain, rectifier | 321, 160 ms | 268, 133 ms | −17 % |
| Diode grid | 404 ms | 346 ms | −14 % |
| Colpitts | 278 ms | 248 ms | −11 % |
| RC grid AC, op-amp noise | 44, 32 ms | 42, 31 ms | −3 to −5 % |
| Resistor grid, op-amp AC | 146, 89 ms | 147, 89 ms | none |
| Parameter sweep, 1 thread | 2630 ms | 1900 ms | −28 % |

- **The error estimate of a step** uses weights worked out once per step and no divisions, and leaves
  out orders that cannot matter.
- **Linear circuits keep their matrices** through a transient, and their factors while the step stays
  the same. Only sources are evaluated. Each step solves for the correction to a guess, because
  solving for the voltages themselves loses digits beside very large conductances.
- **DC sweeps start from a parabola** through the last three points when the curve is smooth. Bipolar and MOS
  transistors skip charges that nobody reads.
- **Result tables** are sorted into columns in blocks and grow by a quarter instead of doubling.

Tried and dropped: another order of loops in the triangular solve. It measured no faster.

### First round

Relative to the version before it: linear transients −21 to −39 %, op-amp AC −35 %, RC grid AC −20 %, noise
−16 %, other circuits up to −10 %.

- **Linear circuits take one iteration per step**, because it solves linear equations exactly.
- **AC adds up the stamps once** instead of at every frequency, scales rows with real factors, and
  inverts pivots without a square root.
- **Raw files are written straight from the result**, without two copies in between.
- **Less memory traffic** in the Newton loop: solutions reuse storage, and fewer divisions.

Tried and dropped: inlining the MOS equations by force. It ran 4 % fewer instructions but no faster.

## What remains

1. **Op-amp AC**, 1.6 times ngspice's time. Two thirds of the instructions factor the matrix, most of
   them bookkeeping around few numbers. Factoring several frequencies at once in vector lanes is the
   likely remedy; it needs a second form of the factorisation and was not tried.
2. **MOS circuits**, 1.2 times ngspice's time on the adder and the inverter chain. Evaluating the
   transistors takes 57 % of the adder's instructions, factoring 13 %.
3. **Small bipolar circuits** have no single cause: equations, matrix and convergence tests each take
   a share.
4. **Linear transients**, 1.1 to 1.7 times RustSpice's time. The rest is spread over reading the netlist,
   solving, storing results and the report.
5. **Memory:** results could go to the file while the simulation runs, when no measurement or Fourier
   analysis needs them. This was not done.
6. **Step control of logic and ring oscillators**, where RustSpice reaches an error in less time.
