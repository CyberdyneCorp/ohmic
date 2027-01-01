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
- **Large circuits:** with 10,000 to 300,000 elements Ohmic takes a tenth to nine tenths of the time of ngspice with KLU, and 0.9 to 1.3 times its memory: see
  [Memory of large circuits](#memory-of-large-circuits).
- **Memory:** in the tables of this section Ohmic needs up to 2.9 times as much as the others, because it kept whole results in memory. Since [a later round](#long-runs-and-equal-transistors) it writes
  them to the file at once.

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
stays. A smaller `max_step` gets a better period: half the step gives a quarter of the error. Orders above 2 of `method=gear`, which
earlier versions had, gave a better period at some steps, but [they were not safe](guide/differences-from-ngspice.md#different-results).

## BSIM transistors

These were measured apart from the rest, on another machine (Core i9-12900H, load average 4 to 5), against the released
ngspice 47 with Sparse. Both circuits are chains of inverters and both programs compute the same number of points.
The shortest wall-clock time of 7 runs:

| Circuit | Ohmic, 1 thread | ngspice, 1 thread | ngspice, 8 threads (its default) |
| --- | ---: | ---: | ---: |
| BSIM3, 2000 transistors, 1068 points | 2.63 s | 2.60 s | 1.29 s |
| BSIM4, 600 transistors, 2020 points | 1.67 s | 1.60 s | 0.95 s |
| The same with `capmod=1` | 1.37 s | 1.50 s | 0.86 s |

The medians are up to 20 % larger and show the same picture. The table is from before Ohmic evaluated BSIM transistors on several threads, too, and left out
those at rest. Newer numbers are [below](#large-circuits).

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

## Large circuits

The circuits are those of `tools/bench_circuits.py` for `tools/bench_compare.py --large`: chains of inverters with extracted wires, meshes of supply rails with
bond wires, grids of diodes, and rows of NAND gates of BSIM4. "Before" is the version before the round on large circuits. Processor time of one thread, the median of 5
runs taken in turn, with the least in brackets, and the peak memory. The machine (Core i9-12900H) had other work, with a load average of 5 to 13. The
spread was up to 77 %, so compare the least times, and only within a row.

| Circuit | Before | Ohmic | ngspice 47, Sparse | ngspice 47, KLU |
| --- | ---: | ---: | ---: | ---: |
| Wires, 10,000 elements | 0.42 (0.38) s, 45 MiB | 0.37 (0.37) s, 34 MiB | 0.91 (0.88) s, 23 MiB | 0.54 (0.47) s, 23 MiB |
| Wires, 100,000 | 8.0 (6.8) s, 351 MiB | 7.1 (6.2) s, 224 MiB | 36 (24) s, 135 MiB | 14 (12) s, 138 MiB |
| Wires, 300,000 | 35 (30) s, 997 MiB | 26 (23) s, 613 MiB | over 75 s | 47 (43) s, 395 MiB |
| Supply mesh, 60 x 60 | 0.23 (0.22) s, 45 MiB | 0.22 (0.20) s, 32 MiB | 5.6 (5.2) s, 25 MiB | 1.1 (1.0) s, 24 MiB |
| Supply mesh, 200 x 200 | 5.6 (4.5) s, 393 MiB | 5.1 (4.0) s, 276 MiB | over 75 s | 44 (34) s, 170 MiB |
| Diode grid, 100 x 100 | 7.2 (5.3) s, 154 MiB | 7.0 (5.5) s, 106 MiB | over 75 s | 18 (17) s, 78 MiB |
| 2000 transistors at work | 1.8 (1.7) s, 41 MiB | 1.8 (1.6) s, 38 MiB | 2.2 (2.0) s, 23 MiB | 2.4 (1.9) s, 28 MiB |
| 4000 transistors, most at rest | 3.5 (3.1) s, 67 MiB | 1.8 (1.7) s, 62 MiB | 5.7 (5.4) s, 36 MiB | 4.9 (4.7) s, 46 MiB |

Wall time with several threads, the least and the median of 7 runs in turn on the 12 fast threads of the same machine:

| Circuit | Ohmic, 1 thread | 4 threads | 12 threads | ngspice, KLU, 8 threads |
| --- | ---: | ---: | ---: | ---: |
| 2000 transistors at work | 1.42, 1.58 s | 0.81, 0.99 s | 0.69, 0.91 s | 0.78, 1.01 s |
| 4000 transistors, most at rest | 1.63, 1.76 s | 1.63, 1.73 s | 1.65, 2.07 s | 2.25, 2.40 s |

What the round changed:

- **Memory:** the points of a sweep share one netlist until one changes it, a transient analysis keeps only as many past points as its method reads, and lists
  give back what they do not fill. Nothing that a user can ask for is gone.
- **The solver** computes only the columns of the factors that a changed value reaches, with the same bits as if it had computed all. On the wires with 100,000
  elements these were 37 % of the columns. It does so from 10,000 entries on; below, asking takes longer than it saves.
- **Fewer new pivots:** a pivot in use may fall to a tenth of the limit for a new one before others are chosen. In the run with SPEF, pivots
  near that limit caused 114 of 690 factorisations to begin anew.
- **The test for pivots that are only rounding** visits the columns that a pivot depends on, not all of its block.
- **Long columns** are subtracted eight at a time, in runs of rows without gaps.
- **Transistors of BSIM and HiSIM** are evaluated on several threads when 200 or more are at work, and one thread adds up what they say in their order, so the bits do
  not depend on the number of threads. Those of BSIM3, BSIM4 and BSIMSOI [may rest](guide/accuracy.md#transistors-at-rest).

Of 143 decks, the examples and the circuits here, 127 give the same bits as before. The largest difference of the others is 7e-5 of the range of a signal, where
transistors rest; without these it is 5e-7. The least times of the small circuits above are those of before within 3 %, and `bsim4_chain_40` takes 40 % less.

Tried and dropped:

- **Nested dissection for meshes.** It gave a quarter more entries than the present order on a grid of 100 x 100 and a fifth more on one of 200 x 200.
- **Several threads for simple devices.** A transistor of level 1 takes about 70 ns, less than handing it to another thread.

The round after this one looked at [a counter in SKY130](#a-counter-in-sky130). Its benchmark is `bsim4_extracted`: 960 transistors of BSIM4 with 16 cards for each polarity,
wires of small resistors, rows that switch once, and nodes that only leakage holds. With the machine nearly idle (load average 1 to 3), the median of 5 runs in turn, spread up to 16 %,
"Before" being the version before both rounds:

| Circuit | Before | Ohmic | ngspice 47, Sparse | ngspice 47, KLU |
| --- | ---: | ---: | ---: | ---: |
| Cells with extracted wires | 5.18 s, 51 MiB | 0.65 s, 39 MiB | 1.09 s, 21 MiB | 0.89 s, 24 MiB |
| 2000 transistors at work | 1.11 s, 43 MiB | 1.02 s, 39 MiB | 1.37 s, 23 MiB | 1.27 s, 28 MiB |
| 4000 transistors, most at rest | 2.27 s, 69 MiB | 0.93 s, 63 MiB | 3.10 s, 36 MiB | 2.36 s, 46 MiB |

The memory of these two rounds is not that of today, see [the next section](#memory-of-large-circuits). The small circuits on which ngspice is faster are [above](#one-thread-default-tolerances).

### Memory of large circuits

The round after these looked at memory alone. "Before" is version 0.3.0. Processor time of one thread, median and least, and the median of the peak memory, of 5 runs in turn (7 for the
rows with transistors of BSIM4) with a load average of 9 to 16. ngspice has KLU, and for the counter Sparse, which it chooses there.

| Circuit | Before | Ohmic | ngspice 47 |
| --- | ---: | ---: | ---: |
| Wires, 10,000 elements | 0.72 (0.71) s, 33 MiB | 0.68 (0.68) s, 26 MiB | 0.97 (0.96) s, 23 MiB |
| Wires, 100,000 | 9.1 (8.8) s, 225 MiB | 8.9 (8.5) s, 144 MiB | 20 (18) s, 138 MiB |
| Wires, 300,000 | 33 (31) s, 612 MiB | 31 (31) s, 413 MiB | 60 (59) s, 395 MiB |
| Supply mesh, 60 x 60 | 0.25 (0.25) s, 32 MiB | 0.24 (0.24) s, 26 MiB | 1.3 (1.3) s, 23 MiB |
| Supply mesh, 200 x 200 | 6.6 (6.1) s, 276 MiB | 5.9 (5.7) s, 171 MiB | 51 (51) s, 170 MiB |
| Diode grid, 100 x 100 | 8.5 (8.4) s, 101 MiB | 8.3 (8.1) s, 70 MiB | 21 (20) s, 78 MiB |
| 2000 transistors at work | 2.1 (2.1) s, 38 MiB | 2.1 (2.1) s, 35 MiB | 3.2 (3.1) s, 28 MiB |
| 4000 transistors, most at rest | 2.0 (2.0) s, 62 MiB | 1.9 (1.8) s, 55 MiB | 6.6 (6.1) s, 46 MiB |
| Cells with extracted wires | 1.5 (1.4) s, 38 MiB | 1.4 (1.3) s, 35 MiB | 2.1 (2.0) s, 23 MiB |
| [Counter in SKY130](#a-counter-in-sky130), 3 ns | 1.9 (1.9) s, 240 MiB | 1.9 (1.9) s, 207 MiB | 28 (26) s, 606 MiB |
| One signal, 1,000,000 points, `.save` | 0.48 (0.48) s, 43 MiB | 0.43 (0.43) s, 29 MiB | 2.5 (2.5) s, 10 MiB |

Loading the wires with 100,000 elements takes 0.62 s and not 0.77 s. All 124 example decks give the same messages and files, byte for byte.

Most of the peak of a large circuit of simple parts comes from loading it, when its syntax tree, its elements and its devices were all in memory:

- **The syntax tree is freed on the way:** each element of the netlist goes as soon as it is compiled.
- **Rare things are in boxes:** a resistor takes 144 bytes and not 320, a capacitor 128 and not 256, and an argument in the syntax tree 48. Tests hold these sizes.
- **The elements for drawings** are in a few long lists and not in a million small texts.
- **Nothing is copied to be safe:** the layout of the equations, the text of the netlist and the columns that `.save` names were there two or three times.
- **Circuits without many slow transistors run on the thread that loaded them.** The allocator keeps freed memory for each thread, so another one needed new memory. Several points, and analyses
  such as `.hb` and `.pss` that share their work, still have the threads that `--jobs` allows.

Tried and dropped: reserving the long lists in advance, and turning them into each other in place. Both changed the peak by 3 % or less, and the second sometimes for the worse. Transistors of BSIM on the thread that
loaded them need 3 to 8 MiB less, but in the gaps that the design kit leaves, the steps of the counter took 6 % longer.

What is left: the program itself needs 12 MiB, 3 more than ngspice, which is most of the difference on small circuits. Of the wires, a third of the memory at the peak is not in use but lies in gaps between small pieces, and the names of the elements are there twice. A design kit takes 200 MiB, mostly parameters
of cards that no transistor uses, and a card for each transistor whose subcircuit has its own.

#### Long runs and equal transistors

The next round took up what the one above had left: values that wait for the end of the analysis, and transistors of BSIM. Again processor time of one thread, median and least, and the median of the peak memory,
of 7 runs in turn. The machine had much other work, with a load average of 5 for the first two rows and 22 to 50 for the others, so compare times only within a row. ngspice has Sparse.

| Circuit | Before | Ohmic | ngspice 47 |
| --- | ---: | ---: | ---: |
| 1 signal, 1,000,000 points | 0.24 (0.24) s, 28 MiB | 0.25 (0.25) s, 13 MiB | 1.3 (1.3) s, 10 MiB |
| 100 signals, 200,000 points | 0.72 (0.64) s, 170 MiB | 0.69 (0.57) s, 13 MiB | 2.1 (1.9) s, 10 MiB |
| The same without `.save` | 0.74 (0.67) s, 173 MiB | 0.64 (0.60) s, 13 MiB | 2.5 (2.2) s, 10 MiB |
| The same with `.meas` of some signals | 2.0 (1.9) s, 174 MiB | 1.8 (1.7) s, 26 MiB | 5.2 (5.2) s, 10 MiB |
| 2000 transistors at work | 3.2 (3.0) s, 34 MiB | 3.0 (2.8) s, 28 MiB | 4.6 (3.6) s, 23 MiB |
| 4000 transistors, most at rest | 2.7 (2.2) s, 54 MiB | 2.7 (2.4) s, 42 MiB | 10 (8.9) s, 36 MiB |
| Cells with extracted wires | 2.4 (2.3) s, 34 MiB | 2.4 (2.3) s, 31 MiB | 4.5 (4.3) s, 20 MiB |
| [Counter in SKY130](#a-counter-in-sky130), 3 ns | 3.4 (3.3) s, 206 MiB | 3.6 (3.3) s, 201 MiB | 44 (42) s, 606 MiB |

The differences in time are within the noise of that machine. In 21 more runs in turn, with a load average of 15 to 27, the four circuits of transistors took 3 to 10 % less than before (medians), and the single signal 2 % more.

The 18 [small circuits](#one-thread-default-tolerances) take 0.88 to 1.05 of the time before, 7 runs in turn. The ones with many points need 13 to 14 MiB and not 18 to 24. The report now keeps some numbers for each column,
so results with few rows and many columns need a little more: an operating point with 10,000 unknowns 49 MiB and not 47, the supply mesh with 200 by 200 nodes 174 and not 170, and the wires with 100,000 elements 145 and not 142.

- **Rows go to the file while the analysis runs**, if that is a CSV or raw file of a single run. In memory stay the columns that `.meas` and `.four` read, and of the others what the report shows: the first, last, smallest
  and largest value. What needs whole tables is [in the guide](guide/command-line.md#output). The files of all 124 example decks have the same bytes as before, as raw, as raw text and as CSV. A test watches the file
  of an endless analysis grow, so values cannot wait in memory again unnoticed.
- **Equal transistors share their laws**, for BSIM3, BSIM4 and BSIMSOI. Of the 3.8 kB of a transistor of BSIM4, 2.7 kB follow from its card and size and 0.5 kB are its parameters. Both are now there once for all
  transistors with the same card and parameters, and 0.6 kB remain for each. One that gets another value or temperature of its own has its own laws again, as all have after a change of the circuit's temperature
  within one run.
- **The last evaluation of a resting transistor** has 69 to 129 numbers of 16 bytes with their places, and 51 to 89 notes on what each slope belongs to, which now take 8 bytes and not 16. This is a fifth of some 2.2 to
  3.9 kB. It makes 1.6 MiB with 4000 transistors; with 800 it is lost in what the allocator happens to keep, 1 to 2 MiB either way.

With the program itself left out, 12 MiB and in ngspice 9, the circuits of transistors need 1.1 times the memory of ngspice, and the cells with extracted wires 1.7 times. Places in 4 bytes and not 8 would save another
0.3 to 0.5 kB for each transistor that may rest, but every device writes them, so this was left out. The counter gains little, since most of its memory is the design kit.

## A counter in SKY130

An 8-bit counter of 72 cells with its extracted wires as a flat netlist: 630 transistors of BSIM4 in 11 sizes, which Ohmic evaluates as one batch. The models are those of the PDK and are not part of this repository.
Seconds for the analyses alone, without loading, on one core of a Core i9-12900H; medians of 3 runs in turn at 3 ns, and of 2 at 22 ns, load average 5 to 15:

| | Before | First round | Ohmic | ngspice 47, Sparse |
| --- | ---: | ---: | ---: | ---: |
| 3 ns, 622 steps | 7.8 s | 10.8 s | 0.55 s | 1.15 s |
| 22 ns, 4560 steps | not in turn | not measured | 8.4 s | 12.6 s |
| Equations | 3714 | 3714 | 2454 | 2454 |
| Iterations, 3 ns | 1135 | 1644 | 1107 | 1391 |

An earlier single run of the 22 ns, with more other work on the machine, took 143 s before and 13.4 s now. The whole program needs 1.0 s for the 3 ns. ngspice needs 13 to 22 s of processor time, most of it to load the PDK.

Where the time went, and what changed:

- **Three quarters of the time was arithmetic with twice the digits.** The cards have `tnoimod=1`, for which every transistor had two more nodes behind 1 mΩ. Beside
  nodes that only leakage holds, ordinary digits are then too few, and the whole analysis went on with twice as many. Only noise needs these nodes, so a netlist without an analysis of noise has none.
- **Transistors at rest made it slower**, by 45 % more iterations. With twice the digits the equations are added up from all transistors anew, but the test for convergence
  saw the continued currents, so the two never agreed. Now no transistor rests while more digits are needed.
- **The check of the digits** solves once more instead of factoring a second matrix. This takes a quarter off analyses that do need the digits.
- **One pass over the resting transistors** instead of two takes a tenth off circuits with many of them.

Of an iteration without resting transistors, 0.56 ms, the models of BSIM4 now take about two thirds (0.6 µs for each transistor; loading all devices in ngspice takes 0.75 µs for each), factoring 16 %,
solving 5 %, and the tests of convergence, step errors and results the rest. These are shares of samples, good to a few per cent.

Transistors at rest against `bypass=0`, the least time of 3 to 5 runs in turn, on a machine with much other work:

| Circuit | At rest | `bypass=0` | Iterations |
| --- | ---: | ---: | ---: |
| Counter in SKY130, 3 ns | 0.81 s | 1.00 s | 1107, 1135 |
| 22 ns | 7.2 s | 9.4 s | 13,209, 13,933 |
| `bsim4_extracted` | 1.70 s | 2.58 s | 990, 999 |
| `bsim4_cells_busy` | 2.44 s | 2.52 s | 680, 691 |
| `bsim4_cells_resting` | 2.37 s | 5.76 s | 680, 691 |
| `bsim4_chain_40` | 0.15 s | 0.30 s | 1945, 1961 |

What remains:

- **With `.noise` in the same netlist** the nodes are there for `.tran`, too, and the 3 ns take 4.6 s (6.6 s before). Put the noise into a netlist of its own.

## The same counter in IHP SG13G2

The transistors are 624 of PSP103 in Verilog-A, which Ohmic interprets and ngspice has as machine code from OpenVAF. The circuit has 2525 equations. Seconds for the
analyses alone, on one core of a Core i9-12900H in turn, on a machine with much other work (load average 9 to 13), which makes all of them about twice as slow as on a quiet one:

| | Before | `bypass=0` | Ohmic | ngspice 47, Sparse |
| --- | ---: | ---: | ---: | ---: |
| 3 ns, 622 steps, least of 7 runs | 7.3 s | 4.2 s | 1.7 s | 4.9 s |
| the median | 9.1 s | 5.0 s | 1.8 s | 5.9 s |
| 22 ns, 4560 steps, 2 runs, 1 of ngspice | 69 s, 70 s | 37 s, 50 s | 14 s, 19 s | 43 s |

With hardly any other work the 3 ns took 3.9 s before and 2.5 s in ngspice.

The programs of the model took 85 % of the time, adding their results 6 %, factoring and solving 5 %. An evaluation of eight transistors took 29 µs. What changed:

- **Fixed numbers once.** Each transistor had a table of 1500 numbers of its own, though the 624 have only 14 different ones. Equal tables are now one, and equal transistors
  stand side by side, so that the numbers lie ready when the next group comes.
- **Fewer steps.** Choosing what to do next cost more than the arithmetic of a short step. Small blocks behind a condition are no longer skipped but calculated, which takes PSP103 from 2800 steps
  to 1650. Signs move out of sums and products.
- **16 devices at a time** instead of 8, where there are so many. That pays since the steps are few.
- **Results** are gathered and added in one pass.
- **Transistors at rest**, as for BSIM, and several threads for circuits with 200 busy ones or more.

With `bypass=0` the voltages are within 0.3 µV of those before; only the order in which equal transistors add their currents differs. Those at rest change them by 0.1 µV more. The
largest difference from ngspice over the 22 ns is 0.12 mV of 1.2 V, as before.

Rings of five inverters, 60 beside each other, in which every transistor switches all the time, for 1 ns, median of 5 runs in turn. This is the worst case for transistors at rest:

| Model | Before | `bypass=0` | Ohmic |
| --- | ---: | ---: | ---: |
| PSP103 | 4.5 s | 3.2 s | 2.3 s |
| PSP104 | 4.5 s | 2.7 s | 2.1 s |
| BSIM-CMG | 3.0 s | 1.8 s | 1.2 s |
| BSIM-SOI 4.7 | 2.3 s | 1.5 s | 1.4 s |
| L-UTSOI | 11.2 s | 7.1 s | 3.2 s |

With 80 transistors instead of 600 the gain from resting is between nothing and a half. The [guide](guide/verilog-a.md#speed) has chains of inverters beside ngspice.

## Larger layouts

Designs that OpenROAD laid out, with all transistors and the wires of OpenRCX ([what they are and whether they are right](guide/layout.md#larger-designs-from-openroad)). Processor time and peak memory of the whole program,
one thread on the slow cores of a Core i9-12900H with much other work (load average 5 to 46). **These are single runs**, and the same run took up to 1.6 times as long at other times:

| | Counter, SKY130 | `gcd`, SKY130 | `mac`, SKY130 | `riscv`, SKY130 | Counter, IHP | `gcd`, IHP |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Cells | 72 | 351 | 1307 | 5406 | 75 | 487 |
| Equations | 2454 | 14,762 | 62,847 | 309,797 | | |
| Simulated | 22 ns | 56 ns | 50 ns | 3 ns | 22 ns | 38 ns |
| Points | 4561 | 11,451 | 5162 | 328 | 4561 | 3967 |
| Ohmic | 26 s, 253 MiB | 257 s, 801 MiB | 786 s, 2.6 GiB | 1096 s, 10.5 GiB | 109 s, 136 MiB | 693 s, 679 MiB |
| ngspice 47, Sparse | 79 s, 606 MiB | stopped after 1200 s at 34 ns, 3.5 GiB | no result in 1200 s, 14.3 GiB | not tried | 78 s, 61 MiB | 1148 s, 309 MiB |
| ngspice 47, KLU | | 835 s, 3.5 GiB | no result in 1200 s for 0.1 ns, 14.4 GiB | | | 539 s, 326 MiB |
| `ohmic check` alone | 0.9 s, 238 MB | 3.1 s, 654 MB | 15 s, 2.2 GB | 84 s, 10.4 GB | | |

The first 8 ns of `gcd` in SKY130 as a flat netlist, 5 runs of each in turn, least time and median: Ohmic 39.7 and 42.5 s with 688 MiB, ngspice with Sparse 421 and 448 s with 3.5 GiB (load average 8 to 18). In turn with KLU, at a load average of 8 to 48:
Ohmic 37.4 and 59.1 s, ngspice 376 and 474 s.
Most of this is what ngspice does before the first step: all 56 ns take it 835 s with KLU, so about 8 s for each further nanosecond, against 4 to 5 s in Ohmic.

What grows faster than the circuit:

- **The operating point.** It takes 0.12 s for the counter, 1.1 s for `gcd` and 33 s for `mac`, of which one iteration with twice the digits is 27 s. For `riscv` this iteration did not end in 15 minutes. With a supply
  that rises from zero, but without `uic`, a factorisation there takes 42 to 76 s, as pivots off the diagonal fill the matrix. With `uic` there is no operating point.
- **The start with `uic`** searched all transistors by name for each inner node. `riscv` took no step in 6 minutes; now it begins at once. The same holds for transistors in Verilog-A.
- **Each iteration.** It takes about 1.2 ms for the counter, 9.8 ms for `gcd`, 50 ms for `mac` and 0.8 s for `riscv`: 4 times the cells of `mac` need 15 times as long. The factors grow from 0.72 to 7.9 million entries, 11 times.
  Factoring and solving take 71 % of the time of `riscv`, on one thread, so more threads help little.

What grows in proportion: memory, about 1.9 MB for each cell of SKY130, most of it for the netlist and the transistors and hardly any for the wires.

The two columns for IHP are from before [transistors in Verilog-A became faster](#the-same-counter-in-ihp-sg13g2). The 38 ns of `gcd` again after that, each program on a fast core of its own at a load average of 7 to 20, single runs:
Ohmic 132 s and in a second run 108 s with 589 MiB, ngspice 544 s with Sparse and 309 MiB, and 323 s with KLU and 325 MiB. So Ohmic takes about a third of the time of ngspice, and twice its memory.

## Parasitics of a layout

Chains of inverters of level 1, ten to a chain, whose wires are lines of 20 resistors with a capacitor at each node, and at about half of them one to the wire beside. `.tran 2p 0.5n`,
the median of three runs, one for Sparse at the largest size, on a machine with other work (load average about 10): wall time on one thread and peak memory of the whole program. ngspice 47 reads the same netlist. The row with SPEF has 1047, 10 640 and 106 593 parts, and ngspice cannot read that file.

| Resistors and capacitors | 971 | 9880 | 98 993 |
| --- | ---: | ---: | ---: |
| Ohmic | 0.04 s, 15 MB | 0.70 s, 32 MB | 9.4 s, 218 MB |
| of which loading (`ohmic check`) | < 0.01 s | 0.05 s | 0.61 s, 187 MB |
| Ohmic, `rcfreq=20g` | 0.02 s, 14 MB | 0.33 s, 28 MB | 4.8 s, 173 MB |
| Ohmic, `rcfreq=2g` | 0.01 s, 15 MB | 0.17 s, 27 MB | 2.0 s, 168 MB |
| Ohmic, the wires from SPEF | 0.06 s, 15 MB | 1.0 s, 33 MB | 13.6 s, 201 MB |
| ngspice, Sparse | 0.07 s, 11 MB | 1.9 s, 23 MB | 69 s, 142 MB |
| ngspice, KLU | 0.06 s, 11 MB | 1.2 s, 23 MB | 22.6 s, 144 MB |

`rcfreq=20g` leaves 49 % of the parts and `rcfreq=2g` 21 %, both with the usual bound of 5 %. The delay of five inverters is 107.900 ps in full,
107.909 ps with the first and 108.087 ps with the second: 0.01 % and 0.17 % more.

At the largest size Ohmic takes less than half the time of ngspice with KLU and 1.5 times its memory; a [later round](#memory-of-large-circuits) made the memory about the same. In turn with the version before the round on
[large circuits](#large-circuits), five runs each, the full netlist took 10.2 s and not 11.8 s of processor time, with 219 MB and not 348 MB, and the one with SPEF 15.6 s and not 17.7 s,
with 205 MB and not 269 MB. The file in SPEF has 7600 resistors more, of 1 milliohm between each wire and its pins. Beside the others, of 2 to 40 ohm, they make some
factorisations go on in extended precision.

The factorisation is still the largest part of the full run. Taking resistors and capacitors out of the circuit, as `rcfreq` does, gains a factor of 2 to 5.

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
5. **Memory:** sweeps and scripts still keep the values of an analysis until it ends, 8 bytes for each value that `.save` names. Single runs
   [no longer do](#long-runs-and-equal-transistors).
6. **Step control of logic and ring oscillators**, where RustSpice reaches an error in less time.
