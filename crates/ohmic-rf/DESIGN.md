# Periodic steady states

This crate finds the steady state of circuits whose sources repeat, and of oscillators. Two methods share it:

| Method | Statement | Module | State |
| --- | --- | --- | --- |
| Shooting | `.pss` | `shooting` | Interface only: `solve` returns "not supported yet" |
| Harmonic balance, one or two tones | `.hb` | `balance` | Done |

Everything around the two methods exists and is tested: statements, script commands, sources, evaluation at many
times, transforms, results and test circuits.

## Who changes what

The two methods can be written at the same time.

| Part | Files |
| --- | --- |
| Shooting | `src/shooting.rs`, more files below `src/shooting/`, `tests/shooting.rs` |
| Harmonic balance | `src/balance.rs`, more files below `src/balance/`, `tests/balance.rs` |
| Shared; keep changes small and additive | everything else |

Shooting also removes `methods_that_do_not_exist_yet_say_so` (`tests/references.rs`), its part of
`ohmic-session/tests/periodic.rs`, and the words "not written yet" for it in `docs/guide/analyses.md`,
`scripts.md`, `differences-from-ngspice.md`, `docs/plan.md` and here.

## Layers

`ohmic-rf` stands on `ohmic-engine` and below `ohmic-session`, which sends `.pss` and `.hb` to `run` and all else to
the engine. The requests, `PeriodicRequest` and `BalanceRequest`, live in `ohmic-device` with the other analyses.

Devices know nothing of these analyses. They return `f`, `q`, `G` and `C` at a time, as for `.tran`.

The engine opens a small part of itself in `ohmic_engine::toolkit`:

| Item | Use |
| --- | --- |
| `operating_point`, `transient` | First guess, and settling. `transient` returns its last point |
| `StageSolver` | Newton's method for `f(x, t) + rate q(x) + history = 0`, one stage of an integration formula, with the limiting and damping of `.tran` |
| `Evaluator` | One evaluation of devices without a solution |
| `Matrix`, `solver`, `solver_error` | The sparse pattern of the circuit, and factorisations over it, real or complex |
| `is_recoverable` | Whether a smaller step or another start may help after an error |
| `unknown_table` | Table with the names of all unknowns |

Vectors by unknown include ground, which is entry 0. In the matrix, unknown `k` is row and column `k - 1`.

## The way of a request

1. `settings::prepare` copies the circuit. It refuses digital parts, whose state has no derivative, and selects the
   conserving gate charge: Meyer's depends on the path, so it need not return after a period.
2. `settings::check_storage` refuses what would take more than 2 GiB, before anything is allocated.
3. A first guess comes from `operating_point` or `transient`.
4. `PeriodicCircuit::new` finds which sources follow which period, and from when on.
5. The method iterates and returns an `Orbit` or a `Balanced`.
6. `run` aligns the phase of an oscillator and writes the tables. A method never writes to `run.sink`, so an analysis that
   fails leaves no table.

`settle` may be zero; the analysis then starts at the operating point.

### Sources

`PeriodicCircuit` holds the circuit at a fixed solution and evaluates one device at a time over two periods. A device
that does not change is steady, one that repeats belongs to the first tone with that period, and any other one is an
error that names the equation. This needs no code in the devices and covers `time` in expressions. If nothing
changes with time, `is_autonomous` is true and the period is unknown.

`Start::WhenPeriodic` waits 1, 2, 4 and more periods, which passes delays and starting pulses. It never starts at time zero,
where compiled models treat the evaluation as an initial condition. Shooting passes `Start::At` with the end of its settling
transient, rounded up to a whole number of periods.

Limits: the check looks at 64 times per period and between the corners that a source announces. An expression with a
short pulse of its own making can escape it. A source whose decay has not ended is an error.

### Evaluation at many times

`PeriodicCircuit::evaluate` takes an `Instant` and a `Point` for each time and fills one `Sample` each, with `f`, `q`, `G`,
`C`, the next device state and whether a device was limited. Large circuits are shared out among the threads of rayon,
each with devices of its own. Results are the same bits for any number of threads.

