# Performance

How fast Ohmic is beside ngspice and RustSpice (the simulator inside RustEDA), where it loses, and
what is left to do. Repeat the study with `just bench-compare`; the programs that are present take part.

## In short

- **Against ngspice:** Ohmic uses less CPU time than the better of its two solvers on 11 of 18
  circuits, the same on 2 and more on 5. It wins most on large linear networks and long linear transients, and loses on small bipolar
  circuits and on DC sweeps.
- **Against RustSpice:** Ohmic uses less on 8 circuits and more on 10. RustSpice is about 2 to 3 times
  faster on linear transients and 2 times faster on a DC sweep. Ohmic is about 2 times faster on MOS
  circuits and 2 to 3 times faster on AC sweeps.
- **At equal accuracy** the picture changes: see [Time to a given error](#time-to-a-given-error).
- **Memory:** Ohmic keeps whole results in memory and needs up to 2.5 times as much as the others.

## Method

- **Programs:** Ohmic; ngspice 47+ (cmake release build, `-O3`, gcc 13.3, KLU and OpenMP on);
  RustSpice 0.1.0, commit c4bbb8b (its release profile: optimisation level 3, thin link-time
  optimisation; rustc 1.100.0). ngspice runs with its default solver, Sparse, and with
  `.options klu`. OpenMP only serves its BSIM models, which no circuit here uses.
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
- **Machine:** 4 cores of a shared virtual machine, load average 0.9 to 2.4 during these runs. Compare
  the numbers with each other, not with those of another machine.

RustSpice writes only the points of the output step, the others every step they take. Between points
the comparison draws a straight line, which limits how small the error of a coarse output can get.

## One thread, default tolerances

CPU time in milliseconds; the fastest is bold.

| Circuit | Analysis | Ohmic | ngspice | ngspice, KLU | RustSpice |
| --- | --- | ---: | ---: | ---: | ---: |
| RC ladder, 1000 stages | transient | 133 | 169 | 187 | **41** |
| RLC line, 200 stages | transient | 119 | 120 | 142 | **45** |
| RC grid, 40 × 40 | transient | 150 | 2653 | 618 | **61** |
| Resistor grid, 100 × 100 | operating point | 149 | 5917 | 223 | **112** |
| Diode grid, 30 × 30 | transient | **364** | 1210 | 493 | 373 |
| Inverter chain, 100 | transient | **192** | 228 | 236 | 466 |
| Ring oscillator, 31 | transient | **159** | see below | 180 | 384 |
| 8-bit adder, 224 transistors | transient | 335 | **311** | 312 | 633 |
| Bipolar op-amp | transient | 58 | **44** | 50 | 53 |
| Common emitter | transient, 50,000 points | 113 | 128 | 153 | **102** |
| Bridge rectifier | transient, 50,000 points | 148 | 149 | 160 | **115** |
| Colpitts oscillator | transient, 56,000 points | 256 | **206** | 235 | 268 |
| RC low-pass | transient, 200,000 points | 111 | 280 | 312 | **58** |
| RLC with pulses | transient, 100,000 points | 94 | 218 | 246 | **41** |
| Bipolar op-amp | DC, 20,001 points | 232 | 153 | 177 | **116** |
| Bipolar op-amp | AC, 16,001 points | 86 | **56** | 84 | 175 |
| RC grid, 20 × 20 | AC, 301 points | **42** | 68 | 46 | 141 |
| Bipolar op-amp | noise, 4,001 points | **31** | 38 | 47 | 53 |

ngspice with Sparse needs 26 seconds for the ring oscillator: its gmin and source stepping fail before
it finds an operating point.

Error and peak memory of the same runs. ngspice is shown with KLU; Sparse gives the same errors to two digits
except on the Colpitts oscillator (4.4e-3) and the rectifier (2.2e-6).

| Circuit | Error: Ohmic | ngspice | RustSpice | MiB: Ohmic | ngspice | RustSpice |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| RC ladder | 1.8e-5 | 1.8e-5 | 1.9e-5 | 24 | 11 | 10 |
| RLC line | 6.9e-3 | 6.9e-3 | 4.8e-3 | 18 | 10 | 9 |
| RC grid | 4.3e-5 | 4.3e-5 | 1.6e-4 | 21 | 15 | 18 |
| Resistor grid | 4e-13 | reference | 2e-12 | 53 | 49 | 32 |
| Diode grid | 1.8e-4 | 5.6e-4 | 1.6e-4 | 21 | 17 | 12 |
| Inverter chain | 4.2e-2 | 4.3e-2 | 3.7e-3 | 10 | 10 | 9 |
| Ring oscillator | 5.6e-3 | 5.6e-3 | 4.3e-4 | 9 | 9 | 8 |
| 8-bit adder | 5.0e-3 | 5.9e-3 | 2.0e-3 | 12 | 9 | 9 |
| Op-amp, transient | 3.6e-5 | 3.6e-5 | 5.0e-6 | 9 | 9 | 8 |
| Common emitter | 1.4e-5 | 4.3e-4 | 5.0e-6 | 12 | 9 | 8 |
| Rectifier | 2.2e-6 | 3.3e-6 | 2.3e-6 | 11 | 9 | 8 |
| Colpitts | 1.1e-3 | 4.3e-3 | 1.1e-3 | 12 | 9 | 8 |
| RC low-pass | 1.3e-6 | 1.3e-6 | 6.1e-7 | 15 | 9 | 9 |
| RLC with pulses | 5.8e-5 | 5.8e-5 | 6.4e-5 | 14 | 9 | 8 |
| Op-amp, DC | 1e-9 | 1e-12 | 5e-9 | 17 | 9 | 16 |
| Op-amp, AC | 1.3e-7 | 5e-9 | 1.5e-4 | 21 | 9 | 26 |
| RC grid, AC | 1e-13 | reference | 8e-14 | 12 | 10 | 13 |
| Op-amp, noise | 1.1e-7 | 3e-9 | 8.6e-5 | 7 | 9 | 8 |

The spread was 7 % or less for Ohmic. The largest were 24 % (ngspice with Sparse on the resistor
grid) and 15 % (ngspice with KLU on the op-amp transient).

## Time to a given error

With default tolerances RustSpice is more accurate on MOS circuits, because its step control is
stricter. Here Ohmic and ngspice (KLU) run with smaller `reltol`, and RustSpice, which has no such
setting, with a smaller step limit. Each cell is CPU time and error, the median of 3 runs.

| Circuit | Ohmic 1e-4 | ngspice 1e-4 | Ohmic 1e-5 | ngspice 1e-5 | RustSpice | RustSpice, step / 4 |
| --- | --- | --- | --- | --- | --- | --- |
| Diode grid | 471 ms, 1.2e-4 | 613 ms, 2.3e-4 | 713 ms, 5.2e-5 | 842 ms, 1.0e-4 | 373 ms, 1.6e-4 | 985 ms, 1.3e-4 |
| Inverter chain | 494 ms, 2.7e-3 | 467 ms, 6.0e-3 | 879 ms, 7.9e-4 | 787 ms, 1.3e-3 | 466 ms, 3.7e-3 | 583 ms, 3.8e-3 |
| Ring oscillator | 338 ms, 2.6e-3 | 387 ms, 2.3e-3 | 622 ms, 5.5e-4 | 678 ms, 5.0e-4 | 384 ms, 4.3e-4 | 404 ms, 3.2e-4 |
| 8-bit adder | 532 ms, 7.3e-4 | 418 ms, 2.0e-3 | 906 ms, 1.3e-4 | 699 ms, 4.1e-4 | 633 ms, 2.0e-3 | 1075 ms, 2.0e-3 |
| Common emitter | 137 ms, 5.4e-6 | 152 ms, 5.2e-6 | 144 ms, 5.4e-6 | 151 ms, 5.2e-6 | 102 ms, 5.0e-6 | 363 ms, 5.0e-6 |
| Colpitts | 446 ms, 1.1e-3 | 450 ms, 1.6e-3 | 715 ms, 9.8e-4 | 729 ms, 1.1e-3 | 268 ms, 1.1e-3 | 467 ms, 4.7e-5 |

- **Oscillators are RustSpice's strength.** It reaches the same error on the ring oscillator in about
  60 % of Ohmic's time, and on the Colpitts oscillator gets 20 times closer in less time. Smaller
  tolerances hardly improve the period of Ohmic or ngspice on the Colpitts oscillator; a smaller step does.
- **Logic is about even.** On the inverter chain Ohmic and RustSpice take the same time for similar
  errors. On the adder Ohmic is ahead: 532 ms for 7e-4 against 633 ms for 2e-3.

## Parameter sweep

100 values of the load of the common emitter stage, a transient of 10,000 output steps each, the median
of 5 runs in wall-clock time. Ohmic runs the sweep itself. ngspice repeats it in a script, split over 4
processes for the second column. RustSpice has no sweep on its command line and starts once per point.

| Program | 1 thread | 4 threads |
| --- | ---: | ---: |
| Ohmic | 2306 ms | 688 ms |
| ngspice | 2480 ms | 645 ms |
| RustSpice | 2458 ms | 652 ms |

Ohmic is 3.4 times faster on 4 threads than on 1. Separate processes of the other two scale slightly
better, by 3.8 times.

## What the study changed

CPU time before and after, median of 5 runs taken in turn. Results stay the same within tolerance.

| Circuit | Before | After | |
| --- | ---: | ---: | ---: |
| RLC line | 207 ms | 126 ms | −39 % |
| RC ladder | 221 ms | 138 ms | −38 % |
| RLC with pulses | 148 ms | 96 ms | −35 % |
| Op-amp, AC | 139 ms | 91 ms | −35 % |
| RC grid | 225 ms | 150 ms | −33 % |
| RC low-pass | 145 ms | 115 ms | −21 % |
| RC grid, AC | 54 ms | 43 ms | −20 % |
| Op-amp, noise | 38 ms | 32 ms | −16 % |
| Common emitter, rectifier | 128, 164 ms | 115, 148 ms | −10 % |
| Op-amp DC, diode grid, Colpitts, op-amp transient | 258, 386, 276, 63 ms | 237, 359, 258, 59 ms | −6 to −8 % |
| Adder, ring oscillator | 343, 166 ms | 331, 161 ms | −3 % |
| Inverter chain, resistor grid | 188, 150 ms | 189, 148 ms | none |

- **Linear circuits take one iteration per step.** One Newton iteration solves linear equations
  exactly, so the second one, which only confirmed that, is gone.
- **AC adds up the stamps once** instead of at every frequency, scales rows with real factors, and
  inverts pivots without a square root.
- **Raw files are written straight from the result**, without two copies in between.
- **Less memory traffic** in the Newton loop: solutions reuse storage, and fewer divisions.

Tried and dropped: inlining the MOS equations by force. It ran 4 % fewer instructions but no faster.

## What remains

1. **Error estimate of the step control** (`error_limit` in `integrate.rs`): about 15 to 30 % of the
   instructions of a linear transient. It walks row by row through several arrays and works out two
   orders even when the step limit decides. Another change to that file was under way, so it was left alone.
2. **Linear transients** also evaluate every resistor and capacitor at every step, although their
   matrix never changes. Keeping it would save most of that work.
3. **DC sweeps** evaluate junction charges that nobody reads, an estimated 8 % of the instructions, and small
   matrices spend much of their time on bookkeeping for each column.
4. **Small bipolar circuits** have no single cause: equations, matrix and convergence tests each take
   a share.
5. **Memory:** results could go to the file while the simulation runs.
6. **Step control of oscillators**, where RustSpice gets a better period for its time.
