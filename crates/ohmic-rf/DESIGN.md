# Periodic steady states

This crate finds the steady state of circuits whose sources repeat, and of oscillators. Two methods share it:

| Method | Statement | Module | State |
| --- | --- | --- | --- |
| Shooting | `.pss` | `shooting` | Interface only: `solve` returns "not supported yet" |
| Harmonic balance, one or two tones | `.hb` | `balance` | Interface only: `solve` returns "not supported yet" |

Everything around the two `solve` functions exists and is tested: statements, script commands, sources, evaluation at many
times, transforms, results and test circuits.

## Who changes what

The two methods can be written at the same time.

| Part | Files |
| --- | --- |
| Shooting | `src/shooting.rs`, more files below `src/shooting/`, `tests/shooting.rs` |
| Harmonic balance | `src/balance.rs`, more files below `src/balance/`, `tests/balance.rs` |
| Shared; keep changes small and additive | everything else |

Each method also removes its half of `methods_that_do_not_exist_yet_say_so` (`tests/references.rs`) and of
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

- `.hb` uses these for the residual of every product and for the last change.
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
`osc` in a circuit that is driven, or an autonomous circuit without `osc`, is for `balance` to report.

| Table | Content | Plot name in raw files |
| --- | --- | --- |
| `pss` | Waveforms over one period | `Time Domain Periodic Steady State Analysis`, as ngspice |
| `pssfreq` | Harmonics | `Frequency Domain Periodic Steady State Analysis`, as ngspice |
| `hb` | Harmonics, or products of two tones | `Harmonic Balance Analysis` |
| `hbtime` | Waveforms over one period, for one tone | `Time Domain Harmonic Balance Analysis` |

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

## Advice for harmonic balance

For each product, `F(f) + j 2 pi f Q(f) = 0`, where `F` and `Q` are the transforms of `f` and `q` at the points of the `Grid`.

- `Grid::synthesise` gives the values at each time, `evaluate` the samples, `Grid::analyse` the residual.
  `tests/evaluation.rs` checks this equation with exact solutions.
- The matrix couples product `k` with `l` through `G(k - l) + j 2 pi f_k C(k - l)` and the conjugate part through `k + l`.
  `Grid::coefficient` gives these for any product, kept or not. Unknowns are real, so use the real and imaginary parts.
- Factorise directly while the circuit is small. Otherwise use GMRES with the block of each product, taken from the mean `G`
  and `C`, as preconditioner.
- For an oscillator, the frequency replaces the imaginary part of the fundamental of the observed quantity as unknown.
  `Grid::retune` moves the times along. Start from a settled transient, or force the oscillation with a probe source whose
  current goes to zero, and never accept a fundamental of zero.
- Default times per period are more than the least, so that harmonics beyond the last do not fold back.
- Kundert and Sangiovanni-Vincentelli, IEEE Trans. CAD 5, 1986; Ngoya and others, Int. J. Microwave CAE 5, 1995 (probe).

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

- Both methods.
- Two tones in oscillators, more than two tones, and shooting for two tones.
- Small signals and noise around a periodic state.
- Digital parts.