- Every time point has its own device state. Pass `next_state` back with the next iterate.
- Do not accept a solution while any sample is `limited`: its currents belong to other voltages.
- `Continuation` scales the independent sources and adds `gmin` across junctions, for circuits that do not converge at once.
- With two tones, each source reads the time of its own tone. A signal is then periodic in both times, although the
  circuit never repeats. A single source that contains both tones is an error; write it as two in series.

### Conventions

- `x(t) = sum of Re(X e^(j 2 pi f t))`. `X` is the peak amplitude, a cosine at time zero is real, a sine is
  `-j`, and the constant part is its value. Time zero is that of the netlist, not the start of the period.
- An oscillator has no phase of its own. `Spectrum::align` shifts time so that the fundamental of the observed quantity
  is real and positive.
- `Orbit` leaves out the end of the period. The table repeats the first point there, so that the waveform closes.
- `Orbit` keeps the device states, so that small signals and noise around the periodic state can be added later.

### Tolerances and limits

`Tolerances` turns `reltol`, `vntol` and `abstol` into an allowed error for an unknown or for an equation. The size of a
signal is its largest value over the period, not its value at one time.

- `.hb` uses a thousandth of these for the residual of every product and for the last change, so that small products are
  right too. This costs Newton's method about one iteration.
- `.pss` has a tolerance of its own, for the difference between the ends of the period relative to the size of each
  unknown, as in ngspice.
- The steps within a period use `settings::tightened`, a thousandth of the tolerances. The outer iteration sees their error as
  noise and cannot converge below it. The settling transient keeps those of the user, as it need not be exact.
- `iterations` limits the outer iteration. Reaching it is an error, never a result with a warning.

### Cancellation and progress

Call `run.cancel.check()` at every time step and outer iteration; `evaluate` and `StageSolver::solve` check it too.
`progress::Stage` maps the progress of a part to a range of the whole. Suggested: 0 to 0.5 for settling, the rest by iterations.

## Statements

```text
.pss frequency settling_time node points harmonics [iterations [tolerance]] [uic]
.hb  f1 harmonics [points [iterations]] [f2=... [harmonics2=...] [order=...]] [osc=node]
```

Script commands `pss` and `hb` take the same arguments.

`.pss` is that of ngspice, which has it only when built with `--enable-pss` and only for oscillators. `harmonics` counts the
constant part, so the request holds one less. Here a driven circuit works with the same statement: its sources decide.
There the frequency is exact and `node` only has to exist.

The release 47 of ngspice has no working `.hb`. The first four arguments follow the `hb` command of its later sources, and
the others have names. An oscillator needs `osc`, since `.hb` could otherwise return the unstable rest state without notice.
`osc` in a circuit that is driven, or an autonomous circuit without `osc`, is an error of `balance`.

| Table | Content | Plot name in raw files |
| --- | --- | --- |
| `pss` | Waveforms over one period | `Time Domain Periodic Steady State Analysis`, as ngspice |
| `pssfreq` | Harmonics | `Frequency Domain Periodic Steady State Analysis`, as ngspice |
| `hb` | Harmonics, or products of two tones | `Harmonic Balance Analysis` |
| `hbtime` | Waveforms over one period, for one tone | `Time Domain Harmonic Balance Analysis` |
| `hberror` | Estimated errors, one value each | `Harmonic Balance Error Estimate` |

Amplitudes are complex, where ngspice has real magnitudes.

## Advice for shooting

Find `x0` with `x(T; x0) = x0`, by Newton's method over the charges or the unknowns at the start.

- Integrate with a one-step formula that is L-stable and ends in a stage at the end of the step, such as the two-stage
  SDIRK of order 2. With `g = 1 - 1/sqrt(2)` and step `h`:

  ```text
  stage at t + g h:  q(y) + g h f(y) = q0
  stage at t + h:    q(x) + g h f(x) = q0 - (1 - g) h f(y)
  ```

  Both are `StageSolver` stages with `rate = 1/(g h)`. `tests/toolkit.rs` has it in full and confirms its order.
- Do not use the trapezoidal rule. It carries errors of algebraic equations from step to step with the factor -1, which makes
  `I - M` singular or useless after an even number of steps.
- The matrix `M = dx(T)/dx0` follows from the factorised stage matrices, one solution per state and stage. For large circuits, GMRES
  with products `M v` avoids building it.
- For an oscillator, the period is one more unknown, and an equation fixes the phase, such as the value of the observed
  quantity at the start. One multiplier of `M` is then 1. Reject the constant solution: check that the
  observed quantity moves.
- Kundert, White, Sangiovanni-Vincentelli, "Steady-State Methods for Simulating Analog and Microwave Circuits", 1990; Aprille
  and Trick, Proc. IEEE 60, 1972.

## Harmonic balance

For each product, `F(f) + j 2 pi f Q(f) = 0`, where `F` and `Q` are the transforms of `f` and `q` at the points of the `Grid`.
The unknowns are real: for each node and branch the constant part, then real and imaginary part of every product.

| File in `src/balance` | Content |
| --- | --- |
| `fourier.rs`, `transform.rs` | FFT for any length, in one or two dimensions |
| `linear.rs` | Derivatives at every time, and the product of the whole matrix with a vector |
| `direct.rs`, `krylov.rs`, `solver.rs` | The two ways to solve, and the choice |
| `newton.rs` | Residual, iteration, and what an oscillator adds |
| `settling.rs`, `oscillator.rs` | Transient analyses that give a first guess |
| `accuracy.rs` | Estimates of the error |

### Linear equations

The matrix couples product `k` with `l` through `G(k - l) + j 2 pi f_k C(k - l)` and the conjugate part through `k + l`. It is
the exact derivative of the residual, since both come from the same times; a test compares it with differences.

- Up to 150 000 entries it is factorised directly.
- Beyond, GMRES solves it with the block of each product, from the mean `G` and `C`, as preconditioner. The residual is
  weighed by the tolerance of each unknown. The memory for its vectors is limited to 1 GiB.
- If GMRES fails, or takes more than 100 iterations where the matrix has at most 3 million entries, the rest of the analysis uses
  the direct way. That has a limit of 10 million entries, and is an error beyond.

Never transform currents and charges in the same FFT. The rounding error of a current, multiplied by the angular frequency as if
it were a charge, is 1e-7 of the current at 1 GHz.

### Convergence

1. One tone: a transient analysis of up to 16 periods, until one differs from the last by less than 5 %, then Newton's method. This
   also selects the state that the circuit takes from rest, if there are several.
2. Two tones, linear circuits, or if this fails: Newton's method from the operating point.
3. Source stepping, reported as a fallback.

An oscillator adds its frequency as unknown, and as equation that the fundamental of the observed quantity is a cosine.

1. A transient analysis with a small disturbance shows amplitude and frequency. If it is steady, Newton's method follows.
2. Otherwise a source holds the fundamental at a given amplitude (Ngoya and others, Int. J. Microwave CAE 5, 1995). The amplitude
   grows from near zero until the source has nothing to add. This takes no longer for a crystal than for a circuit of low quality.
3. A fundamental that vanished is rejected, as rest is a solution too.

### Error estimate

The solution is evaluated with twice the harmonics and times. The residual at the products left out gives their amplitudes to first
order, and their effect on the products kept is `truncation`. The residual that appears at the products kept is `aliasing`.
Each is relative to half the swing of the same unknown, and the worst unknown counts. `Accuracy::warning` words a
warning above 1 %; it is not shown yet, for lack of a way to send warnings from an analysis.

### Measurements

Release build on a shared machine with 20 cores and a load of about 13; the best of five runs. Errors are relative to the largest
amplitude, against the stored answers. "Settled transient" is one of Ohmic with 1000 steps per period.

| Circuit | Harmonics | Time | Error | Settled transient: time | Error |
| --- | --- | --- | --- | --- | --- |
| `rc_filter` | 5 | 0.6 ms | 1.0e-15 | 4.2 ms | 4.5e-6 |
| `rlc_filter` | 5 | 1.0 ms | 1.9e-15 | 10 ms | 3.8e-4 |
| `square_rc` | 60 | 2.5 ms | 2.7e-5 | 2.5 ms | 4.3e-6 |
| `van_der_pol` | 7 | 5.9 ms | 2.2e-7 | 152 ms | 3.2e-6 |
| `rectifier` | 60 | 28 ms | 6.5e-6 | 134 ms | 5.6e-5 |
| `clipper` | 40 | 18 ms | 1.0e-4 | 30 ms | 7.0e-6 |
| `mos_amplifier` | 20 | 8.5 ms | 2.6e-5 | 15 ms | 3.5e-6 |
| `bipolar_amplifier` | 20 | 12 ms | 1.9e-7 | 561 ms | 2.9e-6 |
| `lc_oscillator` | 15 | 23 ms | 8.1e-4 | 423 ms | 9.3e-6 |
| `ring_oscillator` | 20 | 24 ms | 2.9e-5 | 242 ms | 1.7e-5 |
| `two_tone_filter` | 2, 2 | 3.0 ms | 7.2e-16 | | |
| `multiplier` | 2, 2 | 3.9 ms | 1.1e-15 | | |
| `diode_mixer` | 16, 3 | 153 ms | 2.1e-5 | | |

The error against the number of harmonics falls exponentially, faster for smooth circuits. It ends at the error of the answer.

| Circuit | 5 | 10 | 20 | 40 | 80 | Error of the answer |
| --- | --- | --- | --- | --- | --- | --- |
| `rectifier` | 3.7e-1 | 7.7e-2 | 1.4e-3 | 3.1e-5 | 6.0e-6 | 1.6e-5 |
| `clipper` | 6.7e-2 | 1.8e-2 | 8.9e-4 | 1.0e-4 | 3.5e-6 | 2.2e-6 |
| `mos_amplifier` | 9.2e-3 | 4.8e-4 | 2.6e-5 | 1.8e-6 | 3.7e-7 | 7.0e-7 |
| `lc_oscillator` | 5.5e-2 | 4.4e-3 | 1.3e-4 | 4.6e-6 | 1.8e-6 | 4.9e-6 |
| `ring_oscillator` | 1.8e-3 | 6.9e-4 | 2.9e-5 | 4.0e-6 | 2.1e-6 | 6.2e-6 |

## Test circuits

`tests/decks` holds netlists with the `.pss` and `.hb` statements a user would write, and `tests/common` their answers.

```rust,ignore
let case = case("rc_filter");
let tables = case.run(&case.shooting().unwrap()).unwrap();
case.check_table(&tables[1], 1e-3);
```

| Circuit | Methods | Answer | Relative error of the answer |
| --- | --- | --- | --- |
| `rc_filter`, `rlc_filter`, `square_rc` | both | Formula | Rounding |
| `two_tone_filter`, `multiplier` | `.hb`, two tones | Formula | Rounding |
| `rectifier` | both | Settled transient | 1.6e-5 |
| `clipper` | both | Settled transient | 2.2e-6 |
| `mos_amplifier` | both | Settled transient | 7.0e-7 |
| `bipolar_amplifier` | both | Settled transient | 5.8e-7 |
| `diode_mixer` | `.hb`, two tones | Settled transient over the common period | 1.6e-6 |
| `van_der_pol` | both, oscillator | Frequency from a series, amplitudes from a transient | 6.4e-7 |
| `lc_oscillator` | both, oscillator | Settled transient | 4.9e-6 |
| `ring_oscillator` | both, oscillator | Settled transient | 6.2e-6 |

The errors are the change from 2000 to 4000 steps per period, relative to the largest amplitude (or to the frequency, if that
changes more). `check_table` compares relative to the largest amplitude too, since small harmonics carry the error of large ones.

A transient of ngspice 47 with 2000 steps per period agrees with the driven circuits within 1.4e-5 and with `van_der_pol`
within 3.6e-6. The two MOS oscillators differ from it, by 0.27 % and 2.2 % in frequency, because ngspice has Meyer's gate
charge only. With that charge, transients of Ohmic and ngspice agree within 1.2e-6.

`tests/references.rs` confirms the answers with shorter transients. Print the stored values again with

```text
cargo test --release -p ohmic-rf --test references -- --ignored --nocapture
```

## Not done

- Shooting.
- Harmonic balance: circuits with sharp edges in many places. GMRES then needs a preconditioner that knows how the matrix changes
  over time. A chain of 400 inverters and a bipolar astable multivibrator with 60 harmonics do not converge, and an ideal switch
  gives an estimated error above 1.
- Whether a steady state is stable.
- Cancelling during a direct factorisation; it is noticed after it.
- Two tones in oscillators, more than two tones, and shooting for two tones.
- Small signals and noise around a periodic state.
- Digital parts.
